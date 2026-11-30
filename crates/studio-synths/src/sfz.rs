//! SFZ parsing: turns an `.sfz` text into a flat list of [`Region`]s, each with every opcode the
//! [`crate::multisampler`] understands resolved through the `<global>` → `<master>` → `<group>`
//! → `<region>` inheritance.
//!
//! Supported: `<control>` (`default_path`, `note_offset`, `octave_offset`, `#define $VAR value`
//! and `$VAR` expansion), `#include "file"` (relative to the including file, nested up to 8
//! deep), `//` and `/* */` comments, note names (`c4`, `f#3`, `db2`; C4 = 60) wherever a key
//! goes, sample paths with spaces and backslashes. Unknown opcodes and headers (`<curve>`,
//! `<effect>`, `<midi>`, ...) are skipped; their names are kept in [`Parsed::unsupported`] so a
//! caller can say what was ignored.
//!
//! The opcodes read are listed on [`Region`]; their units follow the SFZ spec (cents for tune
//! and filter depths, dB for volume and resonance, -100..100 for pan, seconds for times,
//! percent for sustain levels and velocity tracking).

use std::path::{Path, PathBuf};

/// How a region loops.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoopMode {
    NoLoop,
    /// Plays to the end, ignoring note-off.
    OneShot,
    /// Loops for as long as the voice sounds, release included.
    Continuous,
    /// Loops while the key is held, then plays on to the end.
    Sustain,
}

/// What starts a region.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    Attack,
    /// On note-off, at the note's velocity (piano damper and string release noises).
    Release,
    /// Only when no other key is held.
    First,
    /// Only when another key is held.
    Legato,
}

/// The filter types the multisampler runs (all as a 12 dB/oct state-variable filter, which
/// is what `*_1p` and `*_2p` are approximated by).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterType {
    LowPass,
    HighPass,
    BandPass,
    Notch,
}

/// One region with its inherited opcodes resolved. Options are `None` when no header set
/// them, so the instrument can fall back to its own params.
#[derive(Debug, Clone, PartialEq)]
pub struct Region {
    /// `sample`: an absolute path, `factory:<name>`, or a generator (`*sine`, `*saw`,
    /// `*square`, `*triangle`, `*noise`, `*silence`).
    pub sample: String,
    /// `lokey`, `hikey`, `key` (sets both and the key centre).
    pub lokey: u8,
    pub hikey: u8,
    /// `lovel`, `hivel`.
    pub lovel: u8,
    pub hivel: u8,
    /// `pitch_keycenter`; `None` → the sample file's root, else 60.
    pub keycenter: Option<u8>,
    /// `pitch_keytrack`, cents per key (default 100).
    pub keytrack: f32,
    /// `transpose` semitones + `tune` cents, in semitones.
    pub tune: f32,
    /// `volume`, dB.
    pub volume: f32,
    /// `pan`, -100..100.
    pub pan: f32,
    /// `amp_veltrack`, percent (default 100).
    pub amp_veltrack: f32,
    /// `offset`, `end` (inclusive frame; `None` = the sample's end).
    pub offset: u32,
    pub end: Option<u32>,
    /// `delay`, seconds before the region starts sounding.
    pub delay: f32,
    /// `loop_mode` (`None` = loop continuously if the file has a loop, else not).
    pub loop_mode: Option<LoopMode>,
    /// `loop_start`, `loop_end` (inclusive), frames.
    pub loop_start: Option<u32>,
    pub loop_end: Option<u32>,
    /// `loop_crossfade`, seconds.
    pub loop_crossfade: f32,
    pub trigger: Trigger,
    /// `rt_decay`: dB per second the key was held, taken off a release region's level.
    pub rt_decay: f32,
    /// `seq_length`, `seq_position` (round robin; 1-based position).
    pub seq_length: u8,
    pub seq_position: u8,
    /// `lorand`, `hirand` (random layers), 0..1.
    pub lorand: f32,
    pub hirand: f32,
    /// `group` and `off_by` (choke: a new note in group G silences regions with `off_by=G`).
    pub group: i64,
    pub off_by: Option<i64>,
    /// `ampeg_delay`, `ampeg_attack`, `ampeg_hold`, `ampeg_decay`, `ampeg_sustain` (percent),
    /// `ampeg_release`.
    pub ampeg: [Option<f32>; 6],
    /// `fil_type`, `cutoff` (Hz), `resonance` (dB).
    pub fil_type: Option<FilterType>,
    pub cutoff: Option<f32>,
    pub resonance: f32,
    /// `fil_keytrack` (cents/key from `fil_keycenter`), `fil_veltrack` (cents at velocity 127).
    pub fil_keytrack: f32,
    pub fil_keycenter: u8,
    pub fil_veltrack: f32,
    /// `fileg_attack`, `fileg_hold`, `fileg_decay`, `fileg_sustain` (percent), `fileg_release`,
    /// `fileg_depth` (cents).
    pub fileg: [f32; 5],
    pub fileg_depth: f32,
    /// `amplfo_freq`/`amplfo_depth` (dB), `fillfo_freq`/`fillfo_depth` (cents),
    /// `pitchlfo_freq`/`pitchlfo_depth` (cents).
    pub amplfo: (f32, f32),
    pub fillfo: (f32, f32),
    pub pitchlfo: (f32, f32),
}

