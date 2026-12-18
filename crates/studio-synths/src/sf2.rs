//! SoundFont 2 import (a subset): one preset of an `.sf2` file as multisampler zones.
//!
//! Read: the `smpl` (16-bit) and `sm24` (24-bit extension) sample data, every sample header
//! (rate, original pitch, pitch correction, loop points), and the preset → instrument → sample
//! zone tree with global zones. Generators applied: key and velocity ranges (preset ranges
//! narrow instrument ones), overriding root key, coarse/fine tune and scale tuning, initial
//! attenuation, pan, sample modes (no loop / continuous / until release), start, end and loop
//! address offsets (fine and coarse), the volume envelope (delay, attack, hold, decay,
//! sustain, release; timecents and centibels), the initial filter cutoff and Q, and the
//! exclusive class (as a choke group). Preset-level generators add to the instrument's, as
//! the spec says. Modulators, the modulation envelope, LFOs and stereo sample linking are
//! not read (stereo pairs play as two panned mono zones, which sounds the same).

use std::path::Path;
use std::sync::Arc;

use crate::sampler::SampleBuf;
use crate::sfz::{FilterType, LoopMode, Region};

/// The largest SoundFont accepted.
const MAX_BYTES: u64 = 1024 * 1024 * 1024;

/// One preset's header.
#[derive(Debug, Clone, PartialEq)]
pub struct PresetInfo {
    pub name: String,
    pub bank: u16,
    pub program: u16,
}

/// A loaded preset: zones with their samples.
pub struct Loaded {
    pub preset: PresetInfo,
    pub zones: Vec<(Region, Arc<SampleBuf>)>,
}

struct SampleHeader {
    start: u32,
    end: u32,
    loop_start: u32,
    loop_end: u32,
    rate: u32,
    pitch: u8,
    correction: i8,
}

struct Zone {
    gens: Vec<(u16, i16)>,
}

struct Pdta {
    presets: Vec<(PresetInfo, usize)>,
    pbag: Vec<usize>,
    pgen: Vec<(u16, i16)>,
    insts: Vec<usize>,
    ibag: Vec<usize>,
    igen: Vec<(u16, i16)>,
    shdr: Vec<SampleHeader>,
}

fn u16_at(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?))
}

fn name_at(b: &[u8], i: usize) -> String {
    let raw = b.get(i..i + 20).unwrap_or(&[]);
    let end = raw.iter().position(|&c| c == 0).unwrap_or(raw.len());
    String::from_utf8_lossy(&raw[..end]).trim().to_string()
}

/// Sub-chunks of a RIFF body: (id, body).
fn chunks(b: &[u8]) -> Vec<([u8; 4], &[u8])> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 8 <= b.len() {
        let id: [u8; 4] = b[i..i + 4].try_into().unwrap();
        let size = u32_at(b, i + 4).unwrap_or(0) as usize;
        let body = &b[i + 8..(i + 8 + size).min(b.len())];
        out.push((id, body));
        i += 8 + size + (size & 1);
    }
    out
}

/// Lists (by id) inside the top-level `sfbk` form.
fn lists(bytes: &[u8]) -> Result<Vec<([u8; 4], &[u8])>, String> {
    if bytes.get(0..4) != Some(b"RIFF") || bytes.get(8..12) != Some(b"sfbk") {
        return Err("not a SoundFont 2 file".into());
    }
    Ok(chunks(&bytes[12..])
        .into_iter()
        .filter(|(id, b)| id == b"LIST" && b.len() >= 4)
        .map(|(_, b)| (b[0..4].try_into().unwrap(), &b[4..]))
        .collect())
}

