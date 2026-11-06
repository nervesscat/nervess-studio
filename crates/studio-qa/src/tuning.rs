//! Tuning and sample-rate independence of the instruments.
//!
//! A held note must sound at its equal-tempered pitch (A4 = 440 Hz) across the keyboard, and an
//! instrument must sound the same at 44.1, 48 and 96 kHz: same level, same brightness (a filter
//! or envelope coefficient computed for 48 kHz alone would move both).

use crate::measure::*;
use crate::render::*;
use crate::spectrum::*;

/// Parameters zeroed for the pitch measurement: drift, slop and chorus/vibrato depths that
/// move pitch on purpose.
const NEUTRAL: &[&str] = &[
    "slop",
    "drift",
    "vintage",
    "ens_depth",
    "unison_detune",
    "vib_on",
    "vibrato",
    "lfo_pitch",
    "pitch_lfo",
    // synth.taurus: the second VCO's beat against the first.
    "beat",
];

/// Per-instrument settings so a held note keeps sounding for the measurement.
const PITCH_SETUP: &[(&str, &[(&str, f32)])] = &[
    // The built-in samples are one second long; play their seamless loop ("From file").
    ("synth.sampler", &[("loop_mode", 3.0)]),
];

/// Keys measured: C2, A4 and C6.
pub const KEYS: &[u8] = &[36, 69, 84];

/// Pitch of a held key, in cents off equal temperament (A4 = 440 Hz): the peak within ±60
/// cents of the strongest of its first six harmonics, divided by its number (so a weak or
/// filtered fundamental still reads). `None` when silent there.
pub fn pitch_cents(kind: &str, key: u8, sr: f32) -> Option<f32> {
    let info = studio_synths::infos().find(|i| i.kind == kind).unwrap();
    let mut d = instrument(kind, sr);
    // The core tuning: detune knobs (anything in cents), analog drift and chorus pitch
    // modulation at zero.
    for p in info.params {
        if p.unit == studio_device::Unit::Cents || NEUTRAL.contains(&p.id) {
            d.set_param(p.id, 0f32.clamp(p.min, p.max));
        }
    }
    for (k, set) in PITCH_SETUP {
        if *k == kind {
            for (id, v) in *set {
                d.set_param(id, *v);
            }
        }
    }
    let n = 65_536usize;
    let start = 0.25;
    let out = render_note(d.as_mut(), sr, key, 0.8, start + n as f32 / sr, 0.0);
    let a = (start * sr) as usize;
    let x = &out.mono()[a..a + n];
    if rms(x) < 1e-5 {
        return None;
    }
    let f0 = studio_device::midi_to_hz(key as f32);
    let spec = power_spectrum(x);
    let c = 2f32.powf(60.0 / 1200.0);
    // The strongest of the first six harmonics (above 50 Hz, below 12 kHz) is measured.
    let (mut best, mut best_p) = (0.0f32, 0.0f64);
    for k in 1..=6 {
        let t = k as f32 * f0;
        if !(50.0..=12_000.0).contains(&t) {
            continue;
        }
        let p = band_power(&spec, n, sr, t / c, t * c);
        if p > best_p {
            best = t;
            best_p = p;
        }
    }
    if best_p < 1e-12 {
        return None;
    }
    let target = best;
    let f = peak_hz(&spec, n, sr, target / c, target * c);
    Some(1200.0 * (f / target).log2())
}

/// Level (RMS dBFS) and spectral centroid (Hz, up to 16 kHz) of a held C major chord.
pub fn level_and_centroid(kind: &str, sr: f32) -> (f32, f32) {
    let mut d = instrument(kind, sr);
    let ev = [
        (0, Event::On(60, 0.8)),
        (0, Event::On(64, 0.8)),
        (0, Event::On(67, 0.8)),
    ];
    let n = (32_768.0 * sr / 48_000.0) as usize;
    let n = n.next_power_of_two();
    let a = (0.2 * sr) as usize;
    let out = render_instrument(d.as_mut(), a + n, &ev);
    let x = &out.mono()[a..a + n];
    let spec = power_spectrum(x);
    let (mut num, mut den) = (0.0f64, 0.0f64);
    for (k, p) in spec.iter().enumerate() {
        let f = bin_hz(k, n, sr);
        if (20.0..=16_000.0).contains(&f) {
            num += f as f64 * p;
            den += p;
        }
    }
    (
        to_db(rms(x)),
        if den > 0.0 { (num / den) as f32 } else { 0.0 },
    )
}