impl Default for Region {
    fn default() -> Self {
        Self {
            sample: String::new(),
            lokey: 0,
            hikey: 127,
            lovel: 1,
            hivel: 127,
            keycenter: None,
            keytrack: 100.0,
            tune: 0.0,
            volume: 0.0,
            pan: 0.0,
            amp_veltrack: 100.0,
            offset: 0,
            end: None,
            delay: 0.0,
            loop_mode: None,
            loop_start: None,
            loop_end: None,
            loop_crossfade: 0.0,
            trigger: Trigger::Attack,
            rt_decay: 0.0,
            seq_length: 1,
            seq_position: 1,
            lorand: 0.0,
            hirand: 1.0,
            group: 0,
            off_by: None,
            ampeg: [None; 6],
            fil_type: None,
            cutoff: None,
            resonance: 0.0,
            fil_keytrack: 0.0,
            fil_keycenter: 60,
            fil_veltrack: 0.0,
            fileg: [0.0, 0.0, 0.0, 100.0, 0.0],
            fileg_depth: 0.0,
            amplfo: (0.0, 0.0),
            fillfo: (0.0, 0.0),
            pitchlfo: (0.0, 0.0),
        }
    }
}

/// The result of parsing an SFZ file.
#[derive(Debug, Clone, Default)]
pub struct Parsed {
    pub regions: Vec<Region>,
    /// Opcodes and headers that were skipped, each named once.
    pub unsupported: Vec<String>,
}

/// Reads and parses an `.sfz` file; sample paths come out absolute (relative ones resolve
/// against the file's folder and `default_path`).
pub fn load(path: &Path) -> Result<Parsed, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let dir = path.parent().unwrap_or(Path::new(".")).to_path_buf();
    let text = expand_includes(&text, &dir, 0)?;
    Ok(parse(&text, &dir))
}

