//! Vintage sampler character for the sample-based instruments: the output is resampled with a
//! zero-order hold at the machine's rate and quantised to its bit depth, then (on the machines
//! that had one) through its output filter. With it on, the instruments also read their samples
//! without interpolation, as those machines did, so pitching a sample aliases like the originals.
//!
//! - SP-1200: 12-bit at 26.04 kHz, no reconstruction filter (the gritty, aliased one);
//! - MPC60: 12-bit at 40 kHz with companded quantisation and a gentle output low-pass;
//! - 8-bit: 8-bit at 30 kHz into a steep output low-pass, like the early 80s samplers.

use studio_dsp::OnePole;

/// Labels for a `retro` choice param.
pub static LABELS: &[&str] = &["Off", "SP-1200", "MPC60", "8-bit"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Off,
    Sp1200,
    Mpc60,
    EightBit,
}

impl Mode {
    pub fn from_param(value: f32) -> Self {
        match value.round() as i32 {
            1 => Mode::Sp1200,
            2 => Mode::Mpc60,
            3 => Mode::EightBit,
            _ => Mode::Off,
        }
    }

    /// (rate in Hz, quantisation steps per unit, output low-pass in Hz or 0 for none).
    fn spec(self) -> (f32, f32, f32) {
        match self {
            Mode::Off => (0.0, 0.0, 0.0),
            Mode::Sp1200 => (26_040.0, 2_048.0, 0.0),
            Mode::Mpc60 => (40_000.0, 2_048.0, 15_000.0),
            Mode::EightBit => (30_000.0, 128.0, 9_000.0),
        }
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
    }

    pub fn reset(&mut self) {
        self.phase = 1.0;
        self.hold = [0.0; 2];
        for st in &mut self.lp {
            for p in st.iter_mut() {
                p.reset();
            }
        }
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
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            self.phase += self.inc;
            if self.phase >= 1.0 {
                self.phase -= 1.0;
                self.hold = [self.quantise(*l), self.quantise(*r)];
            }
            let (mut a, mut b) = (self.hold[0], self.hold[1]);
            if self.cutoff > 0.0 {
                let [first, second] = &mut self.lp;
                a = second[0].lowpass(first[0].lowpass(a));
                b = second[1].lowpass(first[1].lowpass(b));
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
}
