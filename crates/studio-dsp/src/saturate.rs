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

#[cfg(test)]
mod tests {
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
