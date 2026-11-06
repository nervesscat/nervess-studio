//! Factory samples: a small library synthesised on first use, so the sample-based instruments
//! and their presets sound with no files on disk.
//!
//! A device's data can name one as `factory:<name>` anywhere a WAV path goes (for example the
//! sampler's `sample` or a zone's path). Each sample is made once per process and shared
//! (`Arc`), so instances and presets switching between them never copy or allocate.
//!
//! Tonal samples are rooted at C4 (MIDI 60) and loop seamlessly (every partial completes a whole
//! number of cycles over the loop); drum samples are one-shots, also rooted at C4.

use std::sync::{Arc, OnceLock};

use studio_dsp::Svf;

use crate::sampler::SampleBuf;

/// The rate every factory sample is made at.
pub const RATE: f32 = 48_000.0;

/// What a factory sample is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Pitched and (mostly) looped: for the sampler.
    Tonal,
    /// A one-shot hit: for the drum sampler's pads.
    Drum,
}

pub struct Factory {
    /// Used after `factory:` in data.
    pub name: &'static str,
    pub label: &'static str,
    pub kind: Kind,
    make: fn() -> SampleBuf,
}

/// Every factory sample. Append only: instruments' choice params index into the tonal and drum
/// lists in this order.
pub static SAMPLES: &[Factory] = &[
    f("tone", "Tone", Kind::Tonal, tone),
    f("piano", "Piano", Kind::Tonal, piano),
    f("strings", "Strings", Kind::Tonal, strings),
    f("organ", "Organ", Kind::Tonal, organ),
    f("pad", "Pad", Kind::Tonal, pad),
    f("vox", "Vox", Kind::Tonal, vox),
    f("bell", "Bell", Kind::Tonal, bell),
    f("pluck", "Pluck", Kind::Tonal, pluck),
    f("sub", "Sub", Kind::Tonal, sub),
    f("brass", "Brass", Kind::Tonal, brass),
    f("kick", "Kick", Kind::Drum, kick),
    f("snare", "Snare", Kind::Drum, snare),
    f("clap", "Clap", Kind::Drum, clap),
    f("hat_closed", "Closed Hat", Kind::Drum, hat_closed),
    f("hat_open", "Open Hat", Kind::Drum, hat_open),
    f("tom_low", "Low Tom", Kind::Drum, tom_low),
    f("tom_mid", "Mid Tom", Kind::Drum, tom_mid),
    f("tom_high", "High Tom", Kind::Drum, tom_high),
    f("rim", "Rim", Kind::Drum, rim),
    f("cowbell", "Cowbell", Kind::Drum, cowbell),
    f("crash", "Crash", Kind::Drum, crash),
    f("ride", "Ride", Kind::Drum, ride),
    f("shaker", "Shaker", Kind::Drum, shaker),
    f("conga", "Conga", Kind::Drum, conga),
    f("zap", "Zap", Kind::Drum, zap),
    f("boom", "808 Boom", Kind::Drum, boom),
];

/// Labels of the tonal samples, in [`SAMPLES`] order (for a choice param).
pub static TONAL_LABELS: &[&str] = &[
    "Tone", "Piano", "Strings", "Organ", "Pad", "Vox", "Bell", "Pluck", "Sub", "Brass",
];

/// Labels of the drum samples, in [`SAMPLES`] order (for a choice param).
pub static DRUM_LABELS: &[&str] = &[
    "Kick",
    "Snare",
    "Clap",
    "Closed Hat",
    "Open Hat",
    "Low Tom",
    "Mid Tom",
    "High Tom",
    "Rim",
    "Cowbell",
    "Crash",
    "Ride",
    "Shaker",
    "Conga",
    "Zap",
    "808 Boom",
];

const fn f(
    name: &'static str,
    label: &'static str,
    kind: Kind,
    make: fn() -> SampleBuf,
) -> Factory {
    Factory {
        name,
        label,
        kind,
        make,
    }
}

const COUNT: usize = 26;
static CACHE: [OnceLock<Arc<SampleBuf>>; COUNT] = [const { OnceLock::new() }; COUNT];

/// The sample at `index` in [`SAMPLES`], made on first use.
fn at(index: usize) -> Arc<SampleBuf> {
    CACHE[index]
        .get_or_init(|| Arc::new((SAMPLES[index].make)()))
        .clone()
}

