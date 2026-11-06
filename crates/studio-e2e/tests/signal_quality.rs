//! Signal-quality detectors over every instrument and effect with its defaults and every preset,
//! at 44.1, 48 and 96 kHz and buffer sizes from 16 to 2048 frames:
//!
//! - **non-finite**: a NaN or infinity anywhere;
//! - **denormal**: a subnormal sample in the output (devices run under `FlushDenormals`, as in
//!   the renderer);
//! - **DC**: the output's mean, over a stretch with sound, is more than [`DC_LIMIT`] of full
//!   scale and more than [`DC_RATIO`] of its RMS (a real DC offset, not a lopsided waveform);
//! - **clipping**: more than [`CLIP_FRACTION`] of samples at or past full scale (the device
//!   itself would clip the converter at unity gain);
//! - **click**: a note cut off mid-waveform (sound, then hard digital silence the next sample),
//!   or a step between two samples far larger than the signal moved just before it.
//!
//! Each device renders for under a second per setting. Every problem is collected, and the test
//! fails once at the end listing them all.

use std::sync::Mutex;
use studio_device::{DeviceInfo, Effect, Instrument, Preset};

const SAMPLE_RATES: [f32; 3] = [44_100.0, 48_000.0, 96_000.0];
const BUFFERS: [usize; 8] = [16, 32, 64, 128, 256, 512, 1024, 2048];
/// Rendered per setting, in seconds.
const SECONDS: f32 = 0.75;

const DC_LIMIT: f32 = 0.05;
const DC_RATIO: f32 = 0.5;
const CLIP_FRACTION: f32 = 0.01;
/// A step this large (of full scale) between two samples ...
const CLICK_STEP: f32 = 0.25;
/// ... that is this many times the mean step over the preceding [`CLICK_WINDOW`] samples.
const CLICK_RATIO: f32 = 12.0;
const CLICK_WINDOW: usize = 256;
/// A sample this loud followed by exact silence for [`CUT_SILENCE`] samples is a cut-off note.
const CUT_LEVEL: f32 = 0.02;
const CUT_SILENCE: usize = 64;

/// Effects that make steps by design, so are not checked for steps or cut-offs: sample-rate
/// and bit reduction (which also rounds a quiet signal to silence), and a ring modulator whose
/// square carrier flips the signal's polarity.
const STEPPED: &[&str] = &["fx.bitcrush", "fx.lofi", "fx.ringmod"];

/// Devices whose findings are known and not yet fixed, with why. Still printed; not failed.
const KNOWN_ISSUES: &[(&str, &str)] = &[];

#[derive(Default)]
struct Findings(Mutex<Vec<String>>);

impl Findings {
    fn add(&self, s: String) {
        self.0.lock().unwrap().push(s);
    }
}

/// Everything wrong with `x` (one channel), as messages.
/// What to look for, beyond non-finite, denormal, DC and clipping.
#[derive(Clone, Copy)]
struct Look {
    /// Steps (effects fed a smooth signal; instruments' raw waveforms step by design).
    steps: bool,
    /// Sound cut off to hard silence.
    cuts: bool,
    /// Steps and cut-offs within this many samples after an onset are allowed.
    grace: usize,
}

const ALL: Look = Look {
    steps: true,
    cuts: true,
    grace: 64,
};

