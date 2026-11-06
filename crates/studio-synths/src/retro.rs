//! Vintage sampler character for the sample-based instruments: the output is resampled with a
//! zero-order hold at the machine's rate and quantised to its bit depth, then (on the machines
//! that had one) through its output filter. With it on, the instruments also read their samples
//! without interpolation, as those machines did, so pitching a sample aliases like the originals.
//!
//! - SP-1200: 12-bit at 26.04 kHz, no reconstruction filter (the gritty, aliased one);
//! - MPC60: 12-bit at 40 kHz with companded quantisation and a gentle output low-pass;
//! - 8-bit: 8-bit at 30 kHz into a steep output low-pass, like the early 80s samplers;
//! - S950: Akai S950, 12-bit linear at 31.25 kHz with its steep switched-capacitor filter
//!   (6-pole, at 0.45x the rate) both on the way in and on the way out. The S950 offered 7.5 to
//!   48 kHz; 31.25 kHz is the working rate its owners reached for to fit longer loops in its
//!   memory, and it is where the machine sounds like itself: clean 12 bits, but a top end that
//!   stops dead at about 14 kHz (at 40 kHz the filter sits at 18 kHz and is barely heard).
//! - Mirage: Ensoniq Mirage, 8-bit linear at 29.4 kHz (its top rate was about 33 kHz, but the
//!   factory disks and most user sampling ran near 29-30 kHz), through a steep anti-alias filter
//!   on the way in and its CEM3328-style 24 dB/oct analog low-pass on the way out, fixed here at
//!   12 kHz with a little resonance: the grainy 8 bits with a soft, slightly peaky top.
//!
//! The labels are append-only: a saved project stores the index.

use studio_dsp::{Biquad, OnePole};

/// Labels for a `retro` choice param. Append new modes at the end: projects store the index.
pub static LABELS: &[&str] = &["Off", "SP-1200", "MPC60", "8-bit", "S950", "Mirage"];

/// Q of each section of a 6-pole Butterworth low-pass.
const BUTTER6_Q: [f32; 3] = [0.517_6, std::f32::consts::FRAC_1_SQRT_2, 1.931_9];
/// Q of each section of the Mirage's 4-pole output filter: Butterworth's 0.54 / 1.31 with the
/// second section pushed up for the CEM3328's gentle resonant bump near cutoff.
const MIRAGE_Q: [f32; 2] = [0.541_2, 1.8];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Off,
    Sp1200,
    Mpc60,
    EightBit,
    S950,
    Mirage,
}

impl Mode {
    pub fn from_param(value: f32) -> Self {
        match value.round() as i32 {
            1 => Mode::Sp1200,
            2 => Mode::Mpc60,
            3 => Mode::EightBit,
            4 => Mode::S950,
            5 => Mode::Mirage,
            _ => Mode::Off,
        }
    }

    /// (rate in Hz, quantisation steps per unit, one-pole output low-pass in Hz or 0 for none).
    fn spec(self) -> (f32, f32, f32) {
        match self {
            Mode::Off => (0.0, 0.0, 0.0),
            Mode::Sp1200 => (26_040.0, 2_048.0, 0.0),
            Mode::Mpc60 => (40_000.0, 2_048.0, 15_000.0),
            Mode::EightBit => (30_000.0, 128.0, 9_000.0),
            Mode::S950 => (31_250.0, 2_048.0, 0.0),
            Mode::Mirage => (29_400.0, 128.0, 0.0),
        }
    }

    /// The modes with biquad filters around the converter.
    fn steep(self) -> bool {
        matches!(self, Mode::S950 | Mode::Mirage)
    }
}

/// Stereo cascade of up to three biquad sections.
#[derive(Clone, Copy, Default)]
struct Cascade {
    stages: [[Biquad; 3]; 2],
    used: usize,
}

impl Cascade {
    fn set(&mut self, freq: f32, qs: &[f32], sr: f32) {
        self.used = qs.len().min(3);
        for ch in &mut self.stages {
            for (b, q) in ch.iter_mut().zip(qs) {
                b.set_lowpass(freq, *q, sr);
            }
        }
    }

    fn reset(&mut self) {
        for b in self.stages.iter_mut().flatten() {
            b.reset();
        }
    }

    #[inline]
    fn process(&mut self, ch: usize, mut x: f32) -> f32 {
        for b in &mut self.stages[ch][..self.used] {
            x = b.process(x);
        }
        x
    }
}