/// A factory sample by name, made on first use.
pub fn get(name: &str) -> Option<Arc<SampleBuf>> {
    SAMPLES.iter().position(|s| s.name == name).map(at)
}

/// The `index`th sample of `kind` (clamped to the last one).
pub fn nth(kind: Kind, index: usize) -> Arc<SampleBuf> {
    let of_kind: Vec<usize> = (0..SAMPLES.len())
        .filter(|&i| SAMPLES[i].kind == kind)
        .collect();
    at(of_kind[index.min(of_kind.len() - 1)])
}

/// Every sample of `kind`, made now, in order; so later picks by index never allocate.
pub fn all(kind: Kind) -> Vec<Arc<SampleBuf>> {
    (0..SAMPLES.len())
        .filter(|&i| SAMPLES[i].kind == kind)
        .map(at)
        .collect()
}

/// `factory:<name>`'s name, if `value` names a factory sample.
pub fn parse(value: &str) -> Option<&str> {
    value.trim().strip_prefix("factory:")
}

// ---------------------------------------------------------------------------------------------
// Helpers

/// C4.
const C4: f64 = 261.625_565_300_6;

/// A deterministic white noise source.
struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as f32 / u32::MAX as f32 * 2.0 - 1.0
    }
}

fn normalise(mut x: Vec<f32>, peak: f32) -> Vec<f32> {
    let m = x.iter().fold(0f32, |m, s| m.max(s.abs()));
    if m > 0.0 {
        let g = peak / m;
        x.iter_mut().for_each(|s| *s *= g);
    }
    x
}

fn mono(left: Vec<f32>, rate: f32, file_loop: Option<(usize, usize)>) -> SampleBuf {
    SampleBuf {
        left,
        right: Vec::new(),
        rate,
        file_loop,
        file_root: Some(60),
    }
}

/// A seamless loop of `LOOP` frames: each `(cycles, amp)` partial completes exactly `cycles`
/// periods over the loop. The rate is set so that `fundamental` cycles over the loop play C4.
fn looped(fundamental: u32, partials: &[(u32, f32)]) -> SampleBuf {
    const LOOP: usize = 48_000;
    let table: Vec<f32> = (0..LOOP)
        .map(|i| (i as f64 / LOOP as f64 * std::f64::consts::TAU).sin() as f32)
        .collect();
    let mut out = vec![0f32; LOOP];
    for &(cycles, amp) in partials {
        // Partials past Nyquist (at the base rate) are dropped.
        if cycles as usize * 2 >= LOOP || amp == 0.0 {
            continue;
        }
        // A fixed phase per partial, so detuned copies don't all start in phase.
        let offset = (cycles as usize * 7919) % LOOP;
        for (i, o) in out.iter_mut().enumerate() {
            *o += amp * table[(i * cycles as usize + offset) % LOOP];
        }
    }
    let rate = (LOOP as f64 * C4 / fundamental as f64) as f32;
    mono(normalise(out, 0.7), rate, Some((0, LOOP)))
}

/// Harmonic `k` of a saw-like spectrum, rolled off by `tilt`.
fn saw(k: u32, tilt: f32) -> f32 {
    1.0 / (k as f32).powf(tilt)
}

/// `secs` of output from `f(t)`, at [`RATE`].
fn synth(secs: f32, mut f: impl FnMut(f32) -> f32) -> Vec<f32> {
    let n = (secs * RATE) as usize;
    (0..n).map(|i| f(i as f32 / RATE)).collect()
}

fn decay(t: f32, time: f32) -> f32 {
    (-t / time).exp()
}

// ---------------------------------------------------------------------------------------------
// Tonal

fn tone() -> SampleBuf {
    let p: Vec<(u32, f32)> = (1..=24).map(|k| (262 * k, saw(k, 1.4))).collect();
    looped(262, &p)
}

fn strings() -> SampleBuf {
    // Three detuned saws, an ensemble beating at about 1 Hz.
    let mut p = Vec::new();
    for (base, amp) in [(262u32, 1.0f32), (261, 0.8), (263, 0.8)] {
        for k in 1..=30 {
            p.push((base * k, amp * saw(k, 1.1) * if k > 12 { 0.5 } else { 1.0 }));
        }
    }
    looped(262, &p)
}

