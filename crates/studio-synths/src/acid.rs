//! TB-303-style acid bass: one VCO (saw or square), a resonant four-pole low-pass tapped
//! between its third and fourth pole for the 303's rubbery ~18 dB slope, envelope mod with a
//! decay, Accent (hard notes open the filter, play louder and, struck in a row, push an
//! accent sweep that builds up), Slide (a key played while the last is still held glides to
//! it without retriggering), an overdrive after the filter, and a last-note stack.

use crate::wheels::{self, Wheels};
use studio_device::{
    db_to_gain, midi_to_hz, DeviceInfo, DeviceRole, Instrument, ParamInfo, Preset, Unit,
};
use studio_dsp::{Glide, OnePole, Oversampler, Vco, BLEP_LATENCY};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "synth.acid",
    name: "Acid",
    role: DeviceRole::Instrument,
    category: "Analog",
    description: "TB-303-style acid bass: saw or square VCO, squelchy resonant low-pass, env \
                  mod and decay, accent with a building accent sweep, slide, overdrive. Play \
                  hard (velocity over the threshold) for accents, overlap notes to slide.",
    params: &[
        ParamInfo::choice("wave", "Waveform", &["Saw", "Square"], 0).group("VCO"),
        ParamInfo::new("tune", "Tuning", -12.0, 12.0, 0.0, Unit::Semitones).group("VCO"),
        ParamInfo::new("cutoff", "Cutoff", 40.0, 6_000.0, 500.0, Unit::Hz).group("Filter"),
        ParamInfo::new("resonance", "Resonance", 0.0, 1.0, 0.7, Unit::Normal).group("Filter"),
        ParamInfo::new("env_mod", "Env Mod", 0.0, 1.0, 0.5, Unit::Normal).group("Filter"),
        ParamInfo::new("decay", "Decay", 0.05, 3.0, 0.4, Unit::Seconds).group("Filter"),
        ParamInfo::new("accent", "Accent", 0.0, 1.0, 0.6, Unit::Normal).group("Accent"),
        ParamInfo::new(
            "accent_threshold",
            "Accent Velocity",
            0.5,
            1.0,
            0.85,
            Unit::Normal,
        )
        .group("Accent"),
        ParamInfo::new("slide_time", "Slide Time", 0.01, 0.5, 0.06, Unit::Seconds).group("Slide"),
        ParamInfo::new("slide", "Slide", 0.0, 1.0, 1.0, Unit::Toggle).group("Slide"),
        ParamInfo::new("amp_decay", "Amp Decay", 0.1, 5.0, 1.2, Unit::Seconds).group("Amp"),
        ParamInfo::new("release", "Release", 0.005, 0.5, 0.012, Unit::Seconds).group("Amp"),
        ParamInfo::new("drive", "Drive", 0.0, 1.0, 0.0, Unit::Normal).group("Amp"),
        ParamInfo::new("vel_sens", "Velocity", 0.0, 1.0, 0.0, Unit::Normal).group("Amp"),
        ParamInfo::new("gain", "Gain", -48.0, 12.0, 0.0, Unit::Db),
        wheels::BEND_RANGE,
        wheels::WHEEL_VIB,
    ],
};

/// Samples per control period.
/// Room for the VCA delay ([`BLEP_LATENCY`] plus the 2x oversampler's latency).
const VCA_DELAY_MAX: usize = 32;
const CONTROL: usize = 8;
const STACK: usize = 16;
const OUT: f32 = 0.5;
/// Octaves the filter envelope sweeps at full env mod.
const ENV_OCT: f32 = 5.0;
/// Octaves an accent adds at full accent, and how much the sweep can build on top of it.
const ACCENT_OCT: f32 = 1.5;
const SWEEP_OCT: f32 = 1.2;

#[inline]
fn soft_clip(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    x * (27.0 + x * x) / (27.0 + 9.0 * x * x)
}

