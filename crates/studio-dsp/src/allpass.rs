//! Allpass sections: diffusion for reverbs, phase shift for phasers.

use crate::delay::DelayLine;

/// Schroeder allpass around a delay line, optionally modulated (the "wander" of Lexicon-style
/// halls). `y = -g*x + d; line <- x + g*y` where `d` is the delayed signal.
#[derive(Debug, Clone)]
pub struct Allpass {
    line: DelayLine,
    /// Delay in samples.
    pub delay: f32,
    /// Feedback/feedforward gain, typically 0.5..0.75.
    pub gain: f32,
}

impl Allpass {
    /// `max_delay` samples of capacity; `delay` starts at `max_delay`.
    pub fn new(max_delay: usize, gain: f32) -> Self {
        Self {
            line: DelayLine::new(max_delay + 4),
            delay: max_delay as f32,
            gain,
        }
    }

    pub fn clear(&mut self) {
        self.line.clear();
    }

    /// Fixed (integer) delay.
    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let d = self.line.tap((self.delay as usize).max(1) - 1);
        self.step(x, d)
    }

    /// Delay offset by `offset` samples (interpolated), for modulated diffusion.
    #[inline]
    pub fn process_mod(&mut self, x: f32, offset: f32) -> f32 {
        let d = self.line.read((self.delay + offset - 1.0).max(0.0));
        self.step(x, d)
    }

    #[inline]
    fn step(&mut self, x: f32, d: f32) -> f32 {
        let v = x + self.gain * d;
        self.line.write(v);
        d - self.gain * v
    }
}

/// First-order allpass (one pole), the stage of an analog phaser. The break frequency sets
/// where the stage shifts the phase by 90 degrees.
#[derive(Debug, Clone, Default)]
pub struct Allpass1 {
    a: f32,
    z: f32,
}

impl Allpass1 {
    pub fn set(&mut self, freq_hz: f32, sample_rate: f32) {
        let t = (std::f32::consts::PI * freq_hz.clamp(1.0, sample_rate * 0.49) / sample_rate).tan();
        self.a = (t - 1.0) / (t + 1.0);
    }

    /// Sets the coefficient directly (-1..1).
    pub fn set_coef(&mut self, a: f32) {
        self.a = a;
    }

    pub fn clear(&mut self) {
        self.z = 0.0;
    }

    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let y = self.a * x + self.z;
        self.z = x - self.a * y;
        y
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allpass_preserves_energy() {
        let mut ap = Allpass::new(113, 0.6);
        let mut e = 0.0;
        for i in 0..20_000 {
            let y = ap.process(if i == 0 { 1.0 } else { 0.0 });
            e += y * y;
        }
        assert!((e - 1.0).abs() < 1e-3, "energy {e}");
        let mut ap1 = Allpass1::default();
        ap1.set(1000.0, 48_000.0);
        let mut e = 0.0;
        for i in 0..20_000 {
            let y = ap1.process(if i == 0 { 1.0 } else { 0.0 });
            e += y * y;
        }
        assert!((e - 1.0).abs() < 1e-3, "energy {e}");
    }
}