fn expand_includes(text: &str, dir: &Path, depth: usize) -> Result<String, String> {
    if !text.contains("#include") {
        return Ok(text.to_string());
    }
    if depth >= 8 {
        return Err("#include nested more than 8 deep".into());
    }
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let t = line.trim_start();
        if let Some(rest) = t.strip_prefix("#include") {
            let name = rest.trim().trim_matches('"');
            let p = dir.join(name.replace('\\', "/"));
            let inc = std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
            out.push_str(&expand_includes(&inc, dir, depth + 1)?);
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    Ok(out)
}

/// Parses SFZ text whose relative sample paths resolve against `dir`.
pub fn parse(text: &str, dir: &Path) -> Parsed {
    let text = strip_comments(text);
    let text = expand_defines(&text);
    let mut out = Parsed::default();
    let mut control: Vec<(String, String)> = Vec::new();
    // Opcodes set by <global>, <master>, <group>; a header resets the levels below it.
    let mut levels: [Vec<(String, String)>; 3] = Default::default();
    let mut region: Option<Vec<(String, String)>> = None;
    let mut header = String::new();

    let finish = |region: &mut Option<Vec<(String, String)>>,
                  levels: &[Vec<(String, String)>; 3],
                  control: &[(String, String)],
                  out: &mut Parsed| {
        if let Some(ops) = region.take() {
            let all = levels.iter().flatten().chain(ops.iter());
            if let Some(r) = build_region(all, control, dir, &mut out.unsupported) {
                out.regions.push(r);
            }
        }
    };

    for tok in tokens(&text) {
        match tok {
            Token::Header(h) => {
                finish(&mut region, &levels, &control, &mut out);
                header = h.to_ascii_lowercase();
                match header.as_str() {
                    "control" => {}
                    "global" => levels.iter_mut().for_each(Vec::clear),
                    "master" => levels[1..].iter_mut().for_each(Vec::clear),
                    "group" => levels[2].clear(),
                    "region" => region = Some(Vec::new()),
                    other => note_unsupported(&mut out.unsupported, &format!("<{other}>")),
                }
            }
            Token::Opcode(k, v) => {
                let pair = (k.to_ascii_lowercase(), v);
                match header.as_str() {
                    "control" => control.push(pair),
                    "global" => levels[0].push(pair),
                    "master" => levels[1].push(pair),
                    "group" => levels[2].push(pair),
                    "region" => {
                        if let Some(r) = region.as_mut() {
                            r.push(pair)
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    finish(&mut region, &levels, &control, &mut out);
    out
}

fn note_unsupported(list: &mut Vec<String>, name: &str) {
    if !list.iter().any(|n| n == name) {
        list.push(name.to_string());
    }
}

fn strip_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    loop {
        let line = rest.find("//");
        let block = rest.find("/*");
        match (line, block) {
            (Some(l), b) if b.is_none_or(|b| l < b) => {
                out.push_str(&rest[..l]);
                rest = &rest[l..];
                rest = rest.find('\n').map_or("", |n| &rest[n..]);
            }
            (_, Some(b)) => {
                out.push_str(&rest[..b]);
                rest = &rest[b + 2..];
                rest = rest.find("*/").map_or("", |e| &rest[e + 2..]);
                out.push(' ');
            }
            _ => {
                out.push_str(rest);
                return out;
            }
        }
    }
}

/// `#define $NAME value` lines, applied to the rest of the text (longest names first).
fn expand_defines(text: &str) -> String {
    let mut defs: Vec<(String, String)> = Vec::new();
    let mut body = String::with_capacity(text.len());
    for line in text.lines() {
        let t = line.trim_start();
        if let Some(rest) = t.strip_prefix("#define") {
            let mut parts = rest.split_whitespace();
            if let (Some(name), Some(value)) = (parts.next(), parts.next()) {
                if name.starts_with('$') {
                    defs.push((name.to_string(), value.to_string()));
                }
            }
            body.push('\n');
            continue;
        }
        body.push_str(line);
        body.push('\n');
    }
    if defs.is_empty() {
        return body;
    }
    defs.sort_by_key(|(n, _)| std::cmp::Reverse(n.len()));
    for (n, v) in &defs {
        body = body.replace(n.as_str(), v);
    }
    body
}

enum Token {
    Header(String),
    Opcode(String, String),
}

/// Splits into headers and `key=value` opcodes. A value runs to the next opcode or header,
/// so sample paths may hold spaces; other values are their first word.
fn tokens(text: &str) -> Vec<Token> {
    let mut out = Vec::new();
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_whitespace() {
            i += 1;
        } else if c == b'<' {
            let end = text[i..].find('>').map_or(b.len(), |e| i + e);
            out.push(Token::Header(text[i + 1..end].trim().to_string()));
            i = end + 1;
        } else {
            // A key: up to '='.
            let start = i;
            while i < b.len() && b[i] != b'=' && !b[i].is_ascii_whitespace() && b[i] != b'<' {
                i += 1;
            }
            if i >= b.len() || b[i] != b'=' {
                continue;
            }
            let key = text[start..i].to_string();
            i += 1;
            // The value: up to the start of the next `word=` or `<`, or the end of the line.
            let vstart = i;
            let mut vend = i;
            let mut j = i;
            while j < b.len() && b[j] != b'\n' && b[j] != b'\r' && b[j] != b'<' {
                if b[j].is_ascii_whitespace() {
                    // Does a `word=` start after this run of spaces?
                    let mut k = j;
                    while k < b.len() && (b[k] == b' ' || b[k] == b'\t') {
                        k += 1;
                    }
                    let mut m = k;
                    while m < b.len()
                        && (b[m].is_ascii_alphanumeric() || b[m] == b'_' || b[m] == b'$')
                    {
                        m += 1;
                    }
                    if m > k && m < b.len() && b[m] == b'=' {
                        break;
                    }
                    j = k;
                    continue;
                }
                j += 1;
                vend = j;
            }
            let value = text[vstart..vend].trim();
            let value = if key.eq_ignore_ascii_case("sample") || key == "default_path" {
                value.to_string()
            } else {
                value.split_whitespace().next().unwrap_or("").to_string()
            };
            out.push(Token::Opcode(key, value));
            i = j;
        }
    }
    out
}

/// A key: a MIDI number or a note name (`c4` = 60, `c#4`, `db4`, `c-1` = 0).
pub fn parse_key(v: &str, offset: i32) -> Option<u8> {
    let n: i32 = if let Ok(n) = v.parse::<i32>() {
        n
    } else {
        let lower = v.to_ascii_lowercase();
        let mut c = lower.chars();
        let pc = match c.next()? {
            'c' => 0,
            'd' => 2,
            'e' => 4,
            'f' => 5,
            'g' => 7,
            'a' => 9,
            'b' => 11,
            _ => return None,
        };
        let rest = c.as_str();
        let (acc, rest) = match rest.chars().next() {
            Some('#') => (1, &rest[1..]),
            Some('b') if rest.len() > 1 => (-1, &rest[1..]),
            _ => (0, rest),
        };
        let oct: i32 = rest.parse().ok()?;
        (oct + 1) * 12 + pc + acc
    };
    let n = n + offset;
    (0..=127).contains(&n).then_some(n as u8)
}

fn build_region<'a>(
    ops: impl Iterator<Item = &'a (String, String)>,
    control: &[(String, String)],
    dir: &Path,
    unsupported: &mut Vec<String>,
) -> Option<Region> {
    let mut default_path = PathBuf::new();
    let mut key_offset = 0i32;
    // Where each controller starts (`set_ccN`, else 0) and the range a region wants it in.
    let mut cc_start = [0i32; 128];
    let (mut cc_lo, mut cc_hi) = ([0i32; 128], [127i32; 128]);
    // A keyswitched region plays only while its keyswitch is the one `sw_default` names.
    let (mut sw_last, mut sw_default) = (None::<u8>, None::<u8>);
    for (k, v) in control {
        match k.as_str() {
            "default_path" => default_path = PathBuf::from(v.replace('\\', "/")),
            k if cc_number(k, "set_cc").is_some() => {
                cc_start[cc_number(k, "set_cc").unwrap()] = v.parse::<i32>().unwrap_or(0);
            }
            "note_offset" => key_offset += v.parse::<i32>().unwrap_or(0),
            "octave_offset" => key_offset += 12 * v.parse::<i32>().unwrap_or(0),
            _ => {}
        }
    }
    let mut r = Region::default();
    let (mut transpose, mut tune_cents) = (0.0f32, 0.0f32);
    let f = |v: &str| v.parse::<f32>().ok();
    let ops = with_cc_modulation(ops, &cc_start);
    for (k, v) in ops.iter().map(|(k, v)| (k, v)) {
        let key = |v: &str| parse_key(v, key_offset);
        let pct = |v: &str| f(v).map(|x| x.clamp(0.0, 100.0));
        match k.as_str() {
            "sample" => r.sample = v.clone(),
            "lokey" => r.lokey = key(v).unwrap_or(r.lokey),
            "hikey" => r.hikey = key(v).unwrap_or(r.hikey),
            "key" => {
                if let Some(n) = key(v) {
                    (r.lokey, r.hikey, r.keycenter) = (n, n, Some(n));
                }
            }
            "lovel" => r.lovel = v.parse::<u8>().unwrap_or(r.lovel).min(127),
            "hivel" => r.hivel = v.parse::<u8>().unwrap_or(r.hivel).min(127),
            "pitch_keycenter" => r.keycenter = key(v).or(r.keycenter),
            "pitch_keytrack" => r.keytrack = f(v).unwrap_or(r.keytrack),
            "transpose" => transpose = f(v).unwrap_or(0.0),
            "tune" | "pitch" => tune_cents = f(v).unwrap_or(0.0),
            "volume" | "gain" => r.volume = f(v).unwrap_or(0.0).clamp(-144.0, 24.0),
            "pan" => r.pan = f(v).unwrap_or(0.0).clamp(-100.0, 100.0),
            "amp_veltrack" => r.amp_veltrack = f(v).unwrap_or(100.0).clamp(-100.0, 100.0),
            "offset" => r.offset = v.parse().unwrap_or(0),
            "end" => r.end = v.parse().ok(),
            "delay" => r.delay = f(v).unwrap_or(0.0).clamp(0.0, 100.0),
            "loop_mode" | "loopmode" => {
                r.loop_mode = match v.as_str() {
                    "no_loop" => Some(LoopMode::NoLoop),
                    "one_shot" => Some(LoopMode::OneShot),
                    "loop_continuous" => Some(LoopMode::Continuous),
                    "loop_sustain" => Some(LoopMode::Sustain),
                    _ => r.loop_mode,
                }
            }
            "loop_start" | "loopstart" => r.loop_start = v.parse().ok(),
            "loop_end" | "loopend" => r.loop_end = v.parse().ok(),
            "loop_crossfade" => r.loop_crossfade = f(v).unwrap_or(0.0).clamp(0.0, 10.0),
            "trigger" => {
                r.trigger = match v.as_str() {
                    "release" | "release_key" => Trigger::Release,
                    "first" => Trigger::First,
                    "legato" => Trigger::Legato,
                    _ => Trigger::Attack,
                }
            }
            "rt_decay" => r.rt_decay = f(v).unwrap_or(0.0).clamp(0.0, 200.0),
            "seq_length" => r.seq_length = v.parse::<u8>().unwrap_or(1).clamp(1, 100),
            "seq_position" => r.seq_position = v.parse::<u8>().unwrap_or(1).clamp(1, 100),
            "lorand" => r.lorand = f(v).unwrap_or(0.0).clamp(0.0, 1.0),
            "hirand" => r.hirand = f(v).unwrap_or(1.0).clamp(0.0, 1.0),
            "group" => r.group = v.parse().unwrap_or(0),
            "off_by" => r.off_by = v.parse().ok(),
            "ampeg_delay" => r.ampeg[0] = f(v),
            "ampeg_attack" => r.ampeg[1] = f(v),
            "ampeg_hold" => r.ampeg[2] = f(v),
            "ampeg_decay" => r.ampeg[3] = f(v),
            "ampeg_sustain" => r.ampeg[4] = pct(v),
            "ampeg_release" => r.ampeg[5] = f(v),
            "fil_type" | "filtype" => {
                r.fil_type = match v.as_str() {
                    "lpf_1p" | "lpf_2p" | "lpf_4p" | "lpf_6p" | "lpf_2p_sv" => {
                        Some(FilterType::LowPass)
                    }
                    "hpf_1p" | "hpf_2p" | "hpf_4p" | "hpf_6p" | "hpf_2p_sv" => {
                        Some(FilterType::HighPass)
                    }
                    "bpf_1p" | "bpf_2p" | "bpf_2p_sv" => Some(FilterType::BandPass),
                    "brf_1p" | "brf_2p" | "brf_2p_sv" => Some(FilterType::Notch),
                    _ => r.fil_type,
                }
            }
            "cutoff" => r.cutoff = f(v).map(|c| c.clamp(10.0, 24_000.0)),
            "resonance" => r.resonance = f(v).unwrap_or(0.0).clamp(0.0, 40.0),
            "fil_keytrack" => r.fil_keytrack = f(v).unwrap_or(0.0).clamp(0.0, 1200.0),
            "fil_keycenter" => r.fil_keycenter = key(v).unwrap_or(60),
            "fil_veltrack" => r.fil_veltrack = f(v).unwrap_or(0.0).clamp(-9600.0, 9600.0),
            "fileg_attack" => r.fileg[0] = f(v).unwrap_or(0.0),
            "fileg_hold" => r.fileg[1] = f(v).unwrap_or(0.0),
            "fileg_decay" => r.fileg[2] = f(v).unwrap_or(0.0),
            "fileg_sustain" => r.fileg[3] = pct(v).unwrap_or(100.0),
            "fileg_release" => r.fileg[4] = f(v).unwrap_or(0.0),
            "fileg_depth" => r.fileg_depth = f(v).unwrap_or(0.0).clamp(-12_000.0, 12_000.0),
            "amplfo_freq" => r.amplfo.0 = f(v).unwrap_or(0.0).clamp(0.0, 20.0),
            "amplfo_depth" => r.amplfo.1 = f(v).unwrap_or(0.0).clamp(-10.0, 10.0),
            "fillfo_freq" => r.fillfo.0 = f(v).unwrap_or(0.0).clamp(0.0, 20.0),
            "fillfo_depth" => r.fillfo.1 = f(v).unwrap_or(0.0).clamp(-1200.0, 1200.0),
            "pitchlfo_freq" => r.pitchlfo.0 = f(v).unwrap_or(0.0).clamp(0.0, 20.0),
            "pitchlfo_depth" => r.pitchlfo.1 = f(v).unwrap_or(0.0).clamp(-1200.0, 1200.0),
            // A region that wants a controller in a range (`locc107=16`, `hicc107=31`): the
            // sampler plays the controllers' start values, so a region outside them is never
            // heard (unison layers, pedal-down noises, ...) and is left out.
            "sw_last" => sw_last = key(v),
            "sw_default" => sw_default = key(v),
            // The keyswitch range only says where the switches are.
            "sw_lokey" | "sw_hikey" => {}
            k if cc_number(k, "locc").is_some() => {
                cc_lo[cc_number(k, "locc").unwrap()] = v.parse().unwrap_or(0);
            }
            k if cc_number(k, "hicc").is_some() => {
                cc_hi[cc_number(k, "hicc").unwrap()] = v.parse().unwrap_or(127);
            }
            other => note_unsupported(unsupported, other),
        }
    }
    if r.sample.is_empty() {
        return None;
    }
    if (0..128).any(|n| cc_start[n] < cc_lo[n] || cc_start[n] > cc_hi[n]) {
        return None;
    }
    // The sampler has no keyswitch state: the default articulation is the one that plays (a
    // bank that names no default keeps all of its keyswitched regions, as before).
    if let (Some(last), Some(def)) = (sw_last, sw_default) {
        if last != def {
            return None;
        }
    }
    r.tune = transpose + tune_cents / 100.0;
    if r.lokey > r.hikey {
        std::mem::swap(&mut r.lokey, &mut r.hikey);
    }
    if r.lovel > r.hivel {
        std::mem::swap(&mut r.lovel, &mut r.hivel);
    }
    r.seq_position = r.seq_position.min(r.seq_length);
    r.sample = resolve_sample(&r.sample, &default_path, dir);
    Some(r)
}

/// The opcodes with each `<opcode>_onccN=amount` folded in at controller N's start value:
/// `ampeg_sustain_oncc103=100` with `set_cc103=127` is a sustain of 100 %. The sampler does not
/// follow controllers while playing, but a bank made for a player that does (a bowed string
/// whose envelope hangs on the mod wheel and a few knobs) needs this to sound at all.
fn with_cc_modulation<'a>(
    ops: impl Iterator<Item = &'a (String, String)>,
    cc_start: &[i32; 128],
) -> Vec<(String, String)> {
    let ops: Vec<(String, String)> = ops.cloned().collect();
    // Each `<opcode>_onccN` once (the later one wins, as a region's overrides its group's), then
    // every controller that moves an opcode adds to it.
    let mut mods: Vec<(&str, usize, f32)> = Vec::new();
    for (k, v) in &ops {
        let Some((base, n)) = k.rsplit_once("_oncc") else {
            continue;
        };
        let (Some(n), Ok(amount)) = (
            n.parse::<usize>().ok().filter(|n| *n < 128),
            v.parse::<f32>(),
        ) else {
            continue;
        };
        match mods.iter_mut().find(|m| m.0 == base && m.1 == n) {
            Some(m) => m.2 = amount,
            None => mods.push((base, n, amount)),
        }
    }
    let mut extra: Vec<(String, f32)> = Vec::new();
    for (base, n, amount) in mods {
        if cc_start[n] == 0 {
            continue;
        }
        let delta = amount * cc_start[n] as f32 / 127.0;
        match extra.iter_mut().find(|e| e.0 == base) {
            Some(e) => e.1 += delta,
            None => {
                let current = ops
                    .iter()
                    .rev()
                    .find(|(b, _)| b == base)
                    .and_then(|(_, b)| b.parse::<f32>().ok())
                    .unwrap_or(if base == "ampeg_sustain" { 100.0 } else { 0.0 });
                extra.push((base.to_string(), current + delta));
            }
        }
    }
    let extra: Vec<(String, String)> = extra.into_iter().map(|(b, v)| (b, v.to_string())).collect();
    let mut ops = ops;
    ops.extend(extra);
    ops
}

/// The controller number in an opcode like `locc107` (`prefix` + digits), if it is one.
fn cc_number(opcode: &str, prefix: &str) -> Option<usize> {
    let n: usize = opcode.strip_prefix(prefix)?.parse().ok()?;
    (n < 128).then_some(n)
}

fn resolve_sample(s: &str, default_path: &Path, dir: &Path) -> String {
    let s = s.trim();
    if s.starts_with('*') || s.starts_with("factory:") {
        return s.to_string();
    }
    let p = PathBuf::from(s.replace('\\', "/"));
    if p.is_absolute() {
        return p.to_string_lossy().into_owned();
    }
    dir.join(default_path)
        .join(p)
        .to_string_lossy()
        .into_owned()
}

/// Parses one region from inline opcodes (`"sample=x.wav lokey=36 hikey=48 ..."`), as the
/// multisampler's `region.<name>` data holds; relative paths resolve against `dir`.
pub fn parse_region(opcodes: &str, dir: &Path) -> Result<Region, String> {
    let text = format!("<region> {opcodes}");
    let p = parse(&text, dir);
    p.regions
        .into_iter()
        .next()
        .ok_or_else(|| "no `sample=` opcode".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(text: &str) -> Parsed {
        parse(text, Path::new("/lib"))
    }

    #[test]
    fn regions_wanting_a_controller_outside_its_start_value_are_left_out() {
        // Controller 107 starts at 0 (nothing said): the one-voice group is heard, the
        // eight-voice one (locc107=16) is not; `set_cc` moves the start, a region's own range
        // overrides its group's, and `xfin_locc` is not a condition.
        let text = |set: &str| {
            format!(
                r"<control> {set}
                <group> hicc107=15
                <region> sample=one.wav key=60
                <group> locc107=16 hicc107=31
                <region> sample=eight.wav key=60
                <region> sample=widened.wav key=61 locc107=0 hicc107=127
                <group> xfin_locc1=0 xfin_hicc1=10
                <region> sample=fade.wav key=62"
            )
        };
        let names = |t: &str| -> Vec<String> {
            p(t).regions
                .iter()
                .map(|r| r.sample.rsplit('/').next().unwrap().to_string())
                .collect()
        };
        assert_eq!(names(&text("")), ["one.wav", "widened.wav", "fade.wav"]);
        assert_eq!(
            names(&text("set_cc107=20")),
            ["eight.wav", "widened.wav", "fade.wav"]
        );
    }

    #[test]
    fn controllers_on_one_opcode_add_up_and_a_keyswitch_default_picks_the_articulation() {
        let r = &p(r"<control> set_cc1=127 set_cc2=127
            <region> sample=a.wav key=60 tune_oncc1=100 tune_oncc2=100")
        .regions[0];
        assert!(
            (r.tune - 2.0).abs() < 1e-4,
            "both controllers add: {}",
            r.tune
        );
        // A group's modulation is replaced by the region's own for the same controller.
        let r = &p(r"<control> set_cc1=127
            <group> tune_oncc1=1200
            <region> sample=a.wav key=60 tune_oncc1=100")
        .regions[0];
        assert!((r.tune - 1.0).abs() < 1e-4, "{}", r.tune);

        // Staccato (25) is the default keyswitch: only its regions play; no default, all play.
        let names = |t: &str| -> Vec<String> {
            p(t).regions
                .iter()
                .map(|r| r.sample.rsplit('/').next().unwrap().to_string())
                .collect()
        };
        let bank = |sw: &str| {
            format!(
                r"<global> {sw} sw_lokey=24 sw_hikey=26
                <group> sw_last=24 <region> sample=ss.wav key=36
                <group> sw_last=25 <region> sample=s.wav key=36
                <group> sw_last=26 <region> sample=sus.wav key=36
                <group> <region> sample=plain.wav key=40"
            )
        };
        assert_eq!(names(&bank("sw_default=25")), ["s.wav", "plain.wav"]);
        assert_eq!(
            names(&bank("")),
            ["ss.wav", "s.wav", "sus.wav", "plain.wav"]
        );
    }

    #[test]
    fn controller_modulation_is_folded_in_at_the_start_value() {
        let r = &p(r"<control> set_cc103=127 set_cc10=64
            <global> ampeg_sustain=0 ampeg_attack=0.001 pan=-100
              ampeg_sustain_oncc103=100 ampeg_attack_oncc100=0.3 pan_oncc10=200
            <region> sample=a.wav key=60")
        .regions[0];
        assert_eq!(r.ampeg[4], Some(100.0), "sustain follows its controller");
        assert_eq!(
            r.ampeg[1],
            Some(0.001),
            "a controller still at 0 changes nothing"
        );
        assert!(r.pan.abs() < 1.0, "pan {}", r.pan);
    }

    #[test]
    fn inheritance_and_paths() {
        let s = p(r"
            <control> default_path=Samples\Piano\
            <global> volume=-3 ampeg_release=0.8
            <group> lovel=1 hivel=64 seq_length=2
            <region> sample=A0 soft.wav key=a0 seq_position=1
            <region> sample=A0 soft rr2.wav key=21 seq_position=2 // second take
            <group> lovel=65 hivel=127 trigger=release rt_decay=6
            /* release noise */
            <region> sample=rel.wav lokey=c4 hikey=c5 pitch_keycenter=c4 volume=-12
        ");
        assert_eq!(s.regions.len(), 3);
        let a = &s.regions[0];
        assert_eq!(a.sample, "/lib/Samples/Piano/A0 soft.wav");
        assert_eq!((a.lokey, a.hikey, a.keycenter), (21, 21, Some(21)));
        assert_eq!((a.lovel, a.hivel), (1, 64));
        assert_eq!(a.volume, -3.0);
        assert_eq!(a.ampeg[5], Some(0.8));
        assert_eq!((a.seq_length, a.seq_position), (2, 1));
        assert_eq!(s.regions[1].sample, "/lib/Samples/Piano/A0 soft rr2.wav");
        assert_eq!(s.regions[1].seq_position, 2);
        let r = &s.regions[2];
        assert_eq!(r.trigger, Trigger::Release);
        assert_eq!((r.lokey, r.hikey, r.keycenter), (60, 72, Some(60)));
        assert_eq!(r.volume, -12.0, "a region's opcode wins over the global's");
        assert_eq!(r.rt_decay, 6.0);
        assert_eq!((r.lovel, r.hivel), (65, 127));
    }

    #[test]
    fn a_new_group_forgets_the_last_groups_opcodes() {
        let s = p("<group> transpose=12 <region> sample=a.wav <group> <region> sample=b.wav");
        assert_eq!(s.regions[0].tune, 12.0);
        assert_eq!(s.regions[1].tune, 0.0);
    }

    #[test]
    fn loops_filters_envelopes_and_lfos() {
        let s = p(
            "<region> sample=*sine loop_mode=loop_sustain loop_start=100 loop_end=1099 \
                   loop_crossfade=0.01 fil_type=hpf_2p cutoff=500 resonance=6 fil_keytrack=100 \
                   fileg_attack=0.1 fileg_depth=1200 fileg_sustain=50 ampeg_attack=0.02 \
                   ampeg_sustain=80 pitchlfo_freq=5 pitchlfo_depth=20 tune=-50 transpose=-1 \
                   group=1 off_by=2 lorand=0.5 hirand=1 offset=10 end=5000 delay=0.25",
        );
        let r = &s.regions[0];
        assert_eq!(r.sample, "*sine");
        assert_eq!(r.loop_mode, Some(LoopMode::Sustain));
        assert_eq!((r.loop_start, r.loop_end), (Some(100), Some(1099)));
        assert_eq!(r.loop_crossfade, 0.01);
        assert_eq!(r.fil_type, Some(FilterType::HighPass));
        assert_eq!(
            (r.cutoff, r.resonance, r.fil_keytrack),
            (Some(500.0), 6.0, 100.0)
        );
        assert_eq!((r.fileg[0], r.fileg[3], r.fileg_depth), (0.1, 50.0, 1200.0));
        assert_eq!((r.ampeg[1], r.ampeg[4]), (Some(0.02), Some(80.0)));
        assert_eq!(r.pitchlfo, (5.0, 20.0));
        assert!((r.tune + 1.5).abs() < 1e-6);
        assert_eq!((r.group, r.off_by), (1, Some(2)));
        assert_eq!((r.lorand, r.hirand), (0.5, 1.0));
        assert_eq!((r.offset, r.end, r.delay), (10, Some(5000), 0.25));
    }

    #[test]
    fn defines_offsets_and_unknown_opcodes() {
        let s = p(
            "#define $KEY 48\n<control> note_offset=12\n<region> sample=a.wav key=$KEY \
                   amp_velcurve_1=0.5\n<curve> v000=0\n",
        );
        assert_eq!(s.regions[0].lokey, 60);
        assert!(s.unsupported.iter().any(|u| u == "amp_velcurve_1"));
        assert!(s.unsupported.iter().any(|u| u == "<curve>"));
    }

    #[test]
    fn note_names() {
        assert_eq!(parse_key("c4", 0), Some(60));
        assert_eq!(parse_key("C#4", 0), Some(61));
        assert_eq!(parse_key("db4", 0), Some(61));
        assert_eq!(parse_key("c-1", 0), Some(0));
        assert_eq!(parse_key("g9", 0), Some(127));
        assert_eq!(parse_key("x", 0), None);
    }

    #[test]
    fn includes_and_inline_regions() {
        let dir = std::env::temp_dir().join(format!("sfz-inc-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("common.sfzh"), "<group> volume=-6\n").unwrap();
        std::fs::write(
            dir.join("main.sfz"),
            "#include \"common.sfzh\"\n<region> sample=x.wav key=60\n",
        )
        .unwrap();
        let s = load(&dir.join("main.sfz")).unwrap();
        assert_eq!(s.regions.len(), 1);
        assert_eq!(s.regions[0].volume, -6.0);
        assert_eq!(s.regions[0].sample, dir.join("x.wav").to_string_lossy());
        let r = parse_region("sample=factory:piano lokey=40 hikey=50", &dir).unwrap();
        assert_eq!(
            (r.lokey, r.hikey, r.sample.as_str()),
            (40, 50, "factory:piano")
        );
        assert!(parse_region("lokey=1", &dir).is_err());
        std::fs::remove_dir_all(dir).ok();
    }
}
