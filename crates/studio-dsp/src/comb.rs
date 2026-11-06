//! Feedback comb filter with damping in the loop (Freeverb/Schroeder style).

use crate::delay::DelayLine;

#[derive(Debug, Clone)]
pub struct Comb {
    line: DelayLine,
    /// Delay in samples.
    pub delay: usize,
    /// Loop gain, < 1 for stability.
    pub feedback: f32,
    /// 0 (bright) .. 1 (dark): one-pole lowpass in the loop.
    pub damp: f32,
    lp: f32,
}

impl Comb {
    pub fn new(delay: usize, feedback: f32, damp: f32) -> Self {
        Self {
            line: DelayLine::new(delay + 4),
            delay: delay.max(1),
            feedback,
            damp,
            lp: 0.0,
        }
    }

    pub fn clear(&mut self) {
        self.line.clear();
        self.lp = 0.0;
    }

    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let y = self.line.tap(self.delay - 1);
        self.lp = y + (self.lp - y) * self.damp;
        self.line
            .write(x + self.lp * self.feedback.clamp(-0.999, 0.999));
        y
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comb_decays() {
        let mut c = Comb::new(100, 0.9, 0.3);
        let mut late = 0.0f32;
        for i in 0..48_000 {
            let y = c.process(if i == 0 { 1.0 } else { 0.0 });
            assert!(y.is_finite() && y.abs() <= 1.0);
            if i > 40_000 {
                late = late.max(y.abs());
            }
        }
        assert!(late < 1e-4);
    }
}