/// Four zero-delay one-pole stages with resolved global feedback (the IR3109 recipe of
/// `studio_dsp::OtaLowpass`), tapped between the third and fourth pole.
#[derive(Clone)]
struct AcidFilter {
    s: [f32; 4],
    big_g: f32,
    k: f32,
}

impl AcidFilter {
    fn new() -> Self {
        Self {
            s: [0.0; 4],
            big_g: 0.1,
            k: 0.0,
        }
    }

    fn set(&mut self, cutoff: f32, resonance: f32, sr: f32) {
        let fc = cutoff.clamp(20.0, sr * 0.45);
        let g = (std::f32::consts::PI * fc / sr).tan();
        self.big_g = g / (1.0 + g);
        self.k = 4.0 * resonance.clamp(0.0, 1.0);
    }

    fn reset(&mut self) {
        self.s = [0.0; 4];
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let g = self.big_g;
        let h = 1.0 - g;
        let sum = h * (g * g * g * self.s[0] + g * g * self.s[1] + g * self.s[2] + self.s[3]);
        let g4 = g * g * g * g;
        let y4 = (g4 * x + sum) / (1.0 + self.k * g4);
        let mut u = soft_clip(x - self.k * y4);
        let mut taps = [0.0; 4];
        for (s, t) in self.s.iter_mut().zip(taps.iter_mut()) {
            let v = (u - *s) * g;
            let y = v + *s;
            *s = y + v;
            u = y;
            *t = y;
        }
        // A blend of the 3- and 4-pole outputs: steeper than 12 dB, rounder than 24.
        (0.35 * taps[2] + 0.65 * taps[3]) * (1.0 + 0.6 * self.k)
    }
}

pub struct Acid {
    sr: f32,
    vco: Vco,
    filter: AcidFilter,
    /// The filter (its loop saturates) and the overdrive run 2x oversampled, so the harmonics
    /// they add above Nyquist do not fold back.
    os: Oversampler,
    /// The VCA gain, delayed by the VCO's and the oversampler's latency so the envelope meets
    /// the sound it was meant for.
    vca_delay: [f32; VCA_DELAY_MAX],
    vca_pos: usize,
    /// DC-blocking high-pass after the drive, as the 303's output coupling.
    dc: OnePole,
    glide: Glide,
    wheels: Wheels,

    gate: bool,
    attacking: bool,
    /// Amp and filter envelope levels, and the accent sweep capacitor.
    amp: f32,
    fenv: f32,
    sweep: f32,
    accented: bool,
    velocity: f32,

    square: bool,
    tune: f32,
    cutoff: f32,
    resonance: f32,
    env_mod: f32,
    decay_coef: f32,
    accent_decay_coef: f32,
    accent: f32,
    accent_threshold: f32,
    slide: bool,
    slide_time: f32,
    amp_decay_coef: f32,
    release_coef: f32,
    attack_step: f32,
    drive: f32,
    vel_sens: f32,
    gain: f32,

    stack: [u8; STACK],
    held: usize,
}

fn coef(seconds: f32, rate: f32) -> f32 {
    (-9.21 / (seconds.max(0.001) * rate)).exp()
}

impl Acid {
    pub fn new(sample_rate: f32) -> Self {
        let control_rate = sample_rate / CONTROL as f32;
        let mut s = Self {
            sr: sample_rate,
            vco: Vco::default(),
            filter: AcidFilter::new(),
            os: Oversampler::new(2),
            vca_delay: [0.0; VCA_DELAY_MAX],
            vca_pos: 0,
            dc: OnePole::new(25.0, sample_rate),
            glide: Glide::new(36.0),
            wheels: Wheels::new(control_rate),
            gate: false,
            attacking: false,
            amp: 0.0,
            fenv: 0.0,
            sweep: 0.0,
            accented: false,
            velocity: 1.0,
            square: false,
            tune: 0.0,
            cutoff: 500.0,
            resonance: 0.7,
            env_mod: 0.5,
            decay_coef: 0.0,
            // Accented notes use the shortest filter decay, as on the 303.
            accent_decay_coef: coef(0.2, control_rate),
            accent: 0.6,
            accent_threshold: 0.85,
            slide: true,
            slide_time: 0.06,
            amp_decay_coef: 0.0,
            release_coef: 0.0,
            attack_step: 1.0 / (0.003 * sample_rate),
            drive: 0.0,
            vel_sens: 0.0,
            gain: 1.0,
            stack: [0; STACK],
            held: 0,
        };
        for p in INFO.params {
            s.set_param(p.id, p.default);
        }
        s
    }