fn organ() -> SampleBuf {
    // Drawbars 88 8000 000-ish: 16', 5 1/3', 8', then a touch of 4' and 2 2/3'.
    let bars = [
        (1u32, 1.0f32),
        (3, 0.9),
        (2, 1.0),
        (4, 0.4),
        (6, 0.3),
        (8, 0.15),
    ];
    // At a sub-octave fundamental of 131 cycles, so the 16' bar is the root's octave down.
    let p: Vec<(u32, f32)> = bars.iter().map(|&(k, a)| (131 * k, a)).collect();
    looped(262, &p)
}

fn pad() -> SampleBuf {
    let mut p = Vec::new();
    for (base, amp) in [(262u32, 1.0f32), (261, 0.7), (263, 0.7), (524, 0.25)] {
        for k in 1..=10 {
            p.push((base * k, amp * saw(k, 2.0)));
        }
    }
    looped(262, &p)
}

fn sub() -> SampleBuf {
    looped(262, &[(262, 1.0), (524, 0.08)])
}

fn brass() -> SampleBuf {
    // A bright saw with a hump around the third to sixth harmonics.
    let p: Vec<(u32, f32)> = (1..=28)
        .map(|k| {
            let hump = 1.0 + 0.8 * (-((k as f32 - 4.5) / 2.0).powi(2)).exp();
            (262 * k, saw(k, 1.0) * hump)
        })
        .collect();
    looped(262, &p)
}

fn vox() -> SampleBuf {
    // "Aah": harmonics weighted by three formants (700, 1220, 2600 Hz).
    let formants = [
        (700f32, 1.0f32, 130f32),
        (1220.0, 0.5, 150.0),
        (2600.0, 0.25, 220.0),
    ];
    let p: Vec<(u32, f32)> = (1..=40)
        .map(|k| {
            let hz = k as f32 * C4 as f32;
            let w: f32 = formants
                .iter()
                .map(|&(fc, a, bw)| a * (-((hz - fc) / bw).powi(2)).exp())
                .sum();
            (262 * k, (w + 0.02) * saw(k, 0.5))
        })
        .collect();
    looped(262, &p)
}

fn piano() -> SampleBuf {
    // Struck string: slightly stretched partials, the higher ones decaying faster, a hammer thump.
    let mut noise = Noise(0x1234_5678);
    let partials: Vec<(f32, f32, f32)> = (1..=16)
        .map(|k| {
            let k = k as f32;
            let hz = C4 as f32 * k * (1.0 + 0.0004 * k * k).sqrt();
            (hz, 1.0 / k.powf(1.2), 2.5 / (1.0 + 0.5 * k))
        })
        .collect();
    let out = synth(3.0, |t| {
        let tone: f32 = partials
            .iter()
            .map(|&(hz, a, d)| a * decay(t, d) * (std::f32::consts::TAU * hz * t).sin())
            .sum();
        tone + noise.next() * 0.2 * decay(t, 0.004)
    });
    mono(normalise(out, 0.8), RATE, None)
}

fn bell() -> SampleBuf {
    // Two-operator FM at an inharmonic ratio.
    let hz = C4 as f32;
    let out = synth(3.0, |t| {
        let index = 4.0 * decay(t, 0.6);
        let m = (std::f32::consts::TAU * hz * 3.5 * t).sin() * index;
        decay(t, 1.2) * (std::f32::consts::TAU * hz * t + m).sin()
    });
    mono(normalise(out, 0.8), RATE, None)
}

fn pluck() -> SampleBuf {
    // Karplus-Strong at C4.
    let period = (RATE as f64 / C4).round() as usize;
    let rate = (period as f64 * C4) as f32;
    let mut noise = Noise(0x9e37_79b9);
    let mut line: Vec<f32> = (0..period).map(|_| noise.next()).collect();
    let n = (2.0 * rate) as usize;
    let mut out = Vec::with_capacity(n);
    let mut prev = 0.0;
    for i in 0..n {
        let j = i % period;
        let x = line[j];
        let y = 0.498 * (x + prev);
        prev = x;
        line[j] = y;
        out.push(x);
    }
    mono(normalise(out, 0.8), rate, None)
}

