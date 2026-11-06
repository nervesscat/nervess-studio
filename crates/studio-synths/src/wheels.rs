//! Pitch-bend and mod-wheel state shared by the instruments that respond to the wheels: the
//! bend range, a smoothed bend (so wheel jumps do not click) and a sine vibrato whose depth the
//! mod wheel sets. Ticked at the instrument's control rate; never allocates.

use studio_device::{ParamInfo, Unit};
use studio_dsp::{Lfo, LfoShape};

/// Semitones a full wheel throw bends, either way.
pub const BEND_RANGE: ParamInfo =
    ParamInfo::new("bend_range", "Bend Range", 0.0, 24.0, 2.0, Unit::Semitones).group("Wheels");
/// Vibrato depth (semitones, peak) at full mod wheel.
pub const WHEEL_VIB: ParamInfo =
    ParamInfo::new("wheel_vib", "Wheel Vibrato", 0.0, 2.0, 0.5, Unit::Semitones).group("Wheels");

/// Vibrato rate of the mod wheel.
const VIB_HZ: f32 = 5.5;
/// Bend smoothing time constant.
const BEND_TAU: f32 = 0.005;
/// Mod-wheel smoothing time constant.
const WHEEL_TAU: f32 = 0.01;

pub struct Wheels {
    range: f32,
    vib_depth: f32,
    bend_target: f32,
    bend: f32,
    wheel_target: f32,
    wheel: f32,
    bend_coeff: f32,
    wheel_coeff: f32,
    vib: Lfo,
}

impl Wheels {
    /// `tick_rate`: how many times per second [`Wheels::tick`] is called (the sample rate over
    /// the instrument's control period).
    pub fn new(tick_rate: f32) -> Self {
        let coeff = |tau: f32| 1.0 - (-1.0 / (tau * tick_rate)).exp();
        let mut vib = Lfo::new(LfoShape::Sine);
        vib.set_rate(VIB_HZ, tick_rate);
        Self {
            range: BEND_RANGE.default,
            vib_depth: WHEEL_VIB.default,
            bend_target: 0.0,
            bend: 0.0,
            wheel_target: 0.0,
            wheel: 0.0,
            bend_coeff: coeff(BEND_TAU),
            wheel_coeff: coeff(WHEEL_TAU),
            vib,
        }
    }

    /// Handles `bend_range` / `wheel_vib`; returns false for any other id.
    pub fn set_param(&mut self, id: &str, value: f32) -> bool {
        match id {
            "bend_range" => self.range = value.clamp(0.0, 24.0),
            "wheel_vib" => self.vib_depth = value.clamp(0.0, 2.0),
            _ => return false,
        }
        true
    }

    pub fn set_bend(&mut self, bend: f32) {
        if bend.is_finite() {
            self.bend_target = bend.clamp(-1.0, 1.0);
        }
    }

    pub fn set_wheel(&mut self, amount: f32) {
        if amount.is_finite() {
            self.wheel_target = amount.clamp(0.0, 1.0);
        }
    }

    /// The smoothed mod-wheel position, 0..1 (as of the last tick).
    pub fn wheel(&self) -> f32 {
        self.wheel
    }

    /// Jumps the smoothed bend and wheel to their targets: for an instrument that skips ticking
    /// while silent, so its next note starts at the current wheel positions.
    pub fn settle(&mut self) {
        self.bend = self.bend_target;
        self.wheel = self.wheel_target;
    }

    /// Advances one control period; returns the pitch offset in semitones (bend + vibrato) to
    /// add to every sounding note.
    pub fn tick(&mut self) -> f32 {
        self.bend += (self.bend_target - self.bend) * self.bend_coeff;
        self.wheel += (self.wheel_target - self.wheel) * self.wheel_coeff;
        let vib = self.vib.next();
        self.bend * self.range + vib * self.wheel * self.vib_depth
    }
}

#[cfg(test)]
pub(crate) mod test_util {
    /// Estimated fundamental (Hz) of `x` by autocorrelation, searching 40..2000 Hz.
    pub fn pitch(x: &[f32], sr: f32) -> f32 {
        let (lo, hi) = ((sr / 2000.0) as usize, (sr / 40.0) as usize);
        let corr = |lag: usize| -> f32 {
            x[..x.len() - lag]
                .iter()
                .zip(&x[lag..])
                .map(|(a, b)| a * b)
                .sum()
        };
        let c: Vec<f32> = (0..=hi).map(corr).collect();
        // The first lag past the first dip whose correlation is near the overall best.
        let best = c[lo..=hi].iter().cloned().fold(f32::MIN, f32::max);
        let mut lag = lo;
        while lag < hi && c[lag] > 0.0 {
            lag += 1;
        }
        while lag < hi && c[lag] < 0.9 * best {
            lag += 1;
        }
        while lag < hi && c[lag + 1] > c[lag] {
            lag += 1;
        }
        // Parabolic interpolation around the peak.
        let (a, b, cc) = (c[lag - 1], c[lag], c[lag + 1]);
        let d = a - 2.0 * b + cc;
        let off = if d.abs() > 1e-12 {
            0.5 * (a - cc) / d
        } else {
            0.0
        };
        sr / (lag as f32 + off)
    }

    pub fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0f32, |m, v| m.max(v.abs()))
    }

    /// Renders `n` samples (left channel) from `s`.
    pub fn render(s: &mut dyn studio_device::Instrument, n: usize) -> Vec<f32> {
        let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
        s.render(&mut l, &mut r);
        l
    }

    /// Shared wheel test: bend +1 at range 2 raises the pitch ~2 semitones; full mod wheel
    /// stays finite and bounded.
    pub fn check_wheels(s: &mut dyn studio_device::Instrument, pitch_note: u8, max_peak: f32) {
        let sr = 48_000.0;
        s.note_on(pitch_note, 1.0);
        render(s, 4_800);
        let before = pitch(&render(s, 9_600), sr);
        s.pitch_bend(1.0);
        render(s, 2_400);
        let after = pitch(&render(s, 9_600), sr);
        let semis = 12.0 * (after / before).log2();
        assert!(
            (semis - 2.0).abs() < 0.25,
            "bend {before} -> {after} Hz = {semis} st"
        );
        s.pitch_bend(0.0);
        s.mod_wheel(1.0);
        let out = render(s, 12_000);
        assert!(out.iter().all(|x| x.is_finite()));
        let p = peak(&out);
        assert!(p > 0.01 && p < max_peak, "wheel peak {p}");
        // Bend survives all_notes_off and applies to the next note.
        s.mod_wheel(0.0);
        s.pitch_bend(-1.0);
        s.all_notes_off();
        render(s, 24_000);
        s.note_on(pitch_note, 1.0);
        render(s, 4_800);
        let low = pitch(&render(s, 9_600), sr);
        let semis = 12.0 * (low / before).log2();
        assert!(
            (semis + 2.0).abs() < 0.25,
            "bend down on new note: {semis} st"
        );
    }
}
