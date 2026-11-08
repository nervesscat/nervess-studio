//! Low-frequency modulation sources: LFOs for chorus/flanger/phaser and a smoothed random
//! source for tape wow and flutter.

use crate::TAU;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LfoShape {
    Sine,
    Triangle,
}

/// Bipolar (-1..1) LFO. Phase is 0..1.
#[derive(Debug, Clone)]
pub struct Lfo {
    phase: f32,
    inc: f32,
    pub shape: LfoShape,
}

impl Lfo {
    pub fn new(shape: LfoShape) -> Self {
        Self {
            phase: 0.0,
            inc: 0.0,
            shape,
        }
    }

    pub fn set_rate(&mut self, hz: f32, sample_rate: f32) {
        self.inc = (hz / sample_rate).clamp(0.0, 0.5);
    }

    pub fn set_phase(&mut self, phase: f32) {
        self.phase = phase.rem_euclid(1.0);
    }

    pub fn phase(&self) -> f32 {
        self.phase
    }

    /// The value at the current phase plus `offset` (0..1), without advancing.
    #[inline]
    pub fn value_at(&self, offset: f32) -> f32 {
        let p = crate::math::fract(self.phase + offset);
        match self.shape {
            LfoShape::Sine => (p * TAU).sin(),
            LfoShape::Triangle => 1.0 - 4.0 * (p - 0.5).abs(),
        }
    }

    /// Advances one sample without evaluating the waveform: for callers that read the new
    /// position through [`Lfo::value_at`] (often at two offsets), or not at all this sample.
    /// `next` evaluates a sine every call, which such callers threw away.
    #[inline]
    pub fn advance(&mut self) {
        self.phase += self.inc;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
    }

    /// Advances one sample and returns the new value.
    #[inline]
    pub fn next(&mut self) -> f32 {
        self.phase += self.inc;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        self.value_at(0.0)
    }
}

/// Smoothed random modulation (-1..1 roughly): new random targets at `rate` Hz, glided to
/// with a cosine curve. Deterministic for a given seed.
#[derive(Debug, Clone)]
pub struct Drift {
    state: u32,
    from: f32,
    to: f32,
    phase: f32,
    inc: f32,
}

impl Drift {
    pub fn new(seed: u32) -> Self {
        let mut d = Self {
            state: seed.max(1),
            from: 0.0,
            to: 0.0,
            phase: 0.0,
            inc: 0.0,
        };
        d.to = d.rand();
        d
    }

    pub fn set_rate(&mut self, hz: f32, sample_rate: f32) {
        self.inc = (hz / sample_rate).clamp(0.0, 0.5);
    }

    pub fn reset(&mut self) {
        self.from = 0.0;
        self.phase = 0.0;
    }

    #[inline]
    fn rand(&mut self) -> f32 {
        // xorshift32
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.state = x;
        (x as f32 / u32::MAX as f32) * 2.0 - 1.0
    }

    #[inline]
    pub fn next(&mut self) -> f32 {
        self.phase += self.inc;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
            self.from = self.to;
            self.to = self.rand();
        }
        let t = 0.5 - 0.5 * (self.phase * std::f32::consts::PI).cos();
        self.from + (self.to - self.from) * t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sources_stay_in_range() {
        let mut l = Lfo::new(LfoShape::Triangle);
        l.set_rate(3.0, 48_000.0);
        let mut d = Drift::new(7);
        d.set_rate(5.0, 48_000.0);
        for _ in 0..48_000 {
            assert!(l.next().abs() <= 1.0);
            assert!(d.next().abs() <= 1.0);
        }
    }

    #[test]
    fn advance_moves_as_next_does() {
        let (mut a, mut b) = (Lfo::new(LfoShape::Sine), Lfo::new(LfoShape::Sine));
        a.set_rate(3.7, 48_000.0);
        b.set_rate(3.7, 48_000.0);
        for _ in 0..30_000 {
            let v = a.next();
            b.advance();
            assert_eq!(v.to_bits(), b.value_at(0.0).to_bits());
        }
    }
}
