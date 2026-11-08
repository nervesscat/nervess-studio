//! The factory sound library, preset by preset: every preset of every instrument plays a short
//! phrase, and every preset of every effect processes a short drum-and-synth loop. Each render
//! must not be silent, must not clip, and must sit inside a loudness window, so a preset picked
//! from the browser lands at roughly the level of its neighbours.
//!
//! Loudness is measured like ITU-R BS.1770 (K-weighting, 400 ms blocks, absolute and relative
//! gates), in LUFS. Set `PRESET_REPORT=1` to print the table this test measures.

use studio_device::{Effect, Instrument, Preset};

const SR: f32 = 48_000.0;
/// Two seconds: one bar at 120 BPM.
const FRAMES: usize = 96_000;
/// The level windows, in LUFS. Instruments play at a typical velocity and presets are levelled
/// to about -18 LUFS (one-shot drums and plucks sit a little lower: their phrase has gaps).
/// Effects get a loop at -20 LUFS and should stay near it; mastering limiters may push it up.
const INSTRUMENT_LUFS: (f32, f32) = (-32.0, -11.0);
const EFFECT_LUFS: (f32, f32) = (-30.0, -9.0);
/// Peak above which a sample counts as clipping (before any master limiter).
const CLIP: f32 = 1.0;
/// Largest mean offset allowed over the render: instruments AC-couple their outputs.
const MAX_DC: f32 = 0.03;
/// Fewest presets a device ships. The factory banks aim for 16+ per instrument and 8+ per
/// effect; a newly added device may land with a smaller bank, but never a token one.
const MIN_INSTRUMENT_PRESETS: usize = 8;
const MIN_EFFECT_PRESETS: usize = 6;

/// Devices whose level depends on data they are given (the sampler plays whatever sample it is
/// loaded with), so they are checked for clean output but not for level.
const NEEDS_DATA: &[&str] = &["synth.sampler", "synth.external"];
/// Devices that make no sound of their own (an external instrument plays hardware over MIDI),
/// so ship no sound presets.
const NO_SOUND: &[&str] = &["synth.external"];
/// Effects whose output depends on when they are engaged: a freeze preset that starts frozen
/// holds whatever was in its buffer (silence, in a fresh device); an auto swell rises again on
/// every attack, so with the busy loop its slow presets never reach full level.
const STATEFUL_FX: &[&str] = &["fx.freeze", "fx.swell"];

/// K-weighting at 48 kHz (BS.1770): a high shelf then a high pass.
struct KWeight {
    s: [[f64; 4]; 2],
}

impl KWeight {
    const B1: [f64; 3] = [
        1.535_124_859_586_97,
        -2.691_696_189_406_38,
        1.198_392_810_852_85,
    ];
    const A1: [f64; 2] = [-1.690_659_293_182_41, 0.732_480_774_215_85];
    const B2: [f64; 3] = [1.0, -2.0, 1.0];
    const A2: [f64; 2] = [-1.990_047_454_833_98, 0.990_072_250_366_21];

    fn new() -> Self {
        KWeight { s: [[0.0; 4]; 2] }
    }

    fn biquad(s: &mut [f64; 4], b: [f64; 3], a: [f64; 2], x: f64) -> f64 {
        let y = b[0] * x + b[1] * s[0] + b[2] * s[1] - a[0] * s[2] - a[1] * s[3];
        s[1] = s[0];
        s[0] = x;
        s[3] = s[2];
        s[2] = y;
        y
    }

    fn run(&mut self, x: f32) -> f64 {
        let y = Self::biquad(&mut self.s[0], Self::B1, Self::A1, x as f64);
        Self::biquad(&mut self.s[1], Self::B2, Self::A2, y)
    }
}

