//! The channel strip's own stages around a track's effect chain: input trim and polarity before
//! it, stereo width and pan (by the project's pan law) after it. Real-time safe: no allocation.

use studio_core::{Bus, PanLaw};

const SQRT_2: f32 = std::f32::consts::SQRT_2;
const FRAC_PI_4: f32 = std::f32::consts::FRAC_PI_4;

fn db_to_gain(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

/// The input gain before the chain: the trim, negative when the polarity is flipped.
pub fn input_gain(bus: &Bus) -> f32 {
    let g = if bus.trim_db == 0.0 {
        1.0
    } else {
        db_to_gain(bus.trim_db)
    };
    if bus.phase_invert {
        -g
    } else {
        g
    }
}

/// Applies the input stage (trim and polarity) in place.
pub fn apply_input(bus: &Bus, left: &mut [f32], right: &mut [f32]) {
    let g = input_gain(bus);
    if g == 1.0 {
        return;
    }
    left.iter_mut().for_each(|s| *s *= g);
    right.iter_mut().for_each(|s| *s *= g);
}

/// Scales the side signal by `width` (0 mono, 1 as is, 2 twice as wide), in place.
pub fn apply_width(width: f32, left: &mut [f32], right: &mut [f32]) {
    if width == 1.0 || !width.is_finite() {
        return;
    }
    let w = width.clamp(0.0, 2.0);
    for (l, r) in left.iter_mut().zip(right.iter_mut()) {
        let m = 0.5 * (*l + *r);
        let s = 0.5 * (*l - *r) * w;
        *l = m + s;
        *r = m - s;
    }
}

/// Left and right gains of a pan knob at `pan` (-1..1) under `law`, times `gain`.
pub fn pan_law_gains(law: PanLaw, pan: f32, gain: f32) -> (f32, f32) {
    let pan = if pan.is_finite() {
        pan.clamp(-1.0, 1.0)
    } else {
        0.0
    };
    // 0 hard left, 1 hard right.
    let x = 0.5 * (pan + 1.0);
    let a = x * 2.0 * FRAC_PI_4;
    let (l, r) = match law {
        PanLaw::Compensated => (a.cos() * SQRT_2, a.sin() * SQRT_2),
        PanLaw::Minus3 => (a.cos(), a.sin()),
        PanLaw::Minus4_5 => ((a.cos() * (1.0 - x)).sqrt(), (a.sin() * x).sqrt()),
        PanLaw::Minus6 => (1.0 - x, x),
        PanLaw::Balance => ((1.0 - pan).min(1.0), (1.0 + pan).min(1.0)),
    };
    (l * gain, r * gain)
}

/// The output stage: width, then pan and the fader `gain`, in place.
pub fn apply_output(law: PanLaw, bus: &Bus, gain: f32, left: &mut [f32], right: &mut [f32]) {
    apply_width(bus.width, left, right);
    let (gl, gr) = pan_law_gains(law, bus.pan, gain);
    left.iter_mut().for_each(|s| *s *= gl);
    right.iter_mut().for_each(|s| *s *= gr);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db(g: f32) -> f32 {
        20.0 * g.log10()
    }

    #[test]
    fn the_centre_sits_where_each_law_says() {
        let centre = |law| db(pan_law_gains(law, 0.0, 1.0).0);
        assert!(centre(PanLaw::Compensated).abs() < 0.01);
        assert!((centre(PanLaw::Minus3) + 3.01).abs() < 0.02);
        assert!((centre(PanLaw::Minus4_5) + 4.52).abs() < 0.05);
        assert!((centre(PanLaw::Minus6) + 6.02).abs() < 0.02);
        assert!(centre(PanLaw::Balance).abs() < 0.01);
    }

    #[test]
    fn hard_pans_silence_the_other_side() {
        for law in [
            PanLaw::Compensated,
            PanLaw::Minus3,
            PanLaw::Minus4_5,
            PanLaw::Minus6,
            PanLaw::Balance,
        ] {
            let (l, r) = pan_law_gains(law, 1.0, 1.0);
            assert!(l.abs() < 1e-3, "{law:?} left {l}");
            assert!(r > 0.99, "{law:?} right {r}");
            let (l, r) = pan_law_gains(law, -1.0, 1.0);
            assert!(r.abs() < 1e-3 && l > 0.99, "{law:?}");
        }
    }

    #[test]
    fn the_default_law_matches_the_old_pan() {
        for pan in [-1.0, -0.4, 0.0, 0.3, 1.0] {
            let (l, r) = pan_law_gains(PanLaw::Compensated, pan, 0.5);
            // The constant-power pan the mixer always had.
            let a = (pan + 1.0) * FRAC_PI_4;
            let (ol, or) = (a.cos() * 0.5 * SQRT_2, a.sin() * 0.5 * SQRT_2);
            assert!((l - ol).abs() < 1e-6 && (r - or).abs() < 1e-6);
        }
    }

    #[test]
    fn width_zero_is_mono_and_two_doubles_the_side() {
        let (mut l, mut r) = (vec![1.0, 0.5], vec![0.0, 0.5]);
        apply_width(0.0, &mut l, &mut r);
        assert_eq!(l, r);
        let (mut l, mut r) = (vec![1.0], vec![0.0]);
        apply_width(2.0, &mut l, &mut r);
        assert!((l[0] - 1.5).abs() < 1e-6 && (r[0] + 0.5).abs() < 1e-6);
    }

    #[test]
    fn trim_and_polarity_scale_the_input() {
        let bus = Bus {
            trim_db: -6.0,
            phase_invert: true,
            ..Bus::default()
        };
        let (mut l, mut r) = (vec![1.0], vec![-1.0]);
        apply_input(&bus, &mut l, &mut r);
        assert!((l[0] + 0.501).abs() < 1e-3 && (r[0] - 0.501).abs() < 1e-3);
        assert_eq!(input_gain(&Bus::default()), 1.0);
    }
}
