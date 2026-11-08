//! Exact inline versions of `f32::round`, `floor` and `fract` for per-sample code.
//!
//! Baseline x86-64 has no rounding instruction (SSE4.1 `roundss` is not in the default
//! target), so the standard methods compile to calls into a software libm routine: in an FM
//! operator or an oscillator's phase wrap that call is a large share of the cost. These give
//! the same results (up to the sign of a zero result) with a truncating conversion, which
//! every x86-64 has.

/// Above this every `f32` is a whole number.
const WHOLE: f32 = 8_388_608.0; // 2^23

/// `x.trunc()`, exact.
#[inline(always)]
pub fn trunc(x: f32) -> f32 {
    if x.abs() < WHOLE {
        x as i32 as f32
    } else {
        x
    }
}

/// `x.floor()`, exact.
#[inline(always)]
pub fn floor(x: f32) -> f32 {
    let t = trunc(x);
    if t > x {
        t - 1.0
    } else {
        t
    }
}

/// `x.round()` (halves away from zero), exact.
#[inline(always)]
pub fn round(x: f32) -> f32 {
    let t = trunc(x);
    // Exact: `x` and `t` are within 1 of each other.
    let d = x - t;
    if d >= 0.5 {
        t + 1.0
    } else if d <= -0.5 {
        t - 1.0
    } else {
        t
    }
}

/// `x.fract()` (`x - x.trunc()`, so negative for negative `x`), exact.
#[inline(always)]
pub fn fract(x: f32) -> f32 {
    x - trunc(x)
}

/// `x.rem_euclid(1.0)` for `x` in `-1.0..2.0`, as a phase wrap: `0.0..1.0`, exact.
#[inline(always)]
pub fn wrap01(x: f32) -> f32 {
    if x < 0.0 {
        x + 1.0
    } else if x >= 1.0 {
        x - 1.0
    } else {
        x
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn same(a: f32, b: f32) -> bool {
        a == b || (a.is_nan() && b.is_nan())
    }

    /// `x.round()`, except on windows-gnu, whose C runtime's `round` (as wine runs it) rounds
    /// 0.49999997 up: there, halves away from zero from `trunc`, which it gets right.
    fn reference_round(x: f32) -> f32 {
        if cfg!(all(windows, target_env = "gnu")) {
            let t = x.trunc();
            if (x - t).abs() >= 0.5 {
                t + x.signum()
            } else {
                t
            }
        } else {
            x.round()
        }
    }

    #[test]
    fn match_the_standard_methods() {
        let mut xs = vec![
            0.0f32,
            -0.0,
            0.5,
            -0.5,
            1.5,
            -1.5,
            2.5,
            0.499_999_97,
            -0.499_999_97,
            1.0 - f32::EPSILON,
            WHOLE - 0.5,
            -(WHOLE - 0.5),
            WHOLE,
            WHOLE * 3.0,
            -WHOLE * 3.0,
            1e30,
            -1e30,
            f32::MIN_POSITIVE,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NAN,
        ];
        let mut s = 0x2545_f491u32;
        for _ in 0..200_000 {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            let e = (s % 60) as i32 - 30;
            let m = (s >> 8) as f32 / (1 << 24) as f32 - 0.5;
            xs.push(m * 2f32.powi(e));
        }
        for &x in &xs {
            assert!(same(trunc(x), x.trunc()), "trunc {x}");
            assert!(same(floor(x), x.floor()), "floor {x}");
            assert!(same(round(x), reference_round(x)), "round {x}");
            assert!(same(fract(x), x.fract()), "fract {x}");
            if (-1.0..2.0).contains(&x) {
                assert!(same(wrap01(x), x.rem_euclid(1.0)), "wrap01 {x}");
            }
        }
    }
}