thread_local! {
    static MOMENTARY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Integrated loudness of a stereo buffer, LUFS (or -inf for silence).
fn lufs(l: &[f32], r: &[f32]) -> f32 {
    let (mut kl, mut kr) = (KWeight::new(), KWeight::new());
    let power: Vec<f64> = l
        .iter()
        .zip(r)
        .map(|(&a, &b)| {
            let (a, b) = (kl.run(a), kr.run(b));
            a * a + b * b
        })
        .collect();
    let block = (0.4 * SR) as usize;
    let hop = block / 4;
    let mut blocks = Vec::new();
    let mut start = 0;
    while start + block <= power.len() {
        blocks.push(power[start..start + block].iter().sum::<f64>() / block as f64);
        start += hop;
    }
    let loud = |p: f64| -0.691 + 10.0 * p.log10();
    if MOMENTARY.with(|m| m.get()) {
        return blocks
            .iter()
            .copied()
            .fold(f64::NEG_INFINITY, |m, p| m.max(loud(p))) as f32;
    }
    let gated: Vec<f64> = blocks
        .iter()
        .copied()
        .filter(|&p| loud(p) > -70.0)
        .collect();
    if gated.is_empty() {
        return f32::NEG_INFINITY;
    }
    let mean = gated.iter().sum::<f64>() / gated.len() as f64;
    let rel = loud(mean) - 10.0;
    let kept: Vec<f64> = gated.into_iter().filter(|&p| loud(p) > rel).collect();
    loud(kept.iter().sum::<f64>() / kept.len() as f64) as f32
}

struct Measure {
    peak: f32,
    lufs: f32,
    max_m: f32,
    dc: f32,
    finite: bool,
}

fn measure(l: &[f32], r: &[f32]) -> Measure {
    let finite = l.iter().chain(r).all(|x| x.is_finite());
    let peak = l.iter().chain(r).fold(0f32, |m, x| m.max(x.abs()));
    let dc = (l.iter().chain(r).map(|&x| x as f64).sum::<f64>() / (2 * l.len()) as f64) as f32;
    Measure {
        peak,
        lufs: if finite { lufs(l, r) } else { f32::NAN },
        max_m: if finite {
            MOMENTARY.with(|m| m.set(true));
            let v = lufs(l, r);
            MOMENTARY.with(|m| m.set(false));
            v
        } else {
            f32::NAN
        },
        dc,
        finite,
    }
}

/// (frame, pitch, velocity; 0 = note off). A melodic phrase around middle C with a chord.
const PHRASE: &[(usize, u8, f32)] = &[
    (0, 48, 0.8),
    (10_000, 48, 0.0),
    (12_000, 55, 0.7),
    (22_000, 55, 0.0),
    (24_000, 60, 0.8),
    (34_000, 60, 0.0),
    (36_000, 64, 0.7),
    (46_000, 64, 0.0),
    (48_000, 60, 0.75),
    (48_000, 64, 0.75),
    (48_000, 67, 0.75),
    (84_000, 60, 0.0),
    (84_000, 64, 0.0),
    (84_000, 67, 0.0),
];

/// Kick, snare and hats on the General MIDI drum map, 8th notes.
fn drum_phrase() -> Vec<(usize, u8, f32)> {
    let mut v = Vec::new();
    for step in 0..8 {
        let at = step * 12_000;
        v.push((at, 42, 0.6));
        if step % 4 == 0 {
            v.push((at, 36, 0.9));
        }
        if step % 4 == 2 {
            v.push((at, 38, 0.8));
        }
    }
    v
}

/// Drum kits, and the slicer (its slices sit on notes 36 up, its default loop is a drum bar).
fn is_drums(kind: &str) -> bool {
    kind.contains("drum") || kind == "synth.slicer"
}

fn play(inst: &mut dyn Instrument, events: &[(usize, u8, f32)]) -> (Vec<f32>, Vec<f32>) {
    let mut events = events.to_vec();
    events.sort_by_key(|e| e.0);
    let (mut l, mut r) = (vec![0.0; FRAMES], vec![0.0; FRAMES]);
    let mut pos = 0;
    let mut ev = events.iter().peekable();
    while pos < FRAMES {
        while let Some(&&(at, pitch, vel)) = ev.peek() {
            if at > pos {
                break;
            }
            if vel > 0.0 {
                inst.note_on(pitch, vel);
            } else {
                inst.note_off(pitch);
            }
            ev.next();
        }
        let next = ev.peek().map_or(FRAMES, |e| e.0);
        let n = 256.min(FRAMES - pos).min(next - pos);
        inst.render(&mut l[pos..pos + n], &mut r[pos..pos + n]);
        pos += n;
    }
    (l, r)
}

fn apply(set: &mut dyn FnMut(&str, f32), preset: &Preset) {
    for &(id, v) in preset.params {
        set(id, v);
    }
}

fn instrument_render(kind: &str, preset: Option<&Preset>) -> (Vec<f32>, Vec<f32>) {
    let mut d = studio_synths::create(kind, SR).unwrap();
    if let Some(p) = preset {
        apply(&mut |id, v| d.set_param(id, v), p);
    }
    if is_drums(kind) {
        play(d.as_mut(), &drum_phrase())
    } else {
        play(d.as_mut(), PHRASE)
    }
}

/// The loop effects process: synth.basic on the phrase plus synth.drums, scaled to about -20 LUFS.
fn effect_input() -> (Vec<f32>, Vec<f32>) {
    let (mut l, mut r) = instrument_render("synth.basic", None);
    let (dl, dr) = instrument_render("synth.drums", None);
    for i in 0..FRAMES {
        l[i] += dl[i];
        r[i] += dr[i];
    }
    let g = 10f32.powf((-20.0 - lufs(&l, &r)) / 20.0);
    l.iter_mut().chain(r.iter_mut()).for_each(|x| *x *= g);
    (l, r)
}

fn effect_render(
    kind: &str,
    preset: Option<&Preset>,
    input: &(Vec<f32>, Vec<f32>),
) -> (Vec<f32>, Vec<f32>) {
    let mut d = studio_fx::create(kind, SR).unwrap();
    d.set_tempo(120.0);
    if let Some(p) = preset {
        apply(&mut |id, v| d.set_param(id, v), p);
    }
    // As the engine does after loading a device: smoothed parameters start at their values
    // instead of gliding there from the defaults.
    d.reset();
    let (mut l, mut r) = input.clone();
    for (bl, br) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
        d.process(bl, br);
    }
    (l, r)
}

