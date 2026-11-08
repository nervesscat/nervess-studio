//! Second-order IIR filter (biquad) with RBJ "Audio EQ Cookbook" coefficients, run as a
//! transposed direct form II with `f32` state.
//!
//! Coefficients are computed (in `f64`, for accuracy at low frequencies) only when a setter is
//! called, never per sample, so it is safe to drive from `set_param`. [`Coeffs::magnitude_db`]
//! evaluates the response at a frequency, for tests and for drawing EQ curves.

use std::f64::consts::PI;

/// Filter response shapes from the RBJ cookbook.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    LowPass,
    HighPass,
    /// Constant 0 dB peak gain band pass.
    BandPass,
    Notch,
    /// Bell: boosts or cuts around `freq` by `gain_db`, width set by `q`.
    Peak,
    LowShelf,
    HighShelf,
}

/// Normalised biquad coefficients (`a0` divided out).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Coeffs {
    pub b0: f32,
    pub b1: f32,
    pub b2: f32,
    pub a1: f32,
    pub a2: f32,
}

impl Coeffs {
    /// Passes the signal through unchanged.
    pub const IDENTITY: Coeffs = Coeffs {
        b0: 1.0,
        b1: 0.0,
        b2: 0.0,
        a1: 0.0,
        a2: 0.0,
    };

    /// Coefficients for `shape` at `freq` Hz. `q` is the resonance / bandwidth (0.7071 is
    /// Butterworth for the passes and a plain, non-overshooting slope for the shelves);
    /// `gain_db` is used only by `Peak` and the shelves. `freq` is clamped below Nyquist.
    pub fn new(shape: Shape, freq: f32, q: f32, gain_db: f32, sample_rate: f32) -> Self {
        let sr = sample_rate.max(1.0) as f64;
        let f = (freq as f64).clamp(1.0, sr * 0.49);
        let q = (q as f64).max(0.01);
        let w0 = 2.0 * PI * f / sr;
        let (sin, cos) = w0.sin_cos();
        let alpha = sin / (2.0 * q);
        let a = 10f64.powf(gain_db as f64 / 40.0);

        let (b0, b1, b2, a0, a1, a2) = match shape {
            Shape::LowPass => {
                let b = (1.0 - cos) / 2.0;
                (b, 1.0 - cos, b, 1.0 + alpha, -2.0 * cos, 1.0 - alpha)
            }
            Shape::HighPass => {
                let b = (1.0 + cos) / 2.0;
                (b, -(1.0 + cos), b, 1.0 + alpha, -2.0 * cos, 1.0 - alpha)
            }
            Shape::BandPass => (alpha, 0.0, -alpha, 1.0 + alpha, -2.0 * cos, 1.0 - alpha),
            Shape::Notch => (1.0, -2.0 * cos, 1.0, 1.0 + alpha, -2.0 * cos, 1.0 - alpha),
            Shape::Peak => (
                1.0 + alpha * a,
                -2.0 * cos,
                1.0 - alpha * a,
                1.0 + alpha / a,
                -2.0 * cos,
                1.0 - alpha / a,
            ),
            Shape::LowShelf => {
                let s = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) - (a - 1.0) * cos + s),
                    2.0 * a * ((a - 1.0) - (a + 1.0) * cos),
                    a * ((a + 1.0) - (a - 1.0) * cos - s),
                    (a + 1.0) + (a - 1.0) * cos + s,
                    -2.0 * ((a - 1.0) + (a + 1.0) * cos),
                    (a + 1.0) + (a - 1.0) * cos - s,
                )
            }
            Shape::HighShelf => {
                let s = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) + (a - 1.0) * cos + s),
                    -2.0 * a * ((a - 1.0) + (a + 1.0) * cos),
                    a * ((a + 1.0) + (a - 1.0) * cos - s),
                    (a + 1.0) - (a - 1.0) * cos + s,
                    2.0 * ((a - 1.0) - (a + 1.0) * cos),
                    (a + 1.0) - (a - 1.0) * cos - s,
                )
            }
        };
        Coeffs {
            b0: (b0 / a0) as f32,
            b1: (b1 / a0) as f32,
            b2: (b2 / a0) as f32,
            a1: (a1 / a0) as f32,
            a2: (a2 / a0) as f32,
        }
    }

    /// Gain of the filter at `freq` Hz, in dB.
    pub fn magnitude_db(&self, freq: f32, sample_rate: f32) -> f32 {
        let w = 2.0 * PI * freq as f64 / sample_rate as f64;
        let (s1, c1) = w.sin_cos();
        let (s2, c2) = (2.0 * w).sin_cos();
        let (b0, b1, b2) = (self.b0 as f64, self.b1 as f64, self.b2 as f64);
        let (a1, a2) = (self.a1 as f64, self.a2 as f64);
        // H(e^jw) = (b0 + b1 e^-jw + b2 e^-2jw) / (1 + a1 e^-jw + a2 e^-2jw)
        let nr = b0 + b1 * c1 + b2 * c2;
        let ni = -(b1 * s1 + b2 * s2);
        let dr = 1.0 + a1 * c1 + a2 * c2;
        let di = -(a1 * s1 + a2 * s2);
        let mag2 = (nr * nr + ni * ni) / (dr * dr + di * di).max(1e-30);
        (10.0 * mag2.max(1e-30).log10()) as f32
    }
}

impl Default for Coeffs {
    fn default() -> Self {
        Self::IDENTITY
    }
}