    fn trigger(&mut self, pitch: u8, velocity: f32) {
        self.velocity = velocity.clamp(0.0, 1.0);
        let accented = velocity >= self.accent_threshold;
        self.accented = accented;
        if accented {
            // The sweep capacitor charges with each accent; back-to-back accents climb.
            self.sweep = (self.sweep + 0.5 * self.accent).min(1.0);
        }
        if !self.gate && self.amp < 1e-3 {
            self.filter.reset();
            self.os.reset();
        }
        self.glide.jump(pitch as f32);
        self.fenv = 1.0;
        self.gate = true;
        self.attacking = true;
    }

    fn remove(&mut self, pitch: u8) {
        if let Some(i) = self.stack[..self.held].iter().position(|&p| p == pitch) {
            self.stack.copy_within(i + 1..self.held, i);
            self.held -= 1;
        }
    }
}

impl Instrument for Acid {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }

    fn set_param(&mut self, id: &str, value: f32) {
        let control_rate = self.sr / CONTROL as f32;
        match id {
            "wave" => self.square = value >= 0.5,
            "tune" => self.tune = value.clamp(-12.0, 12.0),
            "cutoff" => self.cutoff = value.clamp(40.0, 6_000.0),
            "resonance" => self.resonance = value.clamp(0.0, 1.0),
            "env_mod" => self.env_mod = value.clamp(0.0, 1.0),
            "decay" => self.decay_coef = coef(value.clamp(0.05, 3.0), control_rate),
            "accent" => self.accent = value.clamp(0.0, 1.0),
            "accent_threshold" => self.accent_threshold = value.clamp(0.5, 1.0),
            "slide" => self.slide = value >= 0.5,
            "slide_time" => {
                self.slide_time = value.clamp(0.01, 0.5);
                self.glide.set_time(self.slide_time, control_rate);
            }
            "amp_decay" => self.amp_decay_coef = coef(value.clamp(0.1, 5.0), self.sr),
            "release" => self.release_coef = coef(value.clamp(0.005, 0.5), self.sr),
            "drive" => self.drive = value.clamp(0.0, 1.0),
            "vel_sens" => self.vel_sens = value.clamp(0.0, 1.0),
            "gain" => self.gain = db_to_gain(value),
            _ => {
                self.wheels.set_param(id, value);
            }
        }
    }

    fn note_on(&mut self, pitch: u8, velocity: f32) {
        let sliding = self.slide && self.held > 0 && self.gate;
        self.remove(pitch);
        if self.held == STACK {
            self.stack.copy_within(1.., 0);
            self.held -= 1;
        }
        self.stack[self.held] = pitch;
        self.held += 1;
        if sliding {
            // Slide: glide to the new key; the envelopes carry on untouched.
            self.glide.set_target(pitch as f32);
        } else {
            self.trigger(pitch, velocity);
        }
    }

    fn note_off(&mut self, pitch: u8) {
        let top = self.held > 0 && self.stack[self.held - 1] == pitch;
        self.remove(pitch);
        if !top {
            return;
        }
        if self.held > 0 && self.slide {
            self.glide.set_target(self.stack[self.held - 1] as f32);
        } else {
            self.gate = false;
        }
    }

    fn all_notes_off(&mut self) {
        self.held = 0;
        self.gate = false;
    }

    fn pitch_bend(&mut self, bend: f32) {
        self.wheels.set_bend(bend);
    }

    fn mod_wheel(&mut self, amount: f32) {
        self.wheels.set_wheel(amount);
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let sr = self.sr;
        let n = left.len().min(right.len());
        let drive = 1.0 + self.drive * 6.0;
        let makeup = 1.0 / (1.0 + self.drive * 2.0);
        let mut start = 0;
        while start < n {
            let len = (n - start).min(CONTROL);
            let bend = self.wheels.tick();
            let pitch = self.glide.next() + bend + self.tune;
            if self.gate || self.amp > 1e-5 {
                self.vco.set_freq(midi_to_hz(pitch), sr);
            }
            // The filter envelope decays even while the key is held, like the 303's MEG.
            self.fenv *= if self.accented {
                self.accent_decay_coef
            } else {
                self.decay_coef
            };
            // The sweep capacitor leaks away between accents.
            self.sweep *= 0.9995;
            let accent = if self.accented { self.accent } else { 0.0 };
            let oct = self.fenv * self.env_mod * ENV_OCT
                + accent * self.fenv * ACCENT_OCT
                + self.sweep * accent * SWEEP_OCT
                + (pitch - 36.0) / 48.0;
            let res = (self.resonance * (0.92 + 0.06 * accent)).min(0.98);
            // At the oversampled rate, with the cutoff still capped as at the base rate.
            let fc = (self.cutoff * oct.clamp(-8.0, 8.0).exp2()).min(sr * 0.45);
            self.filter.set(fc, res, 2.0 * sr);
            let vel = 1.0 - self.vel_sens * (1.0 - self.velocity);
            let level = OUT * self.gain * vel * (1.0 + accent * 0.6) * makeup;
            if !self.gate && self.amp < 1e-5 {
                self.amp = 0.0;
                start += len;
                continue;
            }
            for i in start..start + len {
                if self.gate {
                    // A fast attack, then a long decay while held.
                    if self.attacking {
                        self.amp += self.attack_step;
                        if self.amp >= 1.0 {
                            self.amp = 1.0;
                            self.attacking = false;
                        }
                    }
                } else {
                    self.amp *= self.release_coef;
                }
                let o = self.vco.next();
                let w = if self.square { o.pulse } else { o.saw };
                let filter = &mut self.filter;
                let d = self
                    .os
                    .process(w * 0.5, |x| soft_clip(filter.process(x) * drive));
                // The gain from `latency` samples ago, in time with `d`.
                let latency = (BLEP_LATENCY + self.os.latency()).min(VCA_DELAY_MAX);
                self.vca_delay[self.vca_pos] = self.amp;
                self.vca_pos = (self.vca_pos + 1) % latency;
                let s = self.dc.highpass(d) * self.vca_delay[self.vca_pos] * level;
                left[i] += s;
                right[i] += s;
            }
            if self.gate && !self.attacking {
                // Amp decay at control rate so held notes fade slowly, as on the 303.
                self.amp *= self.amp_decay_coef.powi(len as i32);
            }
            start += len;
        }
    }
}