// ---------------------------------------------------------------------------------------------
// Drums

fn drum(out: Vec<f32>) -> SampleBuf {
    // A short fade so a cut-off tail doesn't click.
    let mut out = normalise(out, 0.9);
    let n = out.len();
    let fade = n.min(240);
    for i in 0..fade {
        out[n - 1 - i] *= i as f32 / fade as f32;
    }
    mono(out, RATE, None)
}

/// A sine sweeping from `from` to `to` Hz in `sweep` seconds, decaying over `time`.
fn swept(secs: f32, from: f32, to: f32, sweep: f32, time: f32) -> Vec<f32> {
    let mut ph = 0f32;
    synth(secs, |t| {
        let hz = to + (from - to) * decay(t, sweep);
        ph = (ph + hz / RATE).fract();
        (ph * std::f32::consts::TAU).sin() * decay(t, time)
    })
}

/// Six detuned squares like an analog drum machine's cymbals, high-passed.
fn metal(secs: f32, time: f32, scale: f32, seed: u32, noise_amt: f32) -> Vec<f32> {
    const FREQS: [f32; 6] = [205.3, 304.4, 369.6, 522.7, 540.0, 800.0];
    let mut ph = [0f32; 6];
    let mut hp = Svf::default();
    hp.set(7_000.0, 0.2, RATE);
    let mut noise = Noise(seed);
    synth(secs, |t| {
        let mut s = 0.0;
        for (p, f) in ph.iter_mut().zip(FREQS) {
            *p = (*p + f * scale / RATE).fract();
            s += if *p < 0.5 { 1.0 } else { -1.0 };
        }
        let x = s / 6.0 + noise.next() * noise_amt;
        hp.process(x).high * decay(t, time)
    })
}

fn kick() -> SampleBuf {
    let body = swept(0.6, 160.0, 48.0, 0.04, 0.25);
    let mut noise = Noise(7);
    let out = body
        .iter()
        .enumerate()
        .map(|(i, &b)| b + noise.next() * 0.3 * decay(i as f32 / RATE, 0.002))
        .collect();
    drum(out)
}

fn snare() -> SampleBuf {
    let mut noise = Noise(11);
    let mut bp = Svf::default();
    bp.set(4_000.0, 0.1, RATE);
    let (mut a, mut b) = (0f32, 0f32);
    drum(synth(0.4, |t| {
        a = (a + 185.0 / RATE).fract();
        b = (b + 330.0 / RATE).fract();
        let tone = ((a * std::f32::consts::TAU).sin() + 0.6 * (b * std::f32::consts::TAU).sin())
            * decay(t, 0.05);
        let n = bp.process(noise.next());
        0.6 * tone + (n.band + 0.4 * n.high) * decay(t, 0.12)
    }))
}

fn clap() -> SampleBuf {
    let mut noise = Noise(13);
    let mut bp = Svf::default();
    bp.set(1_200.0, 0.4, RATE);
    drum(synth(0.45, |t| {
        // Three quick bursts, then the room.
        let env = if t < 0.03 {
            decay(t % 0.01, 0.003)
        } else {
            decay(t - 0.03, 0.12)
        };
        bp.process(noise.next()).band * env
    }))
}

fn hat_closed() -> SampleBuf {
    drum(metal(0.15, 0.03, 1.0, 17, 0.3))
}

fn hat_open() -> SampleBuf {
    drum(metal(0.8, 0.25, 1.0, 19, 0.3))
}

fn tom_low() -> SampleBuf {
    drum(swept(0.7, 140.0, 90.0, 0.08, 0.22))
}

fn tom_mid() -> SampleBuf {
    drum(swept(0.6, 200.0, 135.0, 0.07, 0.18))
}

fn tom_high() -> SampleBuf {
    drum(swept(0.5, 280.0, 190.0, 0.06, 0.15))
}

fn rim() -> SampleBuf {
    let mut ph = 0f32;
    let mut noise = Noise(23);
    drum(synth(0.08, |t| {
        ph = (ph + 1_700.0 / RATE).fract();
        let tri = 1.0 - 4.0 * (ph - 0.5).abs();
        (tri + noise.next() * 0.3) * decay(t, 0.012)
    }))
}