fn parse_pdta(b: &[u8]) -> Result<Pdta, String> {
    let mut p = Pdta {
        presets: Vec::new(),
        pbag: Vec::new(),
        pgen: Vec::new(),
        insts: Vec::new(),
        ibag: Vec::new(),
        igen: Vec::new(),
        shdr: Vec::new(),
    };
    for (id, c) in chunks(b) {
        match &id {
            b"phdr" => {
                for r in c.chunks_exact(38) {
                    let info = PresetInfo {
                        name: name_at(r, 0),
                        program: u16_at(r, 20).unwrap_or(0),
                        bank: u16_at(r, 22).unwrap_or(0),
                    };
                    p.presets.push((info, u16_at(r, 24).unwrap_or(0) as usize));
                }
            }
            b"pbag" => {
                p.pbag = c
                    .chunks_exact(4)
                    .map(|r| u16_at(r, 0).unwrap() as usize)
                    .collect()
            }
            b"pgen" => p.pgen = gens(c),
            b"inst" => {
                p.insts = c
                    .chunks_exact(22)
                    .map(|r| u16_at(r, 20).unwrap() as usize)
                    .collect()
            }
            b"ibag" => {
                p.ibag = c
                    .chunks_exact(4)
                    .map(|r| u16_at(r, 0).unwrap() as usize)
                    .collect()
            }
            b"igen" => p.igen = gens(c),
            b"shdr" => {
                for r in c.chunks_exact(46) {
                    p.shdr.push(SampleHeader {
                        start: u32_at(r, 20).unwrap(),
                        end: u32_at(r, 24).unwrap(),
                        loop_start: u32_at(r, 28).unwrap(),
                        loop_end: u32_at(r, 32).unwrap(),
                        rate: u32_at(r, 36).unwrap(),
                        pitch: r[40],
                        correction: r[41] as i8,
                    });
                }
            }
            _ => {}
        }
    }
    // Every list ends in a terminal record.
    if p.presets.len() < 2 || p.insts.len() < 2 || p.shdr.is_empty() {
        return Err("no presets, instruments or samples".into());
    }
    Ok(p)
}

fn gens(c: &[u8]) -> Vec<(u16, i16)> {
    c.chunks_exact(4)
        .map(|r| (u16_at(r, 0).unwrap(), u16_at(r, 2).unwrap() as i16))
        .collect()
}

/// The zones of record `idx` of a header list whose records point into `bags` → `gen`.
fn zones_of(first: usize, next: usize, bags: &[usize], gen: &[(u16, i16)]) -> Vec<Zone> {
    (first..next.min(bags.len().saturating_sub(1)))
        .map(|z| {
            let (a, b) = (bags[z], bags.get(z + 1).copied().unwrap_or(bags[z]));
            Zone {
                gens: gen.get(a..b.min(gen.len())).unwrap_or(&[]).to_vec(),
            }
        })
        .collect()
}

/// Generator numbers used.
mod g {
    pub const START: u16 = 0;
    pub const END: u16 = 1;
    pub const LOOP_START: u16 = 2;
    pub const LOOP_END: u16 = 3;
    pub const START_COARSE: u16 = 4;
    pub const CUTOFF: u16 = 8;
    pub const Q: u16 = 9;
    pub const END_COARSE: u16 = 12;
    pub const PAN: u16 = 17;
    pub const DELAY: u16 = 33;
    pub const ATTACK: u16 = 34;
    pub const HOLD: u16 = 35;
    pub const DECAY: u16 = 36;
    pub const SUSTAIN: u16 = 37;
    pub const RELEASE: u16 = 38;
    pub const INSTRUMENT: u16 = 41;
    pub const KEY_RANGE: u16 = 43;
    pub const VEL_RANGE: u16 = 44;
    pub const LOOP_START_COARSE: u16 = 45;
    pub const ATTENUATION: u16 = 48;
    pub const LOOP_END_COARSE: u16 = 50;
    pub const COARSE_TUNE: u16 = 51;
    pub const FINE_TUNE: u16 = 52;
    pub const SAMPLE_ID: u16 = 53;
    pub const SAMPLE_MODES: u16 = 54;
    pub const SCALE_TUNING: u16 = 56;
    pub const EXCLUSIVE: u16 = 57;
    pub const ROOT_KEY: u16 = 58;
}

/// Generator values for one zone: defaults, then the global zone, then the zone's own.
#[derive(Clone)]
struct Gens {
    v: [i32; 61],
    set: [bool; 61],
}

impl Gens {
    fn defaults() -> Self {
        let mut v = [0i32; 61];
        v[g::CUTOFF as usize] = 13_500;
        for t in [g::DELAY, g::ATTACK, g::HOLD, g::DECAY, g::RELEASE] {
            v[t as usize] = -12_000;
        }
        v[g::KEY_RANGE as usize] = 127 << 8;
        v[g::VEL_RANGE as usize] = 127 << 8;
        v[g::SCALE_TUNING as usize] = 100;
        v[g::ROOT_KEY as usize] = -1;
        Self {
            v,
            set: [false; 61],
        }
    }

