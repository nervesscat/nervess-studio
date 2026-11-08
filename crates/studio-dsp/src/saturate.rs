//! Waveshapers for saturation and distortion, as plain per-sample functions. All map a
//! moderate input to roughly -1..1; run them oversampled (see [`crate::oversample`]) when
//! they are driven hard, since every one of them adds harmonics.

/// Rational tanh approximation (Padé 3/2), exact at 0 and saturating to ±1 beyond ±3.
#[inline]
pub fn tanh_fast(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    let x2 = x * x;
    x * (27.0 + x2) / (27.0 + 9.0 * x2)
}

/// Cubic soft clip: linear-ish near 0, smooth knee into a flat ±1 at |x| >= 1.
#[inline]
pub fn soft_clip(x: f32) -> f32 {
    let x = x.clamp(-1.0, 1.0);
    1.5 * x - 0.5 * x * x * x
}

/// Hard clip at ±1: the harshest, most transistor-like edge.
#[inline]
pub fn hard_clip(x: f32) -> f32 {
    x.clamp(-1.0, 1.0)
}

/// Tube-ish: tanh with a bias offset (removed again at rest), so the halves clip unevenly
/// and even harmonics appear. `bias` around 0..0.5; scaled to stay within ±1. Leaves a
/// little DC on loud signals.
#[inline]
pub fn tube(x: f32, bias: f32) -> f32 {
    let b = tanh_fast(bias);
    (tanh_fast(x + bias) - b) / (1.0 + b.abs())
}

/// Diode-ish: the positive half saturates softly at 1, the negative half earlier and harder
/// at -0.7, like an asymmetric diode pair.
#[inline]
pub fn diode(x: f32) -> f32 {
    if x >= 0.0 {
        tanh_fast(x)
    } else {
        0.7 * soft_clip(x / 0.7 * 0.8)
    }
}

/// Fuzz: small signals are pushed down (a gated, sputtery feel set by `gate`, 0..1), loud
/// ones slam into a lopsided hard clip.
#[inline]
pub fn fuzz(x: f32, gate: f32) -> f32 {
    let g = 0.02 + 0.2 * gate.clamp(0.0, 1.0);
    let a = x.abs();
    let gated = x * a / (a + g);
    let y = if gated >= 0.0 {
        hard_clip(gated * 2.0)
    } else {
        -tanh_fast(-gated * 1.2) * 0.8
    };
    y.clamp(-1.0, 1.0)
}

/// Triangle wavefolder: anything past ±1 folds back down instead of clipping.
#[inline]
pub fn foldback(x: f32) -> f32 {
    // `y.rem_euclid(4.0)`, exactly (4 is a power of two), without a call to `fmodf`.
    let y = x + 1.0;
    1.0 - ((y - 4.0 * crate::math::floor(y * 0.25)) - 2.0).abs()
}

// Antiderivatives, for first-order antiderivative antialiasing (ADAA): a shaper's output is
// taken as the mean of the curve between the previous input and this one,
// `(F(x) - F(x1)) / (x - x1)`, which band-limits its edges to first order. In f64: the
// difference of two nearby antiderivative values loses too much in f32.

/// Antiderivative of [`tanh_fast`] (its rational part, then the flat ±1 past |x| = 3).
#[inline]
pub fn tanh_fast_prim(x: f64) -> f64 {
    let a = x.abs();
    if a <= 3.0 {
        // x(27 + x²)/(27 + 9x²) = x/9 + (8/3)·x/(x² + 3)
        x * x / 18.0 + 4.0 / 3.0 * (x * x + 3.0).ln()
    } else {
        // Continuous at 3: 9/18 + (4/3)·ln 12.
        0.5 + 4.0 / 3.0 * 12f64.ln() + (a - 3.0)
    }
}

/// Antiderivative of [`hard_clip`].
#[inline]
pub fn hard_clip_prim(x: f64) -> f64 {
    let a = x.abs();
    if a <= 1.0 {
        0.5 * x * x
    } else {
        a - 0.5
    }
}

/// Antiderivative of [`soft_clip`].
#[inline]
pub fn soft_clip_prim(x: f64) -> f64 {
    let a = x.abs();
    if a <= 1.0 {
        0.75 * x * x - 0.125 * x * x * x * x
    } else {
        a - 0.375
    }
}