struct Row {
    device: String,
    preset: String,
    /// Presets made to be keyed by another track (tagged "sidechain"): fed no key, a ducking
    /// preset may sit well under its neighbours, so only clean output is checked.
    keyed: bool,
    m: Measure,
}

fn check(rows: &[Row], window: (f32, f32), exempt: &[&str], problems: &mut Vec<String>) {
    for row in rows {
        let label = format!("{} [{}]", row.device, row.preset);
        let m = &row.m;
        if !m.finite {
            problems.push(format!("{label}: non-finite output"));
            continue;
        }
        if m.peak > CLIP {
            problems.push(format!("{label}: clips, peak {:.2}", m.peak));
        }
        if m.dc.abs() > MAX_DC {
            problems.push(format!("{label}: DC offset {:.3}", m.dc));
        }
        if row.keyed || exempt.contains(&row.device.as_str()) {
            continue;
        }
        if !(m.lufs > window.0 && m.lufs < window.1) {
            problems.push(format!("{label}: {:.1} LUFS, outside {:?}", m.lufs, window));
        }
    }
}

fn report(rows: &[Row]) {
    if std::env::var_os("PRESET_REPORT").is_none() {
        return;
    }
    for row in rows {
        println!(
            "{:<20} {:<28} peak {:>6.3}  {:>6.1} LUFS  {:>6.1} M  dc {:>7.4}",
            row.device, row.preset, row.m.peak, row.m.lufs, row.m.max_m, row.m.dc
        );
    }
}

#[test]
fn every_instrument_preset_is_audible_clean_and_levelled() {
    let mut rows = Vec::new();
    let mut problems = Vec::new();
    for info in studio_synths::infos() {
        let presets = studio_synths::create(info.kind, SR).unwrap().presets();
        for p in std::iter::once(None).chain(presets.iter().map(Some)) {
            let (l, r) = instrument_render(info.kind, p);
            rows.push(Row {
                device: info.kind.to_string(),
                preset: p.map_or("(defaults)".into(), |p| p.name.to_string()),
                keyed: p.is_some_and(|p| p.tags.contains(&"sidechain")),
                m: measure(&l, &r),
            });
        }
    }
    report(&rows);
    check(&rows, INSTRUMENT_LUFS, NEEDS_DATA, &mut problems);
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
}

#[test]
fn every_effect_preset_is_clean_and_levelled() {
    let input = effect_input();
    let mut rows = Vec::new();
    let mut problems = Vec::new();
    for info in studio_fx::infos() {
        let presets = studio_fx::create(info.kind, SR).unwrap().presets();
        for p in std::iter::once(None).chain(presets.iter().map(Some)) {
            let (l, r) = effect_render(info.kind, p, &input);
            rows.push(Row {
                device: info.kind.to_string(),
                preset: p.map_or("(defaults)".into(), |p| p.name.to_string()),
                keyed: p.is_some_and(|p| p.tags.contains(&"sidechain")),
                m: measure(&l, &r),
            });
        }
    }
    report(&rows);
    check(&rows, EFFECT_LUFS, STATEFUL_FX, &mut problems);
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
}

#[test]
fn every_device_ships_a_full_preset_bank() {
    let mut short = Vec::new();
    for info in studio_synths::infos() {
        let n = studio_synths::create(info.kind, SR)
            .unwrap()
            .presets()
            .len();
        if n < MIN_INSTRUMENT_PRESETS && !NO_SOUND.contains(&info.kind) {
            short.push(format!(
                "{}: {n} presets, want {MIN_INSTRUMENT_PRESETS}",
                info.kind
            ));
        }
    }
    for info in studio_fx::infos() {
        let n = studio_fx::create(info.kind, SR).unwrap().presets().len();
        if n < MIN_EFFECT_PRESETS {
            short.push(format!(
                "{}: {n} presets, want {MIN_EFFECT_PRESETS}",
                info.kind
            ));
        }
    }
    assert!(short.is_empty(), "\n{}", short.join("\n"));
}
