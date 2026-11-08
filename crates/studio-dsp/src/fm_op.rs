//! FM (phase-modulation) operator, the building block of Yamaha-style FM synths: a sine
//! oscillator whose phase is offset by a modulation input, with optional self-feedback taken
//! from the average of its last two outputs (as the DX7 and OPN chips do, which keeps high
//! feedback from oscillating at Nyquist).

const INV_TAU: f32 = 1.0 / crate::TAU;

/// Peak modulation index (radians) of a modulator at full output level, roughly the DX7's.
pub const MAX_INDEX: f32 = 4.0 * std::f32::consts::PI;

/// `sin(2π·phase)` for any phase in cycles. Odd polynomial after folding to a quarter wave;
/// error below 4e-6, much cheaper than `f32::sin`.
#[inline]
pub fn sin_cycles(phase: f32) -> f32 {
    let mut x = phase - crate::math::round(phase); // -0.5..0.5
    if x > 0.25 {
        x = 0.5 - x;
    } else if x < -0.25 {
        x = -0.5 - x;
    }
    let t = x * crate::TAU; // -π/2..π/2
    let t2 = t * t;
    t * (1.0
        + t2 * (-1.0 / 6.0 + t2 * (1.0 / 120.0 + t2 * (-1.0 / 5_040.0 + t2 * (1.0 / 362_880.0)))))
}

/// A DX-style output level (0..99, about 0.75 dB per step, 99 = full) as linear gain.
/// 0 is silent.
pub fn level_to_gain(level_0_99: f32) -> f32 {
    if level_0_99 <= 0.0 {
        0.0
    } else {
        10f32.powf((level_0_99.min(99.0) - 99.0) * 0.75 / 20.0)
    }
}

/// One operator. Frequency is set per block (`set_freq`, or `set_ratio` from a note's
/// frequency); `next` runs per sample.
#[derive(Debug, Clone, Default)]
pub struct FmOp {
    phase: f32,
    inc: f32,
    fb: [f32; 2],
    /// Self-feedback depth in radians of phase per unit of output (0 = none; ~π is noisy).
    pub feedback: f32,
}

impl FmOp {
    pub fn set_freq(&mut self, hz: f32, sample_rate: f32) {
        self.inc = (hz / sample_rate).clamp(0.0, 0.5);
    }

    /// Frequency as `ratio` times `base_hz`, detuned by `cents`.
    pub fn set_ratio(&mut self, base_hz: f32, ratio: f32, cents: f32, sample_rate: f32) {
        self.set_freq(base_hz * ratio * (cents / 1200.0).exp2(), sample_rate);
    }

    /// Restart the phase (key sync) and clear the feedback memory.
    pub fn reset(&mut self) {
        self.phase = 0.0;
        self.fb = [0.0; 2];
    }

    /// One sample: `pm` is the phase modulation in radians, `gain` the output level (envelope
    /// times level). Returns `sin(phase + pm + feedback) * gain`.
    #[inline]
    pub fn next(&mut self, pm: f32, gain: f32) -> f32 {
        let fb = self.feedback * 0.5 * (self.fb[0] + self.fb[1]);
        let out = sin_cycles(self.phase + (pm + fb) * INV_TAU) * gain;
        self.fb[1] = self.fb[0];
        self.fb[0] = out;
        self.phase += self.inc;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sine_is_accurate_and_modulation_adds_harmonics() {
        for i in 0..1000 {
            let p = i as f32 / 250.0 - 2.0;
            assert!((sin_cycles(p) - (p * crate::TAU).sin()).abs() < 1e-5, "{p}");
        }
        assert!((level_to_gain(99.0) - 1.0).abs() < 1e-6 && level_to_gain(0.0) == 0.0);

        // A 1:1 modulated carrier stays bounded and differs from a pure sine.
        let (mut m, mut c) = (FmOp::default(), FmOp::default());
        m.set_freq(220.0, 48_000.0);
        c.set_freq(220.0, 48_000.0);
        m.feedback = 1.0;
        let mut pure = FmOp::default();
        pure.set_freq(220.0, 48_000.0);
        let mut diff = 0f32;
        for _ in 0..4_800 {
            let y = c.next(m.next(0.0, 2.0), 1.0);
            assert!(y.is_finite() && y.abs() <= 1.0001);
            diff = diff.max((y - pure.next(0.0, 1.0)).abs());
        }
        assert!(diff > 0.5);
    }
}