/// Antiderivative of [`foldback`]: the triangle's integral is periodic over its period of 4.
#[inline]
pub fn foldback_prim(x: f64) -> f64 {
    let p = (x + 1.0).rem_euclid(4.0);
    if p <= 2.0 {
        0.5 * p * p - p
    } else {
        3.0 * (p - 2.0) - 0.5 * (p * p - 4.0)
    }
}

/// Antiderivative of [`tube`] in `x`.
#[inline]
pub fn tube_prim(x: f64, bias: f32) -> f64 {
    let b = tanh_fast(bias) as f64;
    (tanh_fast_prim(x + bias as f64) - b * x) / (1.0 + b.abs())
}

/// Antiderivative of [`diode`].
#[inline]
pub fn diode_prim(x: f64) -> f64 {
    if x >= 0.0 {
        tanh_fast_prim(x) - tanh_fast_prim(0.0)
    } else {
        // 0.7 * soft_clip(x * 8/7): d/dx [0.7 * (7/8) * Fs(8x/7)] = 0.7 * soft_clip(8x/7).
        0.7 * 7.0 / 8.0 * soft_clip_prim(x * 8.0 / 7.0)
    }
}

/// First-order ADAA state for one shaper: the previous input. `process` returns the mean of
/// `f` between the previous input and `x`, using `prim` (its antiderivative); near-equal
/// inputs, and the first sample after [`Adaa::reset`], fall back to `f` itself.
#[derive(Debug, Clone, Default)]
pub struct Adaa {
    prev: Option<f64>,
}

impl Adaa {
    pub fn reset(&mut self) {
        self.prev = None;
    }

    #[inline]
    pub fn process(&mut self, x: f32, f: impl Fn(f32) -> f32, prim: impl Fn(f64) -> f64) -> f32 {
        let xd = x as f64;
        let Some(x1) = self.prev.replace(xd) else {
            return f(x);
        };
        let dx = xd - x1;
        if dx.abs() < 1e-4 {
            f((0.5 * (xd + x1)) as f32)
        } else {
            ((prim(xd) - prim(x1)) / dx) as f32
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn antiderivatives_differentiate_back() {
        use super::*;
        let mut x = -8.0f64;
        while x < 8.0 {
            let h = 1e-4;
            let d = |p: &dyn Fn(f64) -> f64| (p(x + h) - p(x - h)) / (2.0 * h);
            let xs = x as f32;
            assert!(
                (d(&tanh_fast_prim) - tanh_fast(xs) as f64).abs() < 2e-3,
                "tanh {x}"
            );
            assert!(
                (d(&hard_clip_prim) - hard_clip(xs) as f64).abs() < 2e-3,
                "hard {x}"
            );
            assert!(
                (d(&soft_clip_prim) - soft_clip(xs) as f64).abs() < 2e-3,
                "soft {x}"
            );
            assert!(
                (d(&foldback_prim) - foldback(xs) as f64).abs() < 2e-3,
                "fold {x}"
            );
            assert!(
                (d(&diode_prim) - diode(xs) as f64).abs() < 2e-3,
                "diode {x}"
            );
            let tp = |x: f64| tube_prim(x, 0.5);
            assert!((d(&tp) - tube(xs, 0.5) as f64).abs() < 2e-3, "tube {x}");
            x += 0.0131;
        }
    }

    #[test]
    fn foldback_matches_rem_euclid() {
        for i in -40_000..40_000 {
            let x = i as f32 * 0.000_37 * (1.0 + (i % 7) as f32);
            let want = 1.0 - (((x + 1.0).rem_euclid(4.0)) - 2.0).abs();
            assert_eq!(super::foldback(x), want, "{x}");
        }
    }

    use super::*;

    #[test]
    fn shapers_are_bounded_and_pass_zero() {
        let shapers: [fn(f32) -> f32; 7] = [
            tanh_fast,
            soft_clip,
            hard_clip,
            |x| tube(x, 0.3),
            diode,
            |x| fuzz(x, 0.5),
            foldback,
        ];
        for f in shapers {
            assert!(f(0.0).abs() < 1e-6);
            for i in -1000..=1000 {
                let y = f(i as f32 * 0.05);
                assert!(y.is_finite() && y.abs() <= 1.0 + 1e-5, "{y}");
            }
        }
        assert!((tanh_fast(0.5) - 0.5f32.tanh()).abs() < 0.01);
        assert!((foldback(1.5) - 0.5).abs() < 1e-6);
        assert!((foldback(-0.25) + 0.25).abs() < 1e-6);
    }
}