fn inspect(x: &[f32], sr: f32, onsets: &[usize], look: Look) -> Vec<String> {
    let mut out = Vec::new();
    let at = |i: usize| format!("{:.3} s", i as f32 / sr);
    if let Some(i) = x.iter().position(|v| !v.is_finite()) {
        out.push(format!("non-finite {} at {}", x[i], at(i)));
        return out;
    }
    if let Some(i) = x
        .iter()
        .position(|v| *v != 0.0 && v.abs() < f32::MIN_POSITIVE)
    {
        out.push(format!("denormal {:e} at {}", x[i], at(i)));
    }
    let n = x.len().max(1) as f32;
    let mean = x.iter().sum::<f32>() / n;
    let rms = (x.iter().map(|v| v * v).sum::<f32>() / n).sqrt();
    if mean.abs() > DC_LIMIT && mean.abs() > DC_RATIO * rms {
        out.push(format!("DC offset {mean:+.3} (RMS {rms:.3})"));
    }
    let clipped = x.iter().filter(|v| v.abs() >= 1.0).count() as f32 / n;
    if clipped > CLIP_FRACTION {
        out.push(format!(
            "clips: {:.1}% of samples at full scale",
            clipped * 100.0
        ));
    }
    // Clicks. A note may start with a step (an organ's key click, a drum's attack), so steps
    // right at a note-on are allowed.
    let near_onset = |i: usize| onsets.iter().any(|&o| i >= o && i < o + look.grace);
    let mut sum = 0f32;
    for i in 1..if look.steps { x.len() } else { 0 } {
        let step = (x[i] - x[i - 1]).abs();
        if i > CLICK_WINDOW {
            sum -= (x[i - CLICK_WINDOW] - x[i - CLICK_WINDOW - 1]).abs();
            let mean_step = sum / CLICK_WINDOW as f32;
            if step > CLICK_STEP && step > CLICK_RATIO * mean_step && !near_onset(i) {
                out.push(format!(
                    "click: step {step:.2} at {} (steps before averaged {mean_step:.3})",
                    at(i)
                ));
                break;
            }
        }
        sum += step;
    }
    for i in 1..if look.cuts {
        x.len().saturating_sub(CUT_SILENCE)
    } else {
        0
    } {
        if x[i - 1].abs() > CUT_LEVEL
            && x[i..i + CUT_SILENCE].iter().all(|v| *v == 0.0)
            && !near_onset(i)
        {
            out.push(format!(
                "click: cut off from {:.3} to silence at {}",
                x[i - 1],
                at(i)
            ));
            break;
        }
    }
    out
}

/// The settings to render: defaults and each preset.
fn setups(presets: &'static [Preset]) -> Vec<(String, &'static [(&'static str, f32)])> {
    let mut s: Vec<(String, &'static [(&'static str, f32)])> = vec![("defaults".into(), &[])];
    s.extend(
        presets
            .iter()
            .map(|p| (format!("preset {:?}", p.name), p.params)),
    );
    s
}

/// (time in s, pitch, velocity; 0 = note-off): a chord, a bass note, a drum map's hits, the
/// same pitch retriggered while it sounds, everything released, then a last short note.
const SCRIPT: &[(f32, u8, f32)] = &[
    (0.0, 48, 0.8),
    (0.0, 60, 0.7),
    (0.0, 64, 0.6),
    (0.0, 67, 0.9),
    (0.05, 36, 0.9),
    (0.1, 38, 0.7),
    (0.15, 42, 0.8),
    (0.2, 60, 1.0), // retrigger
    (0.3, 48, 0.0),
    (0.3, 64, 0.0),
    (0.35, 60, 0.0),
    (0.35, 67, 0.0),
    (0.35, 36, 0.0),
    (0.35, 38, 0.0),
    (0.35, 42, 0.0),
    (0.5, 72, 0.6),
    (0.55, 72, 0.0),
];

fn render_instrument(
    inst: &mut dyn Instrument,
    sr: f32,
    buffer: usize,
) -> (Vec<f32>, Vec<f32>, Vec<usize>) {
    let frames = (SECONDS * sr) as usize;
    let (mut l, mut r) = (vec![0f32; frames], vec![0f32; frames]);
    let events: Vec<(usize, u8, f32)> = SCRIPT
        .iter()
        .map(|&(t, p, v)| ((t * sr) as usize, p, v))
        .collect();
    let onsets: Vec<usize> = events.iter().filter(|e| e.2 > 0.0).map(|e| e.0).collect();
    let mut ev = events.iter().peekable();
    let mut pos = 0;
    while pos < frames {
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
        let next = ev.peek().map_or(frames, |e| e.0);
        let n = buffer.min(frames - pos).min(next - pos).max(1);
        inst.render(&mut l[pos..pos + n], &mut r[pos..pos + n]);
        pos += n;
    }
    (l, r, onsets)
}

