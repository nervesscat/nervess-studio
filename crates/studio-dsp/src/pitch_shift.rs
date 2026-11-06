//! Granular pitch shifter: two taps sweep through a delay line at the shifted rate, half a
//! window apart, crossfaded with Hann windows so each tap is silent when it jumps back. The
//! classic "shimmer" shifter: cheap, zero lookahead, a little grainy, ideal inside a reverb.

use crate::delay::DelayLine;

#[derive(Debug, Clone)]
pub struct PitchShifter {
    line: DelayLine,
    /// Window (grain) length in samples.
    window: f32,
    /// 0..1 position of tap A within the window.
    phase: f32,
    /// Playback rate: 2 is an octave up, 0.5 an octave down.
    ratio: f32,
}

impl PitchShifter {
    /// A shifter whose window can be up to `max_window` samples.
    pub fn new(max_window: usize) -> Self {
        Self {
            line: DelayLine::new(max_window + 8),
            window: max_window as f32,
            phase: 0.0,
            ratio: 1.0,
        }
    }

    pub fn set_ratio(&mut self, ratio: f32) {
        self.ratio = ratio.clamp(0.125, 8.0);
    }

    pub fn set_semitones(&mut self, semitones: f32) {
        self.set_ratio(2f32.powf(semitones / 12.0));
    }

    /// Grain length in samples (longer: smoother but more smeared). Clamped to the capacity.
    pub fn set_window(&mut self, samples: f32) {
        self.window = samples.clamp(16.0, self.line.max_delay() - 4.0);
    }

    pub fn clear(&mut self) {
        self.line.clear();
        self.phase = 0.0;
    }

    /// One sample in, one shifted sample out. The two windows always sum to one, so the
    /// shifter adds no gain (safe inside a feedback loop).
    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        self.line.write(x);
        self.phase = (self.phase + (1.0 - self.ratio) / self.window).rem_euclid(1.0);
        let pb = (self.phase + 0.5).fract();
        let wa = 0.5 - 0.5 * (crate::TAU * self.phase).cos();
        let a = self.line.read_cubic(1.0 + self.phase * self.window);
        let b = self.line.read_cubic(1.0 + pb * self.window);
        wa * a + (1.0 - wa) * b
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Frequency estimated from the zero-crossing rate.
    fn zc_freq(x: &[f32], sr: f32) -> f32 {
        let zc = x
            .windows(2)
            .filter(|w| (w[0] < 0.0) != (w[1] < 0.0))
            .count();
        zc as f32 * sr / (2.0 * x.len() as f32)
    }

    #[test]
    fn shifts_by_octaves_and_stays_bounded() {
        let sr = 48_000.0;
        for (st, want) in [(12.0, 880.0), (-12.0, 220.0), (0.0, 440.0)] {
            let mut p = PitchShifter::new(4_096);
            p.set_window(2_880.0);
            p.set_semitones(st);
            let y: Vec<f32> = (0..24_000)
                .map(|i| p.process((crate::TAU * 440.0 * i as f32 / sr).sin()))
                .collect();
            assert!(y.iter().all(|v| v.is_finite() && v.abs() <= 1.0 + 1e-4));
            let f = zc_freq(&y[4_800..], sr);
            assert!((f / want - 1.0).abs() < 0.05, "{st} st: {f} Hz");
        }
    }
}
