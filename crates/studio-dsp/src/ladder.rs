//! Moog transistor ladder low-pass (24 dB/oct): four zero-delay-feedback one-pole stages with
//! the feedback loop solved per sample, soft saturation at every stage like the transistor
//! pairs, 2x oversampling inside, and resonance that self-oscillates near the top.

#[derive(Debug, Clone)]
pub struct Ladder {
    s: [f32; 4],
    /// One stage's g / (1 + g) at the oversampled rate.
    big_g: f32,
    k: f32,
    makeup: f32,
    x_prev: f32,
    sr: f32,
}

impl Ladder {
    pub fn new(sample_rate: f32) -> Self {
        let mut f = Self {
            s: [0.0; 4],
            big_g: 0.0,
            k: 0.0,
            makeup: 1.0,
            x_prev: 0.0,
            sr: sample_rate,
        };
        f.set(1_000.0, 0.0);
        f
    }

    /// `resonance` 0..1; from about 0.95 it self-oscillates. Cheap enough to call every few
    /// samples for envelope sweeps.
    pub fn set(&mut self, cutoff_hz: f32, resonance: f32) {
        let os = 2.0 * self.sr;
        let fc = cutoff_hz.clamp(10.0, self.sr * 0.45);
        let g = (std::f32::consts::PI * fc / os).tan();
        self.big_g = g / (1.0 + g);
        self.k = 4.2 * resonance.clamp(0.0, 1.0);
        // The real ladder loses bass as resonance rises; give a little of it back.
        self.makeup = 1.0 + 0.25 * self.k;
    }

    pub fn reset(&mut self) {
        self.s = [0.0; 4];
        self.x_prev = 0.0;
    }

    #[inline]
    fn tick(&mut self, x: f32) -> f32 {
        let g = self.big_g;
        let h = 1.0 - g;
        let sum = h * (g * g * g * self.s[0] + g * g * self.s[1] + g * self.s[2] + self.s[3]);
        let g4 = g * g * g * g;
        let y4 = (g4 * x + sum) / (1.0 + self.k * g4);
        let mut u = x - self.k * y4;
        for s in &mut self.s {
            let v = (soft_clip(u) - *s) * g;
            let y = v + *s;
            *s = y + v;
            u = y;
        }
        u
    }

    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let a = self.tick(0.5 * (self.x_prev + x));
        let b = self.tick(x);
        self.x_prev = x;
        0.5 * (a + b) * self.makeup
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

    #[test]
    fn stable_filters_and_self_oscillates() {
        let sr = 48_000.0;
        let mut f = Ladder::new(sr);
        // A loud saw through every cutoff stays finite and bounded.
        for &fc in &[20.0, 500.0, 5_000.0, 20_000.0] {
            f.set(fc, 0.7);
            for i in 0..4_800 {
                let x = 2.0 * ((i as f32 * 110.0 / sr).fract() * 2.0 - 1.0);
                let y = f.process(x);
                assert!(y.is_finite() && y.abs() < 6.0, "{fc}: {y}");
            }
        }
        // Low cutoff kills a high sine.
        f.set(300.0, 0.0);
        f.reset();
        let mut peak = 0f32;
        for i in 0..9_600 {
            let y = f.process((i as f32 * 6_000.0 / sr * crate::TAU).sin());
            if i > 4_800 {
                peak = peak.max(y.abs());
            }
        }
        assert!(peak < 0.01, "peak {peak}");
        // Full resonance rings on after an impulse.
        f.set(800.0, 1.0);
        f.reset();
        f.process(1.0);
        let mut late = 0f32;
        for i in 0..24_000 {
            let y = f.process(0.0);
            if i > 19_200 {
                late = late.max(y.abs());
            }
        }
        assert!(late > 0.05, "late {late}");
    }
}
