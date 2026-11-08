//! Delay line with fractional (modulated) reads: the core of chorus, flanger, echo and reverb.

/// A circular buffer. Capacity is fixed at construction; `write` then `read` never allocate.
///
/// Delays are measured in samples from the most recent write: `read(1.0)` is the previous
/// sample written. Write the current input after reading when the line sits in a feedback loop.
#[derive(Debug, Clone)]
pub struct DelayLine {
    /// Invariant: `buf.len() == mask + 1`, a power of two, never resized after `new`. Every
    /// index is masked, so reads and writes skip the bounds check.
    buf: Vec<f32>,
    mask: usize,
    pos: usize,
    /// `max_delay()`, kept so per-sample reads do not convert it again.
    max: f32,
}

impl DelayLine {
    /// A line that can delay by at least `max_samples` (rounded up to a power of two).
    pub fn new(max_samples: usize) -> Self {
        let len = (max_samples + 4).next_power_of_two();
        Self {
            buf: vec![0.0; len],
            mask: len - 1,
            pos: 0,
            max: (len - 3) as f32,
        }
    }

    /// A line long enough for `max_seconds` at `sample_rate`.
    pub fn with_seconds(max_seconds: f32, sample_rate: f32) -> Self {
        Self::new((max_seconds * sample_rate).ceil() as usize + 1)
    }

    /// The longest delay in samples that can be read with interpolation.
    pub fn max_delay(&self) -> f32 {
        self.max
    }

    pub fn clear(&mut self) {
        self.buf.fill(0.0);
    }

    #[inline]
    pub fn write(&mut self, x: f32) {
        self.pos = (self.pos + 1) & self.mask;
        // SAFETY: `pos` is masked and `buf.len() == mask + 1`.
        unsafe { *self.buf.get_unchecked_mut(self.pos) = x };
    }

    /// The sample written `n` writes ago (0 = the latest).
    #[inline]
    pub fn tap(&self, n: usize) -> f32 {
        // SAFETY: the index is masked and `buf.len() == mask + 1`.
        unsafe { *self.buf.get_unchecked(self.pos.wrapping_sub(n) & self.mask) }
    }

    /// Linear interpolation; `delay` is clamped to `0..=max_delay()` (NaN reads at 0).
    #[inline]
    pub fn read(&self, delay: f32) -> f32 {
        // max/min rather than clamp: no bounds assert per sample, and NaN lands in range.
        let d = delay.max(0.0).min(self.max);
        let i = d as usize;
        let f = d - i as f32;
        let a = self.tap(i);
        let b = self.tap(i + 1);
        a + (b - a) * f
    }

    /// Cubic Hermite interpolation: smoother for strongly modulated delays (chorus, wow).
    #[inline]
    pub fn read_cubic(&self, delay: f32) -> f32 {
        let d = delay.max(1.0).min(self.max - 1.0);
        let i = d as usize;
        let f = d - i as f32;
        let xm1 = self.tap(i - 1);
        let x0 = self.tap(i);
        let x1 = self.tap(i + 1);
        let x2 = self.tap(i + 2);
        let c1 = 0.5 * (x1 - xm1);
        let c2 = xm1 - 2.5 * x0 + 2.0 * x1 - 0.5 * x2;
        let c3 = 0.5 * (x2 - xm1) + 1.5 * (x0 - x1);
        ((c3 * f + c2) * f + c1) * f + x0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integer_and_fractional_reads() {
        let mut d = DelayLine::new(16);
        for i in 0..10 {
            d.write(i as f32);
        }
        assert_eq!(d.tap(0), 9.0);
        assert_eq!(d.read(3.0), 6.0);
        assert!((d.read(2.5) - 6.5).abs() < 1e-6);
        assert!((d.read_cubic(2.5) - 6.5).abs() < 1e-5);
        d.clear();
        assert_eq!(d.read(3.0), 0.0);
    }

    #[test]
    fn out_of_range_reads_stay_in_the_buffer() {
        let mut d = DelayLine::new(8);
        for i in 0..40 {
            d.write(i as f32);
        }
        let max = d.max_delay();
        assert_eq!(d.read(-5.0), d.tap(0));
        assert_eq!(d.read(1e9), d.read(max));
        assert_eq!(d.read_cubic(1e9), d.read_cubic(max - 1.0));
        assert_eq!(d.read_cubic(-3.0), d.read_cubic(1.0));
        assert!(d.read(f32::NAN).is_finite());
        assert!(d.read_cubic(f32::NAN).is_finite());
        assert!(d.read(f32::INFINITY).is_finite());
    }
}
