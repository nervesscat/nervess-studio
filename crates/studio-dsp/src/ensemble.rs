//! String-machine ensemble (ARP Solina, Roland RS-505): three BBD delay lines whose delay times
//! are swept by a slow and a fast LFO, each 120° apart, so the copies never move together.
//! Panned left, centre and right it turns a static divide-down saw into a lush string section.

use crate::{Bbd, Lfo, LfoShape};

/// Rates (Hz) of the slow chorus and the fast vibrato components.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EnsembleRates {
    pub slow: f32,
    pub fast: f32,
}

impl EnsembleRates {
    /// The Solina's: a ~0.6 Hz chorus with ~6 Hz shimmer.
    pub const SOLINA: Self = Self {
        slow: 0.63,
        fast: 6.3,
    };
    /// Slower and deeper, closer to the RS-505 / Jupiter ensemble.
    pub const RS: Self = Self {
        slow: 0.45,
        fast: 4.8,
    };
}

#[derive(Debug, Clone)]
pub struct Ensemble {
    lines: [Bbd; 3],
    slow: Lfo,
    fast: Lfo,
    centre: f32,
    slow_depth: f32,
    fast_depth: f32,
    width: f32,
    sr: f32,
}

impl Ensemble {
    pub fn new(sample_rate: f32) -> Self {
        let mut e = Self {
            lines: [
                Bbd::new(15.0, sample_rate),
                Bbd::new(15.0, sample_rate),
                Bbd::new(15.0, sample_rate),
            ],
            slow: Lfo::new(LfoShape::Sine),
            fast: Lfo::new(LfoShape::Sine),
            centre: 0.0,
            slow_depth: 0.0,
            fast_depth: 0.0,
            width: 1.0,
            sr: sample_rate,
        };
        for l in &mut e.lines {
            l.set_bandwidth(9_000.0);
        }
        e.set_rates(EnsembleRates::SOLINA);
        e.set(0.7, 0.5, 1.0);
        e
    }

    pub fn set_rates(&mut self, rates: EnsembleRates) {
        self.slow.set_rate(rates.slow, self.sr);
        self.fast.set_rate(rates.fast, self.sr);
    }

    /// `depth` 0..1 scales both sweeps; `fast_mix` 0..1 trades the slow chorus for the fast
    /// vibrato; `width` 0..1 from mono to the lines panned hard left / centre / right.
    pub fn set(&mut self, depth: f32, fast_mix: f32, width: f32) {
        let ms = self.sr * 0.001;
        let depth = depth.clamp(0.0, 1.0);
        let fast_mix = fast_mix.clamp(0.0, 1.0);
        self.centre = 6.0 * ms;
        self.slow_depth = 3.0 * ms * depth * (1.0 - 0.6 * fast_mix);
        self.fast_depth = 0.5 * ms * depth * (0.4 + fast_mix);
        self.width = width.clamp(0.0, 1.0);
    }

    pub fn clear(&mut self) {
        for l in &mut self.lines {
            l.clear();
        }
    }

    /// Mono in, stereo out, fully wet (the Solina has no dry path).
    #[inline]
    pub fn process(&mut self, x: f32) -> (f32, f32) {
        self.slow.advance();
        self.fast.advance();
        let mut taps = [0.0f32; 3];
        for (i, (line, tap)) in self.lines.iter_mut().zip(taps.iter_mut()).enumerate() {
            let offset = i as f32 / 3.0;
            let d = self.centre
                + self.slow_depth * self.slow.value_at(offset)
                + self.fast_depth * self.fast.value_at(offset);
            *tap = line.process(x, d);
        }
        let [a, b, c] = taps;
        let mono = (a + b + c) * (1.0 / 3.0);
        let l = (a + 0.7 * b) * (1.0 / 1.7);
        let r = (c + 0.7 * b) * (1.0 / 1.7);
        (
            mono + (l - mono) * self.width,
            mono + (r - mono) * self.width,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ensemble_is_finite_stereo_and_mono_at_zero_width() {
        let sr = 48_000.0;
        let mut e = Ensemble::new(sr);
        let mut diff = 0f32;
        for i in 0..24_000 {
            let x = 0.5 * ((i as f32 * 220.0 / sr).fract() * 2.0 - 1.0);
            let (l, r) = e.process(x);
            assert!(l.is_finite() && r.is_finite() && l.abs() < 1.5 && r.abs() < 1.5);
            diff = diff.max((l - r).abs());
        }
        assert!(diff > 0.01, "max L/R difference {diff}");
        e.set(0.7, 0.5, 0.0);
        for i in 0..100 {
            let (l, r) = e.process((i as f32 * 0.1).sin());
            assert!((l - r).abs() < 1e-6);
        }
    }
}