/// One biquad section: coefficients plus TDF-II state.
#[derive(Debug, Clone, Copy, Default)]
pub struct Biquad {
    c: Coeffs,
    z1: f32,
    z2: f32,
}

impl Biquad {
    /// A pass-through filter; call [`Biquad::set`] to give it a shape.
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with(shape: Shape, freq: f32, q: f32, gain_db: f32, sample_rate: f32) -> Self {
        Self {
            c: Coeffs::new(shape, freq, q, gain_db, sample_rate),
            ..Self::default()
        }
    }

    /// Recomputes the coefficients; the state is kept so changes do not click.
    pub fn set(&mut self, shape: Shape, freq: f32, q: f32, gain_db: f32, sample_rate: f32) {
        self.c = Coeffs::new(shape, freq, q, gain_db, sample_rate);
    }

    pub fn set_lowpass(&mut self, freq: f32, q: f32, sr: f32) {
        self.set(Shape::LowPass, freq, q, 0.0, sr);
    }

    pub fn set_highpass(&mut self, freq: f32, q: f32, sr: f32) {
        self.set(Shape::HighPass, freq, q, 0.0, sr);
    }

    pub fn set_bandpass(&mut self, freq: f32, q: f32, sr: f32) {
        self.set(Shape::BandPass, freq, q, 0.0, sr);
    }

    pub fn set_notch(&mut self, freq: f32, q: f32, sr: f32) {
        self.set(Shape::Notch, freq, q, 0.0, sr);
    }

    pub fn set_peak(&mut self, freq: f32, q: f32, gain_db: f32, sr: f32) {
        self.set(Shape::Peak, freq, q, gain_db, sr);
    }

    pub fn set_low_shelf(&mut self, freq: f32, q: f32, gain_db: f32, sr: f32) {
        self.set(Shape::LowShelf, freq, q, gain_db, sr);
    }

    pub fn set_high_shelf(&mut self, freq: f32, q: f32, gain_db: f32, sr: f32) {
        self.set(Shape::HighShelf, freq, q, gain_db, sr);
    }

    pub fn set_coeffs(&mut self, c: Coeffs) {
        self.c = c;
    }

    pub fn coeffs(&self) -> &Coeffs {
        &self.c
    }

    pub fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }

    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let c = &self.c;
        let y = c.b0 * x + self.z1;
        self.z1 = c.b1 * x - c.a1 * y + self.z2;
        self.z2 = c.b2 * x - c.a2 * y;
        y
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;
    const BUTTERWORTH: f32 = std::f32::consts::FRAC_1_SQRT_2;

    /// RMS gain in dB of a sine at `freq` through `f`, after the transient has settled.
    fn measured_db(f: &mut Biquad, freq: f32) -> f32 {
        let n = 24_000;
        let (mut e_in, mut e_out) = (0.0f64, 0.0f64);
        for i in 0..n {
            let x = (crate::TAU * freq * i as f32 / SR).sin();
            let y = f.process(x);
            if i > n / 2 {
                e_in += (x * x) as f64;
                e_out += (y * y) as f64;
            }
        }
        (10.0 * (e_out / e_in).log10()) as f32
    }

    #[test]
    fn peak_magnitude_matches_requested_gain() {
        let c = Coeffs::new(Shape::Peak, 1000.0, 1.0, 9.0, SR);
        assert!((c.magnitude_db(1000.0, SR) - 9.0).abs() < 0.01);
        assert!(c.magnitude_db(20.0, SR).abs() < 0.1);
        let mut f = Biquad::with(Shape::Peak, 1000.0, 1.0, 9.0, SR);
        assert!((measured_db(&mut f, 1000.0) - 9.0).abs() < 0.2);
    }

    #[test]
    fn shelves_and_passes_have_the_right_response() {
        let ls = Coeffs::new(Shape::LowShelf, 200.0, BUTTERWORTH, -6.0, SR);
        assert!((ls.magnitude_db(10.0, SR) + 6.0).abs() < 0.1);
        assert!(ls.magnitude_db(10_000.0, SR).abs() < 0.1);
        let hs = Coeffs::new(Shape::HighShelf, 5000.0, BUTTERWORTH, 6.0, SR);
        assert!((hs.magnitude_db(20_000.0, SR) - 6.0).abs() < 0.3);
        let hp = Coeffs::new(Shape::HighPass, 100.0, BUTTERWORTH, 0.0, SR);
        assert!((hp.magnitude_db(100.0, SR) + 3.01).abs() < 0.05);
        assert!(hp.magnitude_db(25.0, SR) < -20.0);
        let lp = Coeffs::new(Shape::LowPass, 1000.0, BUTTERWORTH, 0.0, SR);
        assert!(lp.magnitude_db(100.0, SR).abs() < 0.05);
        let notch = Coeffs::new(Shape::Notch, 1000.0, 2.0, 0.0, SR);
        assert!(notch.magnitude_db(1000.0, SR) < -40.0);
        let bp = Coeffs::new(Shape::BandPass, 1000.0, 2.0, 0.0, SR);
        assert!(bp.magnitude_db(1000.0, SR).abs() < 0.05);
    }

    #[test]
    fn reset_clears_state() {
        let mut f = Biquad::with(Shape::LowPass, 500.0, BUTTERWORTH, 0.0, SR);
        for _ in 0..100 {
            f.process(1.0);
        }
        f.reset();
        assert_eq!(f.process(0.0), 0.0);
    }
}
