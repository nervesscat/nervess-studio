//! Reducing float audio to integers: plain rounding, TPDF dither, or TPDF dither with the
//! quantisation noise shaped away from where the ear is most sensitive.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Dither {
    /// Round to the nearest step (truncation distortion on quiet material).
    None,
    /// Triangular dither of ±1 step: the error becomes a constant, signal-independent hiss.
    #[default]
    Tpdf,
    /// TPDF dither with the error fed back through a 9-tap filter (Wannamaker's F-weighting),
    /// which moves the hiss from the 2-6 kHz region up above 15 kHz: about 1.5 dB less
    /// audible noise power than TPDF alone at 44.1 and 48 kHz.
    Shaped,
}

/// Wannamaker's 9-tap F-weighted noise-shaping filter.
const SHAPE: [f32; 9] = [
    2.412, -3.370, 3.937, -4.174, 3.353, -2.205, 1.281, -0.569, 0.0847,
];

/// A deterministic white noise source (xorshift), so a render is the same file every time.
struct Noise(u32);

impl Noise {
    fn uniform(&mut self) -> f32 {
        let mut s = self.0;
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        self.0 = s;
        s as f32 / u32::MAX as f32
    }

    fn tpdf(&mut self) -> f32 {
        self.uniform() - self.uniform()
    }
}

/// Quantises one channel to signed integers of `bits` (8 to 32). Each channel takes a
/// different `seed` so the dither is uncorrelated between them.
pub fn quantize(x: &[f32], bits: u32, dither: Dither, seed: u32) -> Vec<i32> {
    assert!((8..=32).contains(&bits), "{bits} bits");
    let full = ((1i64 << (bits - 1)) - 1) as f64;
    let lo = -(1i64 << (bits - 1)) as f64;
    let mut noise = Noise(seed.max(1).wrapping_mul(0x9e37_79b9) | 1);
    // Above 24 bits the dither is far below any converter's noise: just round.
    let dither = if bits > 24 { Dither::None } else { dither };
    let mut err = [0f32; 9];
    x.iter()
        .map(|&s| {
            let v = s.clamp(-1.0, 1.0) as f64 * full;
            match dither {
                Dither::None => v.round().clamp(lo, full) as i32,
                Dither::Tpdf => (v + noise.tpdf() as f64).round().clamp(lo, full) as i32,
                Dither::Shaped => {
                    let fb: f32 = SHAPE.iter().zip(&err).map(|(h, e)| h * e).sum();
                    let want = v - fb as f64;
                    let q = (want + noise.tpdf() as f64).round().clamp(lo, full);
                    // The error the next samples correct for, bounded so a clipped stretch
                    // cannot drive the loop unstable.
                    let e = ((q - want) as f32).clamp(-4.0, 4.0);
                    err.copy_within(0..8, 1);
                    err[0] = e;
                    q as i32
                }
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    fn tone(n: usize, amp: f64) -> Vec<f32> {
        (0..n)
            .map(|i| (amp * (TAU * 1_000.0 * i as f64 / 48_000.0).sin()) as f32)
            .collect()
    }

    /// The error (in steps) of a quantisation of `x` at 16 bits.
    fn error(x: &[f32], q: &[i32]) -> Vec<f64> {
        x.iter()
            .zip(q)
            .map(|(&s, &v)| v as f64 - s as f64 * 32_767.0)
            .collect()
    }

    /// Mean error power in a band (Hz) at 48 kHz, by a plain DFT over 2048-sample frames.
    fn band_power(e: &[f64], lo: f64, hi: f64) -> f64 {
        let n = 2048;
        let (mut total, mut count) = (0.0, 0);
        for frame in e.chunks_exact(n) {
            for k in (lo * n as f64 / 48_000.0) as usize..(hi * n as f64 / 48_000.0) as usize {
                let (mut re, mut im) = (0.0, 0.0);
                for (i, v) in frame.iter().enumerate() {
                    let w = TAU * k as f64 * i as f64 / n as f64;
                    re += v * w.cos();
                    im += v * w.sin();
                }
                total += (re * re + im * im) / n as f64;
                count += 1;
            }
        }
        total / count as f64
    }

    #[test]
    fn tpdf_error_is_signal_independent_noise_of_the_right_power() {
        // A tone of 0.4 steps: plain rounding loses it entirely, dither keeps it in the noise.
        let x = tone(48_000, 0.4 / 32_767.0);
        assert!(quantize(&x, 16, Dither::None, 1).iter().all(|&v| v == 0));
        let q = quantize(&x, 16, Dither::Tpdf, 1);
        let e = error(&x, &q);
        let mean = e.iter().sum::<f64>() / e.len() as f64;
        let power = e.iter().map(|v| v * v).sum::<f64>() / e.len() as f64;
        // TPDF of ±1 step plus rounding: 1/6 + 1/12 = 0.25 step².
        assert!(mean.abs() < 0.01, "{mean}");
        assert!((power - 0.25).abs() < 0.02, "{power}");
        // The tone survives: correlate the output with it.
        let corr: f64 = q
            .iter()
            .zip(&x)
            .map(|(&v, &s)| v as f64 * s as f64)
            .sum::<f64>()
            / x.iter().map(|&s| (s as f64).powi(2)).sum::<f64>();
        assert!((corr - 32_767.0).abs() < 32_767.0 * 0.1, "{corr}");
    }

    #[test]
    fn shaped_dither_moves_noise_out_of_the_sensitive_band() {
        let x = tone(16_384, 0.1);
        let flat = error(&x, &quantize(&x, 16, Dither::Tpdf, 7));
        let shaped = error(&x, &quantize(&x, 16, Dither::Shaped, 7));
        let mid = |e: &[f64]| band_power(e, 2_000.0, 6_000.0);
        let top = |e: &[f64]| band_power(e, 16_000.0, 23_000.0);
        assert!(
            mid(&shaped) < mid(&flat) * 0.5,
            "2-6 kHz: shaped {} flat {}",
            mid(&shaped),
            mid(&flat)
        );
        assert!(top(&shaped) > top(&flat) * 2.0);
    }

    #[test]
    fn clipped_and_full_scale_input_stays_in_range() {
        let x: Vec<f32> = (0..4_000)
            .map(|i| if i % 50 < 25 { 1.5 } else { -1.5 })
            .collect();
        for d in [Dither::None, Dither::Tpdf, Dither::Shaped] {
            let q = quantize(&x, 16, d, 3);
            assert!(q.iter().all(|&v| (-32_768..=32_767).contains(&v)), "{d:?}");
            let q = quantize(&x, 24, d, 3);
            assert!(q.iter().all(|&v| (-8_388_608..=8_388_607).contains(&v)));
        }
        // The loop recovers after clipping: a quiet tone afterwards is still quantised finely.
        let mut x = x;
        x.extend(tone(4_000, 0.01));
        let q = quantize(&x, 16, Dither::Shaped, 3);
        let tail = &error(&x, &q)[6_000..];
        let power = tail.iter().map(|v| v * v).sum::<f64>() / tail.len() as f64;
        assert!(power < 20.0, "{power}");
    }

    #[test]
    fn the_same_seed_gives_the_same_samples() {
        let x = tone(1_000, 0.3);
        assert_eq!(
            quantize(&x, 16, Dither::Shaped, 9),
            quantize(&x, 16, Dither::Shaped, 9)
        );
        assert_ne!(
            quantize(&x, 16, Dither::Tpdf, 1),
            quantize(&x, 16, Dither::Tpdf, 2)
        );
    }
}