/// A few detuned sines for 0.3 s, a noise burst, then silence (the tail). Smooth on purpose:
/// any step in an effect's output is the effect's.
fn test_signal(sr: f32) -> (Vec<f32>, Vec<f32>) {
    let frames = (SECONDS * sr) as usize;
    let mut seed = 0x1234_5678u32;
    let (mut l, mut r) = (vec![0f32; frames], vec![0f32; frames]);
    for i in 0..frames {
        let t = i as f32 / sr;
        let env = (t / 0.005).min(1.0) * ((0.3 - t) / 0.005).clamp(0.0, 1.0);
        let tone = |f: f32| {
            let w = std::f32::consts::TAU * f * t;
            0.5 * w.sin() + 0.25 * (2.0 * w).sin() + 0.12 * (3.0 * w).sin()
        };
        let (mut a, mut b) = (0.5 * env * tone(110.0), 0.5 * env * tone(110.7));
        if (0.3..0.4).contains(&t) {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let n = seed as f32 / u32::MAX as f32 * 2.0 - 1.0;
            let e = ((t - 0.3) / 0.005).min(1.0) * ((0.4 - t) / 0.005).clamp(0.0, 1.0);
            // Noise, smoothed a little, so it has no big steps of its own either.
            a += 0.1 * e * n;
            b -= 0.1 * e * n;
        }
        l[i] = a;
        r[i] = b;
    }
    (l, r)
}

fn render_effect(fx: &mut dyn Effect, sr: f32, buffer: usize) -> (Vec<f32>, Vec<f32>) {
    let (mut l, mut r) = test_signal(sr);
    let key = test_signal(sr).0;
    let side = fx.accepts_sidechain();
    let mut pos = 0;
    let beats_per_frame = 2.0 / sr as f64;
    while pos < l.len() {
        let n = buffer.min(l.len() - pos);
        fx.set_position(pos as f64 * beats_per_frame);
        let (bl, br) = (&mut l[pos..pos + n], &mut r[pos..pos + n]);
        if side {
            fx.process_sidechain(bl, br, &key[pos..pos + n], &key[pos..pos + n]);
        } else {
            fx.process(bl, br);
        }
        pos += n;
    }
    (l, r)
}

#[allow(clippy::too_many_arguments)]
fn report(
    findings: &Findings,
    kind: &str,
    label: &str,
    sr: f32,
    buffer: usize,
    l: &[f32],
    r: &[f32],
    onsets: &[usize],
) {
    let fx = kind.starts_with("fx.");
    let stepped = STEPPED.contains(&kind);
    // Effects get a window's grace after each onset: the noise burst is far busier than the
    // tone before it.
    let look = Look {
        steps: fx && !stepped,
        cuts: !stepped,
        grace: if fx { CLICK_WINDOW + 64 } else { 64 },
    };
    for (ch, x) in [("L", l), ("R", r)] {
        for p in inspect(x, sr, onsets, look) {
            findings.add(format!("{kind} [{label}] {sr} Hz/{buffer} {ch}: {p}"));
        }
    }
}