fn cowbell() -> SampleBuf {
    let (mut a, mut b) = (0f32, 0f32);
    let mut bp = Svf::default();
    bp.set(2_600.0, 0.3, RATE);
    drum(synth(0.5, |t| {
        a = (a + 540.0 / RATE).fract();
        b = (b + 800.0 / RATE).fract();
        let sq = |p: f32| if p < 0.5 { 1.0 } else { -1.0 };
        let env = 0.6 * decay(t, 0.02) + 0.4 * decay(t, 0.18);
        bp.process(sq(a) + sq(b)).band * env
    }))
}

fn crash() -> SampleBuf {
    drum(metal(2.0, 0.7, 1.3, 29, 0.8))
}

fn ride() -> SampleBuf {
    let ping = swept(1.8, 3_300.0, 3_300.0, 1.0, 0.6);
    let wash = metal(1.8, 0.8, 1.8, 31, 0.2);
    drum(ping.iter().zip(&wash).map(|(p, w)| 0.3 * p + w).collect())
}

fn shaker() -> SampleBuf {
    let mut noise = Noise(37);
    let mut hp = Svf::default();
    hp.set(6_000.0, 0.1, RATE);
    drum(synth(0.2, |t| {
        let env = (t / 0.03).min(1.0) * decay(t, 0.05);
        hp.process(noise.next()).high * env
    }))
}

fn conga() -> SampleBuf {
    drum(swept(0.4, 380.0, 290.0, 0.02, 0.12))
}

fn zap() -> SampleBuf {
    drum(swept(0.25, 2_400.0, 90.0, 0.03, 0.08))
}

fn boom() -> SampleBuf {
    drum(swept(1.6, 90.0, 52.0, 0.06, 0.6))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_agree() {
        assert_eq!(SAMPLES.len(), COUNT);
        let tonal: Vec<_> = SAMPLES.iter().filter(|s| s.kind == Kind::Tonal).collect();
        let drums: Vec<_> = SAMPLES.iter().filter(|s| s.kind == Kind::Drum).collect();
        assert_eq!(
            tonal.iter().map(|s| s.label).collect::<Vec<_>>(),
            TONAL_LABELS
        );
        assert_eq!(
            drums.iter().map(|s| s.label).collect::<Vec<_>>(),
            DRUM_LABELS
        );
        let mut names: Vec<_> = SAMPLES.iter().map(|s| s.name).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), COUNT);
    }

    #[test]
    fn every_sample_is_finite_audible_and_under_full_scale() {
        for s in SAMPLES {
            let b = get(s.name).unwrap();
            assert!(b.len() > 1_000, "{}", s.name);
            assert!(b.left.iter().all(|x| x.is_finite()), "{}", s.name);
            let peak = b.left.iter().fold(0f32, |m, x| m.max(x.abs()));
            assert!(peak > 0.5 && peak <= 0.91, "{}: {peak}", s.name);
            if let Some((a, e)) = b.file_loop {
                assert!(a < e && e <= b.len(), "{}", s.name);
            }
        }
        assert!(get("nope").is_none());
        assert_eq!(parse(" factory:kick"), Some("kick"));
        assert_eq!(parse("/a/kick.wav"), None);
    }

    #[test]
    fn loops_are_seamless() {
        for s in SAMPLES.iter().filter(|s| s.kind == Kind::Tonal) {
            let b = get(s.name).unwrap();
            if let Some((a, e)) = b.file_loop {
                // The step across the loop point is no bigger than the largest step inside it.
                let jump = (b.left[e - 1] - b.left[a]).abs();
                let max_step = b.left[a..e]
                    .windows(2)
                    .fold(0f32, |m, w| m.max((w[1] - w[0]).abs()));
                assert!(jump <= max_step * 1.01, "{}: {jump} vs {max_step}", s.name);
            }
        }
    }

    #[test]
    fn shared_not_copied() {
        let a = get("kick").unwrap();
        let b = nth(Kind::Drum, 0);
        assert!(Arc::ptr_eq(&a, &b));
        assert!(Arc::ptr_eq(&nth(Kind::Drum, 999), &get("boom").unwrap()));
    }
}
