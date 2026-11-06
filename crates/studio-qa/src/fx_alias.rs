//! Aliasing of the nonlinear effects: a high sine through each one, at its defaults and driven
//! hard. Harmonics a nonlinearity makes above Nyquist fold back between the sine's harmonics;
//! rendering at 48 and 192 kHz and differencing the off-grid power isolates them, as for the
//! instruments.

use crate::measure::*;
use crate::render::*;

/// The test tone: high enough that its harmonics from the 4th up fold back, between the
/// harmonics so the fold-backs land off the grid.
pub const TONE_HZ: f32 = 3_517.0;

/// Parameters turned up for the driven measurement, to 3/4 of their range.
pub const DRIVE_IDS: &[&str] = &[
    "drive",
    "input",
    "gain",
    "saturation",
    "amount",
    "heat",
    "push",
    "pre_gain",
];

fn off_grid(kind: &str, sr: f32, driven: bool) -> f32 {
    let mut fx = effect(kind, sr);
    let info = fx.info();
    if driven {
        for p in info.params.iter().filter(|p| DRIVE_IDS.contains(&p.id)) {
            if crate::checks::is_continuous(p) {
                fx.set_param(p.id, p.min + 0.75 * (p.max - p.min));
            }
        }
    }
    let n = (16_384.0 * sr / 48_000.0) as usize;
    let lead = (0.1 * sr) as usize;
    let input = sine(TONE_HZ, 0.5, lead + n, sr);
    let out = process_effect(fx.as_mut(), &input, 256, |_, _| {});
    let x = &out.l[lead..];
    if rms(x) < 1e-5 {
        return f32::NAN;
    }
    // A pure sine has no f0/2 grid line; that only widens what counts as harmonic.
    off_grid_db(x, sr, TONE_HZ)
}

/// (aliasing at defaults, aliasing driven), dB re harmonics; -120 when none.
pub fn effect_aliasing(kind: &str) -> (f32, f32) {
    let a = crate::checks::aliasing(
        off_grid(kind, 48_000.0, false),
        off_grid(kind, 192_000.0, false),
    );
    let b = crate::checks::aliasing(
        off_grid(kind, 48_000.0, true),
        off_grid(kind, 192_000.0, true),
    );
    (a, b)
}

/// Effect categories with nonlinear stages that should not alias. (Modulation effects are left
/// out: ring modulators and frequency shifters move a tone off its harmonic grid on purpose, and
/// BBD and vibrato pitch modulation smear it.)
pub const NONLINEAR: &[&str] = &[
    "Distortion",
    "Saturation",
    "Dynamics",
    "Mastering",
    "Channel",
    "Enhancer",
    "Filter",
    "Lo-fi",
];