/// One instrument's tuning and sample-rate figures.
#[derive(Clone, Debug)]
pub struct TuningBench {
    pub kind: &'static str,
    pub category: &'static str,
    /// Cents off at each of [`KEYS`] at 48 kHz.
    pub cents: Vec<Option<f32>>,
    /// Level at 44.1 and 96 kHz re 48 kHz, dB.
    pub level_db: (f32, f32),
    /// Centroid at 44.1 and 96 kHz re 48 kHz, as a ratio.
    pub centroid: (f32, f32),
    /// Whether the chord made sound at all (an instrument that only sends MIDI out, or one
    /// that needs data, is silent on the bench and not measured for sample rate).
    pub sounds: bool,
}

pub fn bench_tuning(kind: &'static str) -> TuningBench {
    let info = studio_synths::infos().find(|i| i.kind == kind).unwrap();
    let cents = KEYS
        .iter()
        .map(|k| pitch_cents(kind, *k, crate::SR))
        .collect();
    let (l48, c48) = level_and_centroid(kind, 48_000.0);
    let (l44, c44) = level_and_centroid(kind, 44_100.0);
    let (l96, c96) = level_and_centroid(kind, 96_000.0);
    TuningBench {
        kind,
        category: info.category,
        cents,
        level_db: (l44 - l48, l96 - l48),
        centroid: (c44 / c48.max(1e-3), c96 / c48.max(1e-3)),
        sounds: l48 > -100.0 && c48 > 0.0,
    }
}

pub fn bench_tunings() -> Vec<TuningBench> {
    let kinds = instrument_kinds();
    let threads = std::thread::available_parallelism()
        .map_or(2, |n| n.get())
        .min(8);
    let chunk = kinds.len().div_ceil(threads).max(1);
    std::thread::scope(|s| {
        let hs: Vec<_> = kinds
            .chunks(chunk)
            .map(|c| s.spawn(move || c.iter().map(|k| bench_tuning(k)).collect::<Vec<_>>()))
            .collect();
        hs.into_iter().flat_map(|h| h.join().unwrap()).collect()
    })
}

/// Largest tuning error allowed, cents.
pub const MAX_CENTS: f32 = 5.0;
/// Level change allowed between sample rates, dB.
pub const MAX_RATE_LEVEL_DB: f32 = 1.5;
/// Brightness (centroid) change allowed between sample rates, as a ratio.
pub const MAX_RATE_CENTROID: f32 = 1.12;

/// Instruments excused from the tuning limit, with why.
pub const TUNING_EXEMPT: &[(&str, &str)] = &[];
/// Instruments excused from the sample-rate limits, with why.
pub const RATE_EXEMPT: &[(&str, &str)] = &[(
    "synth.external",
    "makes no sound itself: it sends MIDI to a hardware synth, and its audio comes back through an input",
)];

/// What an instrument misses: (check, detail).
pub fn tuning_failures(b: &TuningBench) -> Vec<(&'static str, String)> {
    let mut f = Vec::new();
    if b.category != "Drums" && !TUNING_EXEMPT.iter().any(|(k, _)| *k == b.kind) {
        for (key, c) in KEYS.iter().zip(&b.cents) {
            if let Some(c) = c {
                if c.abs() > MAX_CENTS {
                    f.push(("tuning", format!("MIDI {key} is {c:+.1} cents off")));
                }
            }
        }
    }
    if b.sounds && b.category != "Drums" && !RATE_EXEMPT.iter().any(|(k, _)| *k == b.kind) {
        let (a, c) = b.level_db;
        if a.abs() > MAX_RATE_LEVEL_DB || c.abs() > MAX_RATE_LEVEL_DB {
            f.push((
                "sample-rate level",
                format!("{a:+.1} dB at 44.1 kHz, {c:+.1} dB at 96 kHz re 48 kHz"),
            ));
        }
        let (a, c) = b.centroid;
        let bad = |r: f32| r > MAX_RATE_CENTROID || r < 1.0 / MAX_RATE_CENTROID;
        if bad(a) || bad(c) {
            f.push((
                "sample-rate brightness",
                format!("centroid {a:.2}x at 44.1 kHz, {c:.2}x at 96 kHz re 48 kHz"),
            ));
        }
    }
    f
}