static PRESETS: &[Preset] = &[
    Preset {
        name: "Classic Acid",
        tags: &["acid", "bass", "303", "squelch", "classic"],
        params: &[],
    },
    Preset {
        name: "Squelch Line",
        tags: &["acid", "squelch", "resonant", "303"],
        params: &[
            ("cutoff", 300.0),
            ("resonance", 0.88),
            ("env_mod", 0.75),
            ("decay", 0.3),
            ("accent", 0.8),
        ],
    },
    Preset {
        name: "Rubber Bass",
        tags: &["bass", "rubber", "round", "deep"],
        params: &[
            ("cutoff", 220.0),
            ("resonance", 0.45),
            ("env_mod", 0.4),
            ("decay", 0.5),
            ("accent", 0.4),
        ],
    },
    Preset {
        name: "Distorted Acid",
        tags: &["acid", "distorted", "aggressive", "techno"],
        params: &[
            ("cutoff", 400.0),
            ("resonance", 0.85),
            ("env_mod", 0.65),
            ("decay", 0.35),
            ("drive", 0.8),
            ("accent", 0.7),
        ],
    },
    Preset {
        name: "Square Acid",
        tags: &["acid", "square", "hollow", "303"],
        params: &[
            ("wave", 1.0),
            ("cutoff", 450.0),
            ("resonance", 0.75),
            ("env_mod", 0.55),
            ("decay", 0.4),
        ],
    },
    Preset {
        name: "Deep Sub Line",
        tags: &["bass", "sub", "dark", "minimal"],
        params: &[
            ("cutoff", 120.0),
            ("resonance", 0.3),
            ("env_mod", 0.25),
            ("decay", 0.6),
            ("accent", 0.3),
            ("tune", -12.0),
        ],
    },
    Preset {
        name: "Screaming Sweep",
        tags: &["acid", "lead", "screaming", "resonant"],
        params: &[
            ("cutoff", 800.0),
            ("resonance", 0.95),
            ("env_mod", 0.9),
            ("decay", 1.2),
            ("drive", 0.5),
            ("tune", 12.0),
            ("accent", 1.0),
        ],
    },
    Preset {
        name: "Short Pluck",
        tags: &["pluck", "bass", "percussive", "tight"],
        params: &[
            ("cutoff", 350.0),
            ("resonance", 0.6),
            ("env_mod", 0.7),
            ("decay", 0.12),
            ("amp_decay", 0.3),
            ("slide", 0.0),
        ],
    },
    Preset {
        name: "Long Slide",
        tags: &["acid", "slide", "portamento", "hypnotic"],
        params: &[
            ("cutoff", 380.0),
            ("resonance", 0.8),
            ("env_mod", 0.5),
            ("decay", 0.5),
            ("slide_time", 0.2),
        ],
    },
    Preset {
        name: "Velocity Acid",
        tags: &["acid", "dynamic", "velocity", "303"],
        params: &[
            ("vel_sens", 0.5),
            ("accent_threshold", 0.7),
            ("accent", 0.9),
            ("cutoff", 350.0),
            ("resonance", 0.8),
        ],
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0f32, |m, v| m.max(v.abs()))
    }

    fn render(s: &mut Acid, n: usize) -> Vec<f32> {
        let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
        s.render(&mut l, &mut r);
        l
    }

    fn brightness(x: &[f32]) -> f32 {
        let e: f32 = x.iter().map(|v| v * v).sum();
        let d: f32 = x.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum();
        d / e.max(1e-12)
    }

    #[test]
    fn a_note_makes_sound_and_release_ends_it() {
        let mut s = Acid::new(48_000.0);
        s.note_on(36, 0.7);
        let l = render(&mut s, 9_600);
        assert!(l.iter().all(|x| x.is_finite()));
        let p = peak(&l);
        assert!(p > 0.05 && p < 0.9, "peak {p}");
        s.note_off(36);
        render(&mut s, 4_800);
        assert!(peak(&render(&mut s, 4_800)) < 1e-3);
    }

    #[test]
    fn held_notes_decay_slowly() {
        let mut s = Acid::new(48_000.0);
        s.set_param("amp_decay", 0.5);
        s.note_on(36, 0.7);
        let early = peak(&render(&mut s, 4_800));
        render(&mut s, 24_000);
        let late = peak(&render(&mut s, 4_800));
        assert!(late < 0.5 * early, "{early} -> {late}");
    }

    #[test]
    fn accent_is_louder_and_brighter() {
        let play = |vel: f32| {
            let mut s = Acid::new(48_000.0);
            s.note_on(36, vel);
            render(&mut s, 4_800)
        };
        let (plain, acc) = (play(0.7), play(1.0));
        assert!(peak(&acc) > 1.2 * peak(&plain));
        assert!(brightness(&acc[..2_400]) > brightness(&plain[..2_400]));
    }

    #[test]
    fn accents_in_a_row_build_the_sweep() {
        let mut s = Acid::new(48_000.0);
        let mut sweeps = Vec::new();
        for _ in 0..3 {
            s.note_on(36, 1.0);
            render(&mut s, 2_400);
            s.note_off(36);
            render(&mut s, 2_400);
            sweeps.push(s.sweep);
        }
        assert!(sweeps[2] > sweeps[0], "{sweeps:?}");
    }

    #[test]
    fn overlapping_notes_slide_without_retriggering() {
        let mut s = Acid::new(48_000.0);
        s.note_on(36, 0.7);
        render(&mut s, 4_800);
        let fenv = s.fenv;
        s.note_on(48, 0.7);
        assert_eq!(s.glide.target(), 48.0);
        assert!(s.fenv <= fenv, "no retrigger on a slide");
        s.note_off(36);
        s.note_off(48);
        assert!(!s.gate);
        // With slide off the same overlap retriggers.
        s.set_param("slide", 0.0);
        s.note_on(36, 0.7);
        render(&mut s, 4_800);
        s.note_on(48, 0.7);
        assert_eq!(s.fenv, 1.0);
    }

    #[test]
    fn full_resonance_and_drive_stay_finite() {
        let mut s = Acid::new(48_000.0);
        for (id, v) in [
            ("resonance", 1.0),
            ("drive", 1.0),
            ("env_mod", 1.0),
            ("accent", 1.0),
        ] {
            s.set_param(id, v);
        }
        for p in [24, 36, 60, 84] {
            s.note_on(p, 1.0);
            let l = render(&mut s, 12_000);
            assert!(l.iter().all(|x| x.is_finite()));
            assert!(peak(&l) < 1.5);
            s.note_off(p);
        }
    }

    #[test]
    fn renders_are_reproducible_and_identical_across_block_sizes() {
        let play = |block: usize| {
            let mut s = Acid::new(48_000.0);
            let mut out = Vec::new();
            let (mut l, mut r) = (vec![0.0; block], vec![0.0; block]);
            for (k, p) in [36u8, 39, 43, 36].iter().enumerate() {
                s.note_on(*p, if k % 2 == 0 { 1.0 } else { 0.6 });
                for _ in 0..(4_800 / block) {
                    l.fill(0.0);
                    r.fill(0.0);
                    s.render(&mut l, &mut r);
                    out.extend_from_slice(&l);
                }
                s.note_off(*p);
            }
            out
        };
        let a = play(480);
        assert_eq!(a, play(480));
        assert_eq!(a, play(48));
    }

    #[test]
    fn wheels_bend_the_pitch_and_stay_in_range() {
        let mut s = Acid::new(48_000.0);
        s.set_param("cutoff", 3_000.0);
        s.set_param("resonance", 0.0);
        s.set_param("env_mod", 0.0);
        s.set_param("amp_decay", 5.0);
        crate::wheels::test_util::check_wheels(&mut s, 45, 0.9);
    }

    #[test]
    fn presets_are_valid_tagged_and_in_range() {
        assert!((8..=16).contains(&PRESETS.len()));
        for preset in PRESETS {
            assert!(!preset.tags.is_empty(), "{}", preset.name);
            let mut s = Acid::new(48_000.0);
            for &(id, value) in preset.params {
                let p = INFO.params.iter().find(|p| p.id == id);
                let p = p.unwrap_or_else(|| panic!("{}: unknown param {id}", preset.name));
                assert!(value >= p.min && value <= p.max, "{}: {id}", preset.name);
                s.set_param(id, value);
            }
            for (pitch, vel) in [(36, 0.7), (43, 1.0), (48, 0.7)] {
                s.note_on(pitch, vel);
                let l = render(&mut s, 9_600);
                assert!(l.iter().all(|x| x.is_finite()), "{}", preset.name);
                let p = peak(&l);
                assert!(p > 0.02 && p < 1.0, "{} at {pitch}: peak {p}", preset.name);
                s.note_off(pitch);
            }
        }
    }
}