    fn apply(&mut self, gens: &[(u16, i16)]) {
        for &(op, amount) in gens {
            if (op as usize) < self.v.len() {
                self.v[op as usize] = match op {
                    g::KEY_RANGE | g::VEL_RANGE => (amount as u16) as i32,
                    _ => amount as i32,
                };
                self.set[op as usize] = true;
            }
        }
    }

    fn get(&self, op: u16) -> i32 {
        self.v[op as usize]
    }

    fn range(&self, op: u16) -> (u8, u8) {
        let r = self.get(op) as u16;
        ((r & 0xff).min(127) as u8, (r >> 8).min(127) as u8)
    }
}

fn timecents(tc: i32) -> f32 {
    if tc <= -12_000 {
        0.0
    } else {
        2f32.powf(tc as f32 / 1200.0)
    }
}

/// Reads an `.sf2` file's preset list.
pub fn presets(path: &Path) -> Result<Vec<PresetInfo>, String> {
    let bytes = read(path)?;
    let lists = lists(&bytes)?;
    let pdta = lists
        .iter()
        .find(|(id, _)| id == b"pdta")
        .ok_or("no pdta list")?;
    let p = parse_pdta(pdta.1)?;
    Ok(p.presets[..p.presets.len() - 1]
        .iter()
        .map(|(i, _)| i.clone())
        .collect())
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    let size = std::fs::metadata(path)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .len();
    if size > MAX_BYTES {
        return Err(format!(
            "{} is larger than {MAX_BYTES} bytes",
            path.display()
        ));
    }
    std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// Picks a preset by `selector`: empty → the first; a number → that index; `bank:program`;
/// or a name (case-insensitive). `presets` is the real preset list (see [`presets`]); the
/// index returned is into it.
pub fn select(presets: &[PresetInfo], selector: &str) -> Result<usize, String> {
    let n = presets.len();
    let sel = selector.trim();
    if sel.is_empty() {
        return Ok(0);
    }
    if let Some((b, p)) = sel.split_once(':') {
        if let (Ok(b), Ok(p)) = (b.trim().parse::<u16>(), p.trim().parse::<u16>()) {
            return presets
                .iter()
                .position(|i| i.bank == b && i.program == p)
                .ok_or_else(|| format!("no preset {b}:{p}"));
        }
    }
    if let Ok(i) = sel.parse::<usize>() {
        return if i < n {
            Ok(i)
        } else {
            Err(format!("preset {i} of {n}"))
        };
    }
    presets
        .iter()
        .position(|i| i.name.eq_ignore_ascii_case(sel))
        .ok_or_else(|| format!("no preset named {sel:?}"))
}

/// Loads one preset (see [`select`] for `selector`) as zones.
pub fn load(path: &Path, selector: &str) -> Result<Loaded, String> {
    let bytes = read(path)?;
    let lists = lists(&bytes)?;
    let find = |want: &[u8; 4]| lists.iter().find(|(id, _)| id == want).map(|(_, b)| *b);
    let sdta = find(b"sdta").ok_or("no sdta list")?;
    let pdta = parse_pdta(find(b"pdta").ok_or("no pdta list")?)?;
    let mut smpl: &[u8] = &[];
    let mut sm24: &[u8] = &[];
    for (id, c) in chunks(sdta) {
        match &id {
            b"smpl" => smpl = c,
            b"sm24" => sm24 = c,
            _ => {}
        }
    }
    let frames = smpl.len() / 2;
    let use24 = sm24.len() >= frames;
    let sample_at = |i: usize| -> f32 {
        let hi = i16::from_le_bytes([smpl[2 * i], smpl[2 * i + 1]]) as i32;
        if use24 {
            ((hi << 8) | sm24[i] as i32) as f32 / 8_388_608.0
        } else {
            hi as f32 / 32_768.0
        }
    };

    let real: Vec<PresetInfo> = pdta.presets[..pdta.presets.len() - 1]
        .iter()
        .map(|(i, _)| i.clone())
        .collect();
    let pi = select(&real, selector)?;
    let (info, first) = pdta.presets[pi].clone();
    let next = pdta.presets[pi + 1].1;
    let mut cache: Vec<Option<Arc<SampleBuf>>> = vec![None; pdta.shdr.len()];
    let mut out = Vec::new();

    let pzones = zones_of(first, next, &pdta.pbag, &pdta.pgen);
    let pglobal = pzones
        .first()
        .filter(|z| !z.gens.iter().any(|(op, _)| *op == g::INSTRUMENT));
    for pz in &pzones {
        let Some(inst) = pz.gens.iter().find(|(op, _)| *op == g::INSTRUMENT) else {
            continue;
        };
        let inst = inst.1 as u16 as usize;
        if inst + 1 >= pdta.insts.len() {
            continue;
        }
        let mut pgen = Gens::defaults();
        // Preset generators are offsets from zero, except the ranges.
        pgen.v = [0; 61];
        pgen.v[g::KEY_RANGE as usize] = 127 << 8;
        pgen.v[g::VEL_RANGE as usize] = 127 << 8;
        if let Some(gz) = pglobal {
            pgen.apply(&gz.gens);
        }
        pgen.apply(&pz.gens);

        let izones = zones_of(
            pdta.insts[inst],
            pdta.insts[inst + 1],
            &pdta.ibag,
            &pdta.igen,
        );
        let iglobal = izones
            .first()
            .filter(|z| !z.gens.iter().any(|(op, _)| *op == g::SAMPLE_ID));
        for iz in &izones {
            let Some(sid) = iz.gens.iter().find(|(op, _)| *op == g::SAMPLE_ID) else {
                continue;
            };
            let sid = sid.1 as u16 as usize;
            let Some(sh) = pdta.shdr.get(sid) else {
                continue;
            };
            let mut ig = Gens::defaults();
            if let Some(gz) = iglobal {
                ig.apply(&gz.gens);
            }
            ig.apply(&iz.gens);
            // Ranges intersect; everything else adds.
            let (ik, pk) = (ig.range(g::KEY_RANGE), pgen.range(g::KEY_RANGE));
            let (iv, pv) = (ig.range(g::VEL_RANGE), pgen.range(g::VEL_RANGE));
            let key = (ik.0.max(pk.0), ik.1.min(pk.1));
            let vel = (iv.0.max(pv.0), iv.1.min(pv.1));
            if key.0 > key.1 || vel.0 > vel.1 {
                continue;
            }
            let add = |op: u16| ig.get(op) + pgen.get(op);

            // Sample addresses, relative to the sample's own start.
            let (s0, e0) = (sh.start as i64, sh.end as i64);
            if e0 <= s0 || e0 as usize > frames {
                continue;
            }
            let off = |fine: u16, coarse: u16| ig.get(fine) as i64 + 32_768 * ig.get(coarse) as i64;
            let start = (off(g::START, g::START_COARSE)).clamp(0, e0 - s0 - 1);
            let end = (e0 - s0 + off(g::END, g::END_COARSE)).clamp(start + 1, e0 - s0);
            let ls = sh.loop_start as i64 - s0 + off(g::LOOP_START, g::LOOP_START_COARSE);
            let le = sh.loop_end as i64 - s0 + off(g::LOOP_END, g::LOOP_END_COARSE);

            let buf = match &cache[sid] {
                Some(b) => Arc::clone(b),
                None => {
                    let left: Vec<f32> = (sh.start as usize..sh.end as usize)
                        .map(sample_at)
                        .collect();
                    let b = Arc::new(SampleBuf {
                        left,
                        right: Vec::new(),
                        rate: sh.rate.max(1) as f32,
                        file_loop: None,
                        file_root: Some(sh.pitch.min(127)),
                    });
                    cache[sid] = Some(Arc::clone(&b));
                    b
                }
            };
            let root = match ig.get(g::ROOT_KEY) {
                k @ 0..=127 => k as u8,
                _ => sh.pitch.min(127),
            };
            let tune = add(g::COARSE_TUNE) as f32
                + (add(g::FINE_TUNE) + sh.correction as i32) as f32 / 100.0;
            let modes = ig.get(g::SAMPLE_MODES) & 3;
            let looped = modes == 1 || modes == 3;
            let vol_env = |op: u16| Some(timecents(add(op)));
            let mut r = Region {
                sample: format!("sf2:{}#{sid}", path.display()),
                lokey: key.0,
                hikey: key.1,
                lovel: vel.0.max(1),
                hivel: vel.1,
                keycenter: Some(root),
                keytrack: ig.get(g::SCALE_TUNING) as f32,
                tune,
                volume: -(add(g::ATTENUATION).max(0) as f32) / 10.0,
                pan: (add(g::PAN).clamp(-500, 500) as f32) / 5.0,
                offset: start as u32,
                end: Some((end - 1) as u32),
                loop_mode: Some(match modes {
                    1 => LoopMode::Continuous,
                    3 => LoopMode::Sustain,
                    _ => LoopMode::NoLoop,
                }),
                ..Region::default()
            };
            if looped && le > ls + 1 {
                r.loop_start = Some(ls.max(0) as u32);
                r.loop_end = Some((le - 1).max(0) as u32);
            }
            r.ampeg = [
                vol_env(g::DELAY),
                vol_env(g::ATTACK),
                vol_env(g::HOLD),
                vol_env(g::DECAY),
                // Sustain is an attenuation in centibels.
                Some(100.0 * 10f32.powf(-(add(g::SUSTAIN).clamp(0, 1440) as f32) / 200.0)),
                vol_env(g::RELEASE),
            ];
            let fc = add(g::CUTOFF);
            if fc < 13_500 {
                r.fil_type = Some(FilterType::LowPass);
                r.cutoff = Some((8.176 * 2f32.powf(fc as f32 / 1200.0)).clamp(10.0, 20_000.0));
                r.resonance = (add(g::Q).clamp(0, 960) as f32) / 10.0;
            }
            let class = ig.get(g::EXCLUSIVE);
            if class != 0 {
                r.group = 1_000 + class as i64;
                r.off_by = Some(1_000 + class as i64);
            }
            out.push((r, buf));
        }
    }
    if out.is_empty() {
        return Err(format!("preset {:?} has no playable zones", info.name));
    }
    Ok(Loaded {
        preset: info,
        zones: out,
    })
}

/// A tiny SoundFont for tests (here and in the tools that load SoundFonts).
#[doc(hidden)]
pub mod tests_support {
    use super::g;

    fn chunk(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut v = id.to_vec();
        v.extend_from_slice(&(body.len() as u32).to_le_bytes());
        v.extend_from_slice(body);
        if body.len() % 2 == 1 {
            v.push(0);
        }
        v
    }

    fn list(id: &[u8; 4], parts: &[Vec<u8>]) -> Vec<u8> {
        let mut body = id.to_vec();
        for p in parts {
            body.extend_from_slice(p);
        }
        chunk(b"LIST", &body)
    }

    fn name(n: &str) -> Vec<u8> {
        let mut v = n.as_bytes().to_vec();
        v.resize(20, 0);
        v
    }

    fn gen(op: u16, amount: i16) -> Vec<u8> {
        let mut v = op.to_le_bytes().to_vec();
        v.extend_from_slice(&amount.to_le_bytes());
        v
    }

    fn range(op: u16, lo: u8, hi: u8) -> Vec<u8> {
        let mut v = op.to_le_bytes().to_vec();
        v.extend_from_slice(&[lo, hi]);
        v
    }

    /// A SoundFont with several presets for tests: `Piano` (bank 0 program 0),
    /// `Ocarina` (0:1, an octave up), `Flute` (0:2, 12 dB down) and `Piano` (1:0, 6 dB down),
    /// all on one looped sine sample. The duplicate `Piano` names and the different tuning and
    /// attenuation give tests distinguishable presets with distinct sounds.
    pub fn multi_preset_sf2() -> Vec<u8> {
        let mut smpl = Vec::new();
        for i in 0..1000 + 46 {
            let x = if i < 1000 {
                (i as f32 / 1000.0 * 10.0 * std::f32::consts::TAU).sin()
            } else {
                0.0
            };
            smpl.extend_from_slice(&((x * 16_000.0) as i16).to_le_bytes());
        }
        // (name, bank, program, coarse tune, attenuation centibels)
        let presets = [
            ("Piano", 0u16, 0u16, 0i16, 0i16),
            ("Ocarina", 0, 1, 12, 0),
            ("Flute", 0, 2, 0, 120),
            ("Piano", 1, 0, 0, 60),
        ];
        let mut phdr = Vec::new();
        let mut pbag = Vec::new();
        let mut pgen = Vec::new();
        let mut pbag_index = 0u16;
        for (preset_name, bank, program, tune, att) in presets {
            // `phdr.bagNdx` is the pbag record index; `pbag.genNdx` is the pgen record index.
            phdr.extend(name(preset_name));
            phdr.extend_from_slice(&program.to_le_bytes());
            phdr.extend_from_slice(&bank.to_le_bytes());
            phdr.extend_from_slice(&pbag_index.to_le_bytes());
            phdr.extend_from_slice(&[0; 12]);
            pbag.extend_from_slice(&((pgen.len() / 4) as u16).to_le_bytes());
            pbag.extend_from_slice(&[0, 0]);
            pgen.extend(gen(g::INSTRUMENT, 0));
            if tune != 0 {
                pgen.extend(gen(g::COARSE_TUNE, tune));
            }
            if att != 0 {
                pgen.extend(gen(g::ATTENUATION, att));
            }
            pbag_index += 1;
        }
        let terminal_gen = (pgen.len() / 4) as u16;
        pbag.extend_from_slice(&terminal_gen.to_le_bytes());
        pbag.extend_from_slice(&[0, 0]);
        pgen.extend(gen(0, 0));
        let mut eop = name("EOP");
        eop.extend_from_slice(&0u16.to_le_bytes());
        eop.extend_from_slice(&0u16.to_le_bytes());
        eop.extend_from_slice(&pbag_index.to_le_bytes());
        eop.extend_from_slice(&[0; 12]);
        phdr.extend(eop);

        let mut inst = name("Inst");
        inst.extend_from_slice(&0u16.to_le_bytes());
        inst.extend(name("EOI"));
        inst.extend_from_slice(&1u16.to_le_bytes());
        // One instrument with one zone: looped, all keys, sample 0.
        let ibag = [0u16, 0, 3, 0]
            .iter()
            .flat_map(|x| x.to_le_bytes())
            .collect::<Vec<_>>();
        let mut igen = gen(g::SAMPLE_MODES, 1);
        igen.extend(range(g::KEY_RANGE, 0, 127));
        igen.extend(gen(g::SAMPLE_ID, 0));
        igen.extend(gen(0, 0));
        let mut shdr = name("sine");
        for v in [0u32, 1000, 100, 900, 44_100] {
            shdr.extend_from_slice(&v.to_le_bytes());
        }
        shdr.extend_from_slice(&[69, 0]);
        shdr.extend_from_slice(&0u16.to_le_bytes());
        shdr.extend_from_slice(&1u16.to_le_bytes());
        shdr.extend(name("EOS"));
        shdr.extend_from_slice(&[0; 26]);
        let mut body = b"sfbk".to_vec();
        body.extend(list(b"INFO", &[chunk(b"ifil", &[2, 0, 1, 0])]));
        body.extend(list(b"sdta", &[chunk(b"smpl", &smpl)]));
        body.extend(list(
            b"pdta",
            &[
                chunk(b"phdr", &phdr),
                chunk(b"pbag", &pbag),
                chunk(b"pmod", &[0; 10]),
                chunk(b"pgen", &pgen),
                chunk(b"inst", &inst),
                chunk(b"ibag", &ibag),
                chunk(b"imod", &[0; 10]),
                chunk(b"igen", &igen),
                chunk(b"shdr", &shdr),
            ],
        ));
        chunk(b"RIFF", &body)
    }

    /// A SoundFont with one 1000-frame sine sample at 44.1 kHz (root 69, looped 100..900) and
    /// one preset ("Test", bank 0 program 5) of one instrument with two zones: keys 0..63 and
    /// 64..127 (the upper one an octave up, 6 dB down, exclusive class 2).
    pub fn tiny_sf2() -> Vec<u8> {
        let mut smpl = Vec::new();
        for i in 0..1000 + 46 {
            let x = if i < 1000 {
                (i as f32 / 1000.0 * 10.0 * std::f32::consts::TAU).sin()
            } else {
                0.0
            };
            smpl.extend_from_slice(&((x * 16_000.0) as i16).to_le_bytes());
        }
        let mut phdr = name("Test");
        phdr.extend_from_slice(&5u16.to_le_bytes()); // program
        phdr.extend_from_slice(&0u16.to_le_bytes()); // bank
        phdr.extend_from_slice(&0u16.to_le_bytes()); // bag
        phdr.extend_from_slice(&[0; 12]);
        let mut eop = name("EOP");
        eop.extend_from_slice(&[0, 0, 0, 0]);
        eop.extend_from_slice(&1u16.to_le_bytes());
        eop.extend_from_slice(&[0; 12]);
        phdr.extend_from_slice(&eop);
        let pbag = [0u16, 0, 1, 0]
            .iter()
            .flat_map(|x| x.to_le_bytes())
            .collect::<Vec<_>>();
        let mut pgen = gen(g::INSTRUMENT, 0);
        pgen.extend(gen(0, 0));
        let mut inst = name("Inst");
        inst.extend_from_slice(&0u16.to_le_bytes());
        inst.extend(name("EOI"));
        inst.extend_from_slice(&3u16.to_le_bytes());
        // Bags: global zone (gens 0..1), zone A (1..4), zone B (4..9), terminal.
        let ibag = [0u16, 0, 1, 0, 4, 0, 9, 0]
            .iter()
            .flat_map(|x| x.to_le_bytes())
            .collect::<Vec<_>>();
        let mut igen = gen(g::SAMPLE_MODES, 1); // global: loop
        igen.extend(range(g::KEY_RANGE, 0, 63));
        igen.extend(gen(g::RELEASE, 0)); // 1 s
        igen.extend(gen(g::SAMPLE_ID, 0));
        igen.extend(range(g::KEY_RANGE, 64, 127));
        igen.extend(gen(g::COARSE_TUNE, 12));
        igen.extend(gen(g::ATTENUATION, 60));
        igen.extend(gen(g::EXCLUSIVE, 2));
        igen.extend(gen(g::SAMPLE_ID, 0));
        igen.extend(gen(0, 0));
        let mut shdr = name("sine");
        for v in [0u32, 1000, 100, 900, 44_100] {
            shdr.extend_from_slice(&v.to_le_bytes());
        }
        shdr.extend_from_slice(&[69, 0]);
        shdr.extend_from_slice(&0u16.to_le_bytes());
        shdr.extend_from_slice(&1u16.to_le_bytes());
        shdr.extend(name("EOS"));
        shdr.extend_from_slice(&[0; 26]);
        let mut body = b"sfbk".to_vec();
        body.extend(list(b"INFO", &[chunk(b"ifil", &[2, 0, 1, 0])]));
        body.extend(list(b"sdta", &[chunk(b"smpl", &smpl)]));
        body.extend(list(
            b"pdta",
            &[
                chunk(b"phdr", &phdr),
                chunk(b"pbag", &pbag),
                chunk(b"pmod", &[0; 10]),
                chunk(b"pgen", &pgen),
                chunk(b"inst", &inst),
                chunk(b"ibag", &ibag),
                chunk(b"imod", &[0; 10]),
                chunk(b"igen", &igen),
                chunk(b"shdr", &shdr),
            ],
        ));
        chunk(b"RIFF", &body)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    pub(crate) use super::tests_support::tiny_sf2;
    use super::*;

    pub(crate) fn write_tiny(name: &str) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!("{name}-{}.sf2", std::process::id()));
        std::fs::write(&p, tiny_sf2()).unwrap();
        p
    }

    #[test]
    fn reads_presets_and_zones() {
        let p = write_tiny("sf2-read");
        let list = presets(&p).unwrap();
        assert_eq!(
            list,
            [PresetInfo {
                name: "Test".into(),
                bank: 0,
                program: 5
            }]
        );
        for sel in ["", "0", "0:5", "test"] {
            let l = load(&p, sel).unwrap();
            assert_eq!(l.zones.len(), 2, "{sel:?}");
        }
        assert!(load(&p, "1").is_err());
        assert!(load(&p, "nope").is_err());
        let l = load(&p, "").unwrap();
        let (a, buf) = &l.zones[0];
        assert_eq!((a.lokey, a.hikey, a.keycenter), (0, 63, Some(69)));
        assert_eq!(a.loop_mode, Some(LoopMode::Continuous));
        assert_eq!((a.loop_start, a.loop_end), (Some(100), Some(899)));
        assert_eq!(a.ampeg[5], Some(1.0));
        assert_eq!(buf.len(), 1000);
        assert_eq!(buf.rate, 44_100.0);
        let (b, buf_b) = &l.zones[1];
        assert_eq!((b.lokey, b.hikey), (64, 127));
        assert_eq!(b.tune, 12.0);
        assert_eq!(b.volume, -6.0);
        assert_eq!((b.group, b.off_by), (1_002, Some(1_002)));
        assert!(Arc::ptr_eq(buf, buf_b), "the sample is decoded once");
        std::fs::remove_file(p).ok();
    }

    #[test]
    fn every_preset_of_the_multi_preset_fixture_loads_with_its_own_zones() {
        let p = std::env::temp_dir().join(format!("sf2-multi-{}.sf2", std::process::id()));
        std::fs::write(&p, tests_support::multi_preset_sf2()).unwrap();
        let list = presets(&p).unwrap();
        let got: Vec<(&str, u16, u16)> = list
            .iter()
            .map(|i| (i.name.as_str(), i.bank, i.program))
            .collect();
        assert_eq!(
            got,
            [
                ("Piano", 0, 0),
                ("Ocarina", 0, 1),
                ("Flute", 0, 2),
                ("Piano", 1, 0),
            ]
        );
        // Every preset, including the duplicate-name second Piano (1:0), has its own zone.
        for (sel, name, tune, volume) in [
            ("0:0", "Piano", 0.0, 0.0),
            ("0:1", "Ocarina", 12.0, 0.0),
            ("0:2", "Flute", 0.0, -12.0),
            ("1:0", "Piano", 0.0, -6.0),
        ] {
            let l = load(&p, sel).unwrap();
            assert_eq!(l.preset.name, name, "{sel}");
            assert_eq!(l.zones.len(), 1, "{sel} should have one playable zone");
            let (r, _) = &l.zones[0];
            assert_eq!((r.lokey, r.hikey), (0, 127), "{sel}");
            assert_eq!(r.tune, tune, "{sel}");
            assert_eq!(r.volume, volume, "{sel}");
        }
        // Piano (1:0) is 6 dB down relative to Piano (0:0).
        let p00 = load(&p, "0:0").unwrap();
        let p10 = load(&p, "1:0").unwrap();
        assert!(
            p10.zones[0].0.volume < p00.zones[0].0.volume,
            "Piano (1:0) is attenuated relative to Piano (0:0)"
        );
        assert_eq!(
            p10.zones[0].0.volume,
            p00.zones[0].0.volume - 6.0,
            "6 dB attenuation margin"
        );
        std::fs::remove_file(p).ok();
    }

    #[test]
    fn select_follows_the_selector_rules() {
        let list = vec![
            PresetInfo {
                name: "Piano".into(),
                bank: 0,
                program: 0,
            },
            PresetInfo {
                name: "Strings".into(),
                bank: 0,
                program: 48,
            },
        ];
        assert_eq!(select(&list, ""), Ok(0));
        assert_eq!(select(&list, " 1 "), Ok(1));
        assert_eq!(select(&list, "0:48"), Ok(1));
        assert_eq!(select(&list, "STRINGS"), Ok(1));
        assert_eq!(select(&list, "2"), Err("preset 2 of 2".into()));
        assert_eq!(select(&list, "1:1"), Err("no preset 1:1".into()));
        assert_eq!(
            select(&list, "nope"),
            Err("no preset named \"nope\"".into())
        );
    }

    #[test]
    fn rejects_other_files() {
        let p = std::env::temp_dir().join(format!("not-sf2-{}.sf2", std::process::id()));
        std::fs::write(&p, b"RIFF\0\0\0\0WAVEfmt ").unwrap();
        assert!(load(&p, "").is_err());
        std::fs::remove_file(p).ok();
    }
}
