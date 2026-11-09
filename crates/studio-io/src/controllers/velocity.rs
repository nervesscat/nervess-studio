//! Velocity curves: how hard a key or pad must be hit for how loud a note. Keyboards differ
//! (and players do), so each controller can have its own.

use serde::{Deserialize, Serialize};

/// A velocity curve.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VelocityCurve {
    /// As played.
    #[default]
    Linear,
    /// Light playing comes out louder (a stiff keyboard).
    Soft,
    /// It takes more force to play loud (a light keyboard).
    Hard,
    /// Every note at this velocity (1-127): organ-style playing, or pads for programming.
    Fixed(u8),
}

impl VelocityCurve {
    /// The velocity (1-127) a note played at `v` (1-127) gets.
    pub fn apply(self, v: u8) -> u8 {
        let v = v.clamp(1, 127);
        let shaped = |exp: f32| {
            let t = v as f32 / 127.0;
            (t.powf(exp) * 127.0).round().clamp(1.0, 127.0) as u8
        };
        match self {
            Self::Linear => v,
            Self::Soft => shaped(0.6),
            Self::Hard => shaped(1.7),
            Self::Fixed(f) => f.clamp(1, 127),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curves_keep_the_ends_and_bend_the_middle() {
        for c in [
            VelocityCurve::Linear,
            VelocityCurve::Soft,
            VelocityCurve::Hard,
        ] {
            assert_eq!(c.apply(127), 127);
            assert!(c.apply(1) >= 1);
            // Monotonic: harder is never quieter.
            assert!((1..127).all(|v| c.apply(v) <= c.apply(v + 1)), "{c:?}");
        }
        assert!(VelocityCurve::Soft.apply(64) > 64);
        assert!(VelocityCurve::Hard.apply(64) < 64);
        assert_eq!(VelocityCurve::Fixed(100).apply(3), 100);
        assert_eq!(VelocityCurve::Fixed(0).apply(3), 1);
        let json = serde_json::to_string(&VelocityCurve::Fixed(90)).unwrap();
        assert_eq!(json, r#"{"fixed":90}"#);
        assert_eq!(
            serde_json::from_str::<VelocityCurve>(r#""soft""#).unwrap(),
            VelocityCurve::Soft
        );
    }
}
