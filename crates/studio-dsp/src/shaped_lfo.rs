//! A multi-shape LFO for tremolo, autopan and other amplitude modulation: sine, triangle,
//! square, rising and falling saw, and sample-and-hold random. Reads at a phase offset (for
//! stereo) stay consistent with the main phase, including the random steps.

use crate::TAU;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LfoWave {
    Sine,
    Triangle,
    Square,
    SawUp,
    SawDown,
    /// A new random level every cycle.
    SampleHold,
}

impl LfoWave {
    /// Whether the wave jumps (square, saws, sample-and-hold): worth smoothing before it
    /// modulates a level, or it clicks.
    pub fn has_edges(self) -> bool {
        !matches!(self, LfoWave::Sine | LfoWave::Triangle)
    }
}

/// Bipolar (-1..1) LFO with a choice of waves. Phase is 0..1, kept in `f64` so a tempo-synced
/// LFO stays on the beat over a whole song.
#[derive(Debug, Clone)]
pub struct ShapedLfo {
    phase: f64,
    inc: f64,
    /// Completed cycles, for the sample-and-hold steps.
    cycle: u32,
    seed: u32,
    pub wave: LfoWave,
}

impl ShapedLfo {
    pub fn new(wave: LfoWave, seed: u32) -> Self {
        Self {
            phase: 0.0,
            inc: 0.0,
            cycle: 0,
            seed,
            wave,
        }
    }

    pub fn set_rate(&mut self, hz: f32, sample_rate: f32) {
        self.inc = (hz as f64 / sample_rate as f64).clamp(0.0, 0.5);
    }

    /// Back to phase `phase` at the first cycle (the same random steps again).
    pub fn reset(&mut self, phase: f32) {
        self.phase = (phase as f64).rem_euclid(1.0);
        self.cycle = 0;
    }

    /// Jumps to `cycles` whole and fractional cycles from the start: the phase, and the random
    /// steps of that cycle, are those an LFO started at 0 would have reached there.
    pub fn set_position(&mut self, cycles: f64) {
        self.phase = cycles.rem_euclid(1.0);
        self.cycle = cycles.floor() as i64 as u32;
    }

    pub fn phase(&self) -> f32 {
        self.phase as f32
    }

    /// Advances one sample.
    #[inline]
    pub fn advance(&mut self) {
        self.phase += self.inc;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
            self.cycle = self.cycle.wrapping_add(1);
        }
    }

    /// The value at the current phase plus `offset` (0..1), without advancing.
    #[inline]
    pub fn value_at(&self, offset: f32) -> f32 {
        let p = self.phase as f32 + offset.clamp(0.0, 1.0);
        let (p, cycle) = if p >= 1.0 {
            (p - 1.0, self.cycle.wrapping_add(1))
        } else {
            (p, self.cycle)
        };
        match self.wave {
            LfoWave::Sine => (p * TAU).sin(),
            LfoWave::Triangle => 1.0 - 4.0 * (p - 0.5).abs(),
            LfoWave::Square => {
                if p < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
            LfoWave::SawUp => 2.0 * p - 1.0,
            LfoWave::SawDown => 1.0 - 2.0 * p,
            LfoWave::SampleHold => random(self.seed, cycle),
        }
    }
}

/// A hashed random level in -1..1 for a cycle (so any phase offset finds the same steps).
#[inline]
fn random(seed: u32, cycle: u32) -> f32 {
    let mut x = seed ^ cycle.wrapping_mul(0x9e37_79b9);
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    (x >> 8) as f32 * (2.0 / 16_777_216.0) - 1.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waves_stay_in_range_and_offsets_agree() {
        for wave in [
            LfoWave::Sine,
            LfoWave::Triangle,
            LfoWave::Square,
            LfoWave::SawUp,
            LfoWave::SawDown,
            LfoWave::SampleHold,
        ] {
            let mut a = ShapedLfo::new(wave, 7);
            let mut b = ShapedLfo::new(wave, 7);
            a.set_rate(10.0, 48_000.0);
            b.set_rate(10.0, 48_000.0);
            b.reset(0.25);
            // `a` read a quarter cycle ahead matches `b` (bar rounding right at an edge).
            let mut mismatches = 0;
            for _ in 0..48_000 {
                a.advance();
                b.advance();
                let (x, y) = (a.value_at(0.25), b.value_at(0.0));
                assert!(x.abs() <= 1.0);
                if (x - y).abs() > 1e-3 {
                    mismatches += 1;
                }
            }
            assert!(mismatches <= 20, "{wave:?} {mismatches}");
        }
        let mut sh = ShapedLfo::new(LfoWave::SampleHold, 3);
        sh.set_rate(100.0, 48_000.0);
        let mut levels = Vec::new();
        for _ in 0..48_000 {
            sh.advance();
            levels.push(sh.value_at(0.0));
        }
        let mean = levels.iter().sum::<f32>() / levels.len() as f32;
        let max = levels.iter().fold(0f32, |m, x| m.max(x.abs()));
        assert!(mean.abs() < 0.15 && max > 0.8, "{mean} {max}");
    }
}