/// Stereo vintage converter, processing in place. Real-time safe.
pub struct Retro {
    mode: Mode,
    sr: f32,
    /// Phase of the machine's clock, in its samples.
    phase: f32,
    inc: f32,
    hold: [f32; 2],
    steps: f32,
    lp: [[OnePole; 2]; 2],
    cutoff: f32,
    /// Anti-alias filter before the hold (S950, Mirage).
    pre: Cascade,
    /// Output filter after the hold (S950, Mirage).
    post: Cascade,
}

impl Retro {
    pub fn new(sample_rate: f32) -> Self {
        let mut r = Self {
            mode: Mode::Off,
            sr: sample_rate,
            phase: 1.0,
            inc: 1.0,
            hold: [0.0; 2],
            steps: 0.0,
            lp: std::array::from_fn(|_| {
                std::array::from_fn(|_| OnePole::new(20_000.0, sample_rate))
            }),
            cutoff: 0.0,
            pre: Cascade::default(),
            post: Cascade::default(),
        };
        r.set_mode(Mode::Off);
        r
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn set_mode(&mut self, mode: Mode) {
        if mode == self.mode && self.steps != 0.0 {
            return;
        }
        self.mode = mode;
        let (rate, steps, cutoff) = mode.spec();
        // At or above the host rate the hold does nothing; the bits and filter still apply.
        self.inc = if rate > 0.0 {
            (rate / self.sr).min(1.0)
        } else {
            1.0
        };
        self.steps = steps;
        self.cutoff = cutoff;
        for st in &mut self.lp {
            for p in st.iter_mut() {
                p.set(cutoff.max(10.0).min(self.sr * 0.45), self.sr);
            }
        }
        match mode {
            Mode::S950 => {
                let f = rate * 0.45;
                self.pre.set(f, &BUTTER6_Q, self.sr);
                self.post.set(f, &BUTTER6_Q, self.sr);
            }
            Mode::Mirage => {
                self.pre.set(rate * 0.45, &BUTTER6_Q, self.sr);
                self.post.set(12_000.0, &MIRAGE_Q, self.sr);
            }
            _ => {
                self.pre.used = 0;
                self.post.used = 0;
            }
        }
    }

    pub fn reset(&mut self) {
        self.phase = 1.0;
        self.hold = [0.0; 2];
        for st in &mut self.lp {
            for p in st.iter_mut() {
                p.reset();
            }
        }
        self.pre.reset();
        self.post.reset();
    }

    fn quantise(&self, x: f32) -> f32 {
        let x = x.clamp(-1.0, 1.0);
        if self.mode == Mode::Mpc60 {
            // Companded: finer steps near zero, as a 16-to-12-bit compander gives.
            let c = x.signum() * x.abs().sqrt();
            let q = (c * self.steps).round() / self.steps;
            q.signum() * q * q
        } else {
            (x * self.steps).round() / self.steps
        }
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if self.mode == Mode::Off {
            return;
        }
        let steep = self.mode.steep();
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            // The input filter runs every host sample so it band-limits what the hold samples.
            let (inl, inr) = if steep {
                (self.pre.process(0, *l), self.pre.process(1, *r))
            } else {
                (*l, *r)
            };
            self.phase += self.inc;
            if self.phase >= 1.0 {
                self.phase -= 1.0;
                self.hold = [self.quantise(inl), self.quantise(inr)];
            }
            let (mut a, mut b) = (self.hold[0], self.hold[1]);
            if self.cutoff > 0.0 {
                let [first, second] = &mut self.lp;
                a = second[0].lowpass(first[0].lowpass(a));
                b = second[1].lowpass(first[1].lowpass(b));
            }
            if steep {
                a = self.post.process(0, a);
                b = self.post.process(1, b);
            }
            *l = a;
            *r = b;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(hz: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| (i as f32 / 48_000.0 * hz * std::f32::consts::TAU).sin() * 0.5)
            .collect()
    }

    #[test]
    fn off_is_transparent() {
        let mut r = Retro::new(48_000.0);
        let (mut l, mut rr) = (sine(440.0, 4_800), sine(440.0, 4_800));
        r.process(&mut l, &mut rr);
        assert_eq!(l, sine(440.0, 4_800));
    }

    #[test]
    fn sp1200_holds_and_quantises() {
        let mut r = Retro::new(48_000.0);
        r.set_mode(Mode::Sp1200);
        let (mut l, mut rr) = (sine(440.0, 4_800), sine(440.0, 4_800));
        r.process(&mut l, &mut rr);
        // Values are on the 12-bit grid.
        assert!(l
            .iter()
            .all(|x| ((x * 2048.0).round() - x * 2048.0).abs() < 1e-3));
        // About 26.04k distinct holds a second: runs of equal samples.
        let changes = l.windows(2).filter(|w| w[0] != w[1]).count();
        assert!((2_400..2_700).contains(&changes), "{changes}");
        assert!(l.iter().all(|x| x.abs() <= 0.51));
    }

    #[test]
    fn filtered_modes_stay_in_range_and_darken() {
        for mode in [Mode::Mpc60, Mode::EightBit] {
            let mut r = Retro::new(48_000.0);
            r.set_mode(mode);
            let (mut l, mut rr) = (sine(18_000.0, 4_800), sine(18_000.0, 4_800));
            r.process(&mut l, &mut rr);
            let peak = l[480..].iter().fold(0f32, |m, x| m.max(x.abs()));
            let limit = if mode == Mode::EightBit { 0.3 } else { 0.55 };
            assert!(peak < limit, "{mode:?}: {peak}");
            assert!(l.iter().all(|x| x.is_finite()));
        }
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    fn run(mode: Mode, hz: f32) -> Vec<f32> {
        let mut r = Retro::new(48_000.0);
        r.set_mode(mode);
        let (mut l, mut rr) = (sine(hz, 9_600), sine(hz, 9_600));
        r.process(&mut l, &mut rr);
        l
    }

    #[test]
    fn labels_append_the_new_modes() {
        assert_eq!(LABELS.len(), 6);
        assert_eq!(Mode::from_param(4.0), Mode::S950);
        assert_eq!(Mode::from_param(5.0), Mode::Mirage);
        assert_eq!(LABELS[4], "S950");
        assert_eq!(LABELS[5], "Mirage");
    }

    #[test]
    fn s950_and_mirage_cut_the_top_that_sp1200_keeps() {
        let input = rms(&sine(16_000.0, 9_600)[960..]);
        let sp = rms(&run(Mode::Sp1200, 16_000.0)[960..]);
        assert!(
            sp > input * 0.6,
            "SP-1200 keeps its (aliased) top: {sp} vs {input}"
        );
        for mode in [Mode::S950, Mode::Mirage] {
            let out = rms(&run(mode, 16_000.0)[960..]);
            assert!(out < input * 0.15, "{mode:?}: {out} vs {input}");
        }
        // Low notes pass both at about unity.
        for mode in [Mode::S950, Mode::Mirage] {
            let out = rms(&run(mode, 440.0)[960..]);
            assert!(
                (out / input - 1.0).abs() < 0.1,
                "{mode:?}: {out} vs {input}"
            );
        }
    }

    #[test]
    fn mirage_is_noisier_than_s950() {
        // Quantisation noise: the same mode with and without its bit depth, compared.
        let noise = |mode: Mode| {
            let a = run(mode, 220.0);
            let mut r = Retro::new(48_000.0);
            r.set_mode(mode);
            r.steps = 1_048_576.0;
            let (mut l, mut rr) = (sine(220.0, 9_600), sine(220.0, 9_600));
            r.process(&mut l, &mut rr);
            let diff: Vec<f32> = a.iter().zip(&l).map(|(x, y)| x - y).collect();
            rms(&diff[960..])
        };
        let (s950, mirage) = (noise(Mode::S950), noise(Mode::Mirage));
        assert!(
            s950 > 0.0 && mirage > s950 * 8.0,
            "S950 {s950}, Mirage {mirage}"
        );
    }

    #[test]
    fn steep_modes_stay_finite_and_in_range() {
        for mode in [Mode::S950, Mode::Mirage] {
            for hz in [60.0, 3_000.0, 12_000.0, 23_000.0] {
                let out = run(mode, hz);
                assert!(
                    out.iter().all(|x| x.is_finite() && x.abs() < 0.8),
                    "{mode:?} {hz}"
                );
            }
            // Full-scale square-ish input does not blow up either.
            let mut r = Retro::new(44_100.0);
            r.set_mode(mode);
            let mut l: Vec<f32> = (0..4_410)
                .map(|i| if i % 50 < 25 { 1.0 } else { -1.0 })
                .collect();
            let mut rr = l.clone();
            r.process(&mut l, &mut rr);
            assert!(l.iter().all(|x| x.is_finite() && x.abs() < 1.6), "{mode:?}");
        }
    }
}