fn instruments(findings: &Findings, infos: &[&'static DeviceInfo], salt: usize) {
    let _ftz = studio_dsp::FlushDenormals::new();
    for (i, info) in infos.iter().enumerate() {
        let presets = studio_synths::create(info.kind, 48_000.0)
            .unwrap()
            .presets();
        for (j, (label, params)) in setups(presets).into_iter().enumerate() {
            for (k, &sr) in SAMPLE_RATES.iter().enumerate() {
                let buffer = BUFFERS[(salt + i + j * 3 + k * 5) % BUFFERS.len()];
                let mut inst = studio_synths::create(info.kind, sr).unwrap();
                inst.set_tempo(120.0);
                for (id, v) in params {
                    inst.set_param(id, *v);
                }
                let (l, r, onsets) = render_instrument(inst.as_mut(), sr, buffer);
                report(findings, info.kind, &label, sr, buffer, &l, &r, &onsets);
            }
        }
    }
}

fn effects(findings: &Findings, infos: &[&'static DeviceInfo], salt: usize) {
    let _ftz = studio_dsp::FlushDenormals::new();
    for (i, info) in infos.iter().enumerate() {
        let presets = studio_fx::create(info.kind, 48_000.0).unwrap().presets();
        for (j, (label, params)) in setups(presets).into_iter().enumerate() {
            for (k, &sr) in SAMPLE_RATES.iter().enumerate() {
                let buffer = BUFFERS[(salt + i + j * 3 + k * 5) % BUFFERS.len()];
                let mut fx = studio_fx::create(info.kind, sr).unwrap();
                fx.set_tempo(120.0);
                for (id, v) in params {
                    fx.set_param(id, *v);
                }
                let (l, r) = render_effect(fx.as_mut(), sr, buffer);
                let onsets = [0, (0.3 * sr) as usize];
                report(findings, info.kind, &label, sr, buffer, &l, &r, &onsets);
            }
        }
    }
}

/// Runs `each` over `infos` on a few threads.
fn spread(
    infos: Vec<&'static DeviceInfo>,
    each: fn(&Findings, &[&'static DeviceInfo], usize),
) -> Vec<String> {
    let findings = Findings::default();
    let threads = std::thread::available_parallelism()
        .map_or(2, |n| n.get())
        .min(8);
    let chunk = infos.len().div_ceil(threads).max(1);
    std::thread::scope(|s| {
        for (c, part) in infos.chunks(chunk).enumerate() {
            let f = &findings;
            s.spawn(move || each(f, part, c * chunk));
        }
    });
    let mut all = findings.0.into_inner().unwrap();
    all.sort();
    all
}

fn conclude(all: Vec<String>) {
    let (known, failing): (Vec<_>, Vec<_>) = all.into_iter().partition(|f| {
        KNOWN_ISSUES
            .iter()
            .any(|(k, _)| f.starts_with(&format!("{k} ")))
    });
    for k in &known {
        eprintln!("known: {k}");
    }
    assert!(
        failing.is_empty(),
        "{} problem(s):\n{}",
        failing.len(),
        failing.join("\n")
    );
}

#[test]
fn every_instrument_and_preset_renders_cleanly_at_every_rate_and_buffer() {
    conclude(spread(studio_synths::infos().collect(), instruments));
}

#[test]
fn every_effect_and_preset_renders_cleanly_at_every_rate_and_buffer() {
    conclude(spread(studio_fx::infos().collect(), effects));
}

#[test]
fn the_detectors_detect() {
    let sr = 48_000.0;
    let sine: Vec<f32> = (0..4800).map(|i| 0.5 * (i as f32 * 0.05).sin()).collect();
    assert!(
        inspect(&sine, sr, &[], ALL).is_empty(),
        "{:?}",
        inspect(&sine, sr, &[], ALL)
    );
    let mut cut = sine.clone();
    cut[2000..].fill(0.0);
    cut[1999] = 0.4;
    assert!(inspect(&cut, sr, &[], ALL)
        .iter()
        .any(|p| p.contains("cut off")));
    let mut step = sine.clone();
    step[3000] += 0.6;
    assert!(inspect(&step, sr, &[], ALL)
        .iter()
        .any(|p| p.contains("click")));
    let dc: Vec<f32> = sine.iter().map(|x| 0.05 * x + 0.2).collect();
    assert!(inspect(&dc, sr, &[], ALL).iter().any(|p| p.contains("DC")));
    let hot: Vec<f32> = sine.iter().map(|x| (x * 4.0).clamp(-1.0, 1.0)).collect();
    assert!(inspect(&hot, sr, &[], ALL)
        .iter()
        .any(|p| p.contains("clips")));
    let mut nan = sine.clone();
    nan[10] = f32::NAN;
    assert!(inspect(&nan, sr, &[], ALL)
        .iter()
        .any(|p| p.contains("non-finite")));
    let mut den = sine;
    den[10] = 1e-40;
    assert!(inspect(&den, sr, &[], ALL)
        .iter()
        .any(|p| p.contains("denormal")));
}
