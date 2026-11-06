//! Four-pole OTA low-pass in the style of the Roland IR3109 (Juno-6/60/106, Jupiter-8): four
//! zero-delay-feedback one-pole stages in series with global resonance feedback and soft
//! clipping at the input, so the resonance stays round and the filter self-oscillates at the
//! top of its range.

/// 24 dB/oct resonant low-pass. Set coefficients per block (`set`), then `process` per sample.
#[derive(Debug, Clone)]
pub struct OtaLowpass {
    s: [f32; 4],
    /// One stage's g / (1 + g).
    big_g: f32,
    k: f32,
    makeup: f32,
}

impl Default for OtaLowpass {
    fn default() -> Self {
        let mut f = Self {
            s: [0.0; 4],
            big_g: 0.0,
            k: 0.0,
            makeup: 1.0,
        };
        f.set(1_000.0, 0.0, 48_000.0);
        f
    }
}

impl OtaLowpass {
    /// `resonance` 0..1; near 1 it self-oscillates.
    pub fn set(&mut self, cutoff_hz: f32, resonance: f32, sample_rate: f32) {
        let fc = cutoff_hz.clamp(10.0, sample_rate * 0.45);
        let g = (std::f32::consts::PI * fc / sample_rate).tan();
        self.big_g = g / (1.0 + g);
        self.k = 4.3 * resonance.clamp(0.0, 1.0);
        // Resonance thins the passband (gain 1 / (1 + k) at DC); give some of it back.
        self.makeup = 1.0 + 0.5 * self.k;
    }

    pub fn reset(&mut self) {
        self.s = [0.0; 4];
    }

    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let g = self.big_g;
        let h = 1.0 - g;
        // Solve the feedback loop for the linear part, then saturate the loop input.
        let sum = h * (g * g * g * self.s[0] + g * g * self.s[1] + g * self.s[2] + self.s[3]);
        let g4 = g * g * g * g;
        let y4 = (g4 * x + sum) / (1.0 + self.k * g4);
        let mut u = soft_clip(x - self.k * y4);
        for s in &mut self.s {
            let v = (u - *s) * g;
            let y = v + *s;
            *s = y + v;
            u = y;
        }
        u * self.makeup
    }
}

#[inline]
fn soft_clip(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    x * (27.0 + x * x) / (27.0 + 9.0 * x * x)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine_gain(f: &mut OtaLowpass, hz: f32) -> f32 {
        f.reset();
        let mut peak = 0f32;
        for i in 0..9_600 {
            let y = f.process(0.2 * (i as f32 * hz / 48_000.0 * crate::TAU).sin());
            if i > 4_800 {
                peak = peak.max(y.abs());
            }
        }
        peak / 0.2
    }

    #[test]
    fn passes_lows_cuts_highs_and_self_oscillates() {
        let mut f = OtaLowpass::default();
        f.set(1_000.0, 0.0, 48_000.0);
        assert!(sine_gain(&mut f, 100.0) > 0.9);
        assert!(sine_gain(&mut f, 8_000.0) < 0.01);

        // Full resonance: an impulse keeps ringing, bounded.
        f.set(1_000.0, 1.0, 48_000.0);
        f.reset();
        f.process(1.0);
        let mut late = 0f32;
        for i in 0..24_000 {
            let y = f.process(0.0);
            assert!(y.is_finite() && y.abs() < 4.0);
            if i > 19_200 {
                late = late.max(y.abs());
            }
        }
        assert!(late > 0.05, "late {late}");
    }
}
