//! Linkwitz-Riley crossovers (24 dB/oct: two cascaded Butterworth sections per side). The
//! bands are phase-aligned, so with no processing in between they sum back to an allpass:
//! flat magnitude, for multiband dynamics and band splitting.

use crate::biquad::Biquad;

const BUTTERWORTH_Q: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// Fourth-order Linkwitz-Riley low pass or high pass.
#[derive(Debug, Clone, Copy, Default)]
struct Lr4 {
    a: Biquad,
    b: Biquad,
}

impl Lr4 {
    fn set(&mut self, high: bool, freq: f32, sr: f32) {
        for s in [&mut self.a, &mut self.b] {
            if high {
                s.set_highpass(freq, BUTTERWORTH_Q, sr);
            } else {
                s.set_lowpass(freq, BUTTERWORTH_Q, sr);
            }
        }
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        self.b.process(self.a.process(x))
    }

    fn reset(&mut self) {
        self.a.reset();
        self.b.reset();
    }
}

/// Two-band split at one frequency.
#[derive(Debug, Clone, Copy, Default)]
pub struct Crossover2 {
    lp: Lr4,
    hp: Lr4,
}

impl Crossover2 {
    pub fn new(freq: f32, sample_rate: f32) -> Self {
        let mut c = Self::default();
        c.set(freq, sample_rate);
        c
    }

    pub fn set(&mut self, freq: f32, sample_rate: f32) {
        self.lp.set(false, freq, sample_rate);
        self.hp.set(true, freq, sample_rate);
    }

    /// `(low, high)`.
    #[inline]
    pub fn process(&mut self, x: f32) -> (f32, f32) {
        (self.lp.process(x), self.hp.process(x))
    }

    pub fn reset(&mut self) {
        self.lp.reset();
        self.hp.reset();
    }
}

/// Three-band split at `low` and `high` Hz. The low band also runs through the upper
/// crossover's allpass so all three stay phase-aligned.
#[derive(Debug, Clone, Copy, Default)]
pub struct Crossover3 {
    first: Crossover2,
    second: Crossover2,
    /// The upper split applied to the low band; summed, it is the matching allpass.
    align: Crossover2,
}

impl Crossover3 {
    pub fn new(low: f32, high: f32, sample_rate: f32) -> Self {
        let mut c = Self::default();
        c.set(low, high, sample_rate);
        c
    }

    /// `high` is kept above `low`.
    pub fn set(&mut self, low: f32, high: f32, sample_rate: f32) {
        let high = high.max(low * 1.01);
        self.first.set(low, sample_rate);
        self.second.set(high, sample_rate);
        self.align.set(high, sample_rate);
    }

    /// `[low, mid, high]`.
    #[inline]
    pub fn process(&mut self, x: f32) -> [f32; 3] {
        let (lo, rest) = self.first.process(x);
        let (mid, hi) = self.second.process(rest);
        let (a, b) = self.align.process(lo);
        [a + b, mid, hi]
    }

    pub fn reset(&mut self) {
        self.first.reset();
        self.second.reset();
        self.align.reset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bands_sum_flat_and_split_where_asked() {
        let sr = 48_000.0;
        for freq in [40.0, 200.0, 800.0, 2500.0, 9000.0] {
            let mut x3 = Crossover3::new(250.0, 3000.0, sr);
            let n = 24_000;
            let (mut e_in, mut e_sum) = (0.0f32, 0.0f32);
            let mut e_band = [0.0f32; 3];
            for i in 0..n {
                let x = (crate::TAU * freq * i as f32 / sr).sin();
                let b = x3.process(x);
                if i > n / 2 {
                    let s = b[0] + b[1] + b[2];
                    e_in += x * x;
                    e_sum += s * s;
                    for k in 0..3 {
                        e_band[k] += b[k] * b[k];
                    }
                }
            }
            let db = 10.0 * (e_sum / e_in).log10();
            assert!(db.abs() < 0.05, "{freq} Hz sums to {db} dB");
            let loudest = (0..3)
                .max_by(|a, b| e_band[*a].total_cmp(&e_band[*b]))
                .unwrap();
            let expect = if freq < 250.0 {
                0
            } else if freq < 3000.0 {
                1
            } else {
                2
            };
            assert_eq!(loudest, expect, "{freq} Hz");
        }
    }
}
