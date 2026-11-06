//! One-pole filters and parameter smoothing.

/// One-pole lowpass with a matching highpass output (`x - low`). Cheap tone control for
/// feedback loops, BBD and tape bandwidth, reverb damping.
#[derive(Debug, Clone, Default)]
pub struct OnePole {
    a: f32,
    z: f32,
}

impl OnePole {
    pub fn new(cutoff_hz: f32, sample_rate: f32) -> Self {
        let mut f = Self::default();
        f.set(cutoff_hz, sample_rate);
        f
    }

    pub fn set(&mut self, cutoff_hz: f32, sample_rate: f32) {
        let fc = cutoff_hz.clamp(1.0, sample_rate * 0.49);
        self.a = (-crate::TAU * fc / sample_rate).exp();
    }

    pub fn reset(&mut self) {
        self.z = 0.0;
    }

    #[inline]
    pub fn lowpass(&mut self, x: f32) -> f32 {
        self.z = x + (self.z - x) * self.a;
        self.z
    }

    #[inline]
    pub fn highpass(&mut self, x: f32) -> f32 {
        x - self.lowpass(x)
    }
}

/// Exponential smoother for parameter changes (avoids zipper noise and delay-time jumps).
#[derive(Debug, Clone)]
pub struct Smoother {
    a: f32,
    pub value: f32,
    pub target: f32,
}

impl Smoother {
    /// `time_ms` to reach about 63% of a step.
    pub fn new(value: f32, time_ms: f32, sample_rate: f32) -> Self {
        Self {
            a: (-1.0 / (time_ms.max(0.01) * 0.001 * sample_rate)).exp(),
            value,
            target: value,
        }
    }

    /// Jumps straight to the target (on reset).
    pub fn snap(&mut self) {
        self.value = self.target;
    }

    #[inline]
    pub fn next(&mut self) -> f32 {
        self.value = self.target + (self.value - self.target) * self.a;
        self.value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lowpass_passes_dc_and_smoother_converges() {
        let mut f = OnePole::new(100.0, 48_000.0);
        let mut y = 0.0;
        for _ in 0..48_000 {
            y = f.lowpass(1.0);
        }
        assert!((y - 1.0).abs() < 1e-4);
        let mut s = Smoother::new(0.0, 10.0, 48_000.0);
        s.target = 1.0;
        for _ in 0..4_800 {
            s.next();
        }
        assert!((s.value - 1.0).abs() < 1e-3);
    }
}
