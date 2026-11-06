//! Portamento: glides a pitch (in semitones) to its target in a fixed time, whatever the
//! interval, like the constant-time glide of most analog monosynths' modern recreations.

#[derive(Debug, Clone)]
pub struct Glide {
    value: f32,
    target: f32,
    step: f32,
    /// Glide time in calls of `next`.
    steps: f32,
}

impl Glide {
    pub fn new(value: f32) -> Self {
        Self {
            value,
            target: value,
            step: 0.0,
            steps: 0.0,
        }
    }

    /// `seconds` for any glide; `rate` is how often `next` is called per second (the sample
    /// rate, or a control rate). 0 seconds jumps.
    pub fn set_time(&mut self, seconds: f32, rate: f32) {
        self.steps = (seconds.max(0.0) * rate).floor();
    }

    /// Starts gliding from the current value to `target`.
    pub fn set_target(&mut self, target: f32) {
        self.target = target;
        if self.steps < 1.0 {
            self.value = target;
            self.step = 0.0;
        } else {
            self.step = (target - self.value) / self.steps;
        }
    }

    /// Jumps straight to `value` (first note, glide off).
    pub fn jump(&mut self, value: f32) {
        self.value = value;
        self.target = value;
        self.step = 0.0;
    }

    pub fn value(&self) -> f32 {
        self.value
    }

    pub fn target(&self) -> f32 {
        self.target
    }

    #[inline]
    pub fn next(&mut self) -> f32 {
        if self.value != self.target {
            self.value += self.step;
            let passed = if self.step > 0.0 {
                self.value >= self.target
            } else {
                self.value <= self.target
            };
            if passed || self.step == 0.0 {
                self.value = self.target;
            }
        }
        self.value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glide_takes_the_set_time_and_lands_exactly() {
        let mut g = Glide::new(60.0);
        g.set_time(0.01, 1_000.0); // 10 steps
        g.set_target(72.0);
        for _ in 0..5 {
            g.next();
        }
        assert!((g.value() - 66.0).abs() < 1e-4);
        for _ in 0..10 {
            g.next();
        }
        assert_eq!(g.value(), 72.0);
        g.set_time(0.0, 1_000.0);
        g.set_target(48.0);
        assert_eq!(g.next(), 48.0);
    }
}
