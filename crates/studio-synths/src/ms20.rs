//! Korg MS-20-style monosynth: two VCOs (VCO-1 triangle, saw, variable pulse or noise; VCO-2
//! saw, square, narrow pulse or ring modulation with VCO-1), a resonant 12 dB high-pass into a
//! resonant 12 dB low-pass whose peaks scream and, at the top, self-oscillate, an overdrive
//! ahead of the filters, EG-1 (delay, attack, release) for pitch and filter sweeps, EG-2
//! (hold, attack, decay, sustain, release) for the VCA and filters, a modulation generator with
//! variable symmetry (triangle to saw) and a square output, portamento and a last-note stack.

use crate::wheels::{self, Wheels};
use studio_device::{
    db_to_gain, midi_to_hz, DeviceInfo, DeviceRole, Instrument, ParamInfo, Preset, Unit,
};
use studio_dsp::{Glide, Vco};

const SCALES: &[&str] = &["32'", "16'", "8'", "4'"];

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "synth.ms20",
    name: "MS-20",
    role: DeviceRole::Instrument,
    category: "Analog",
    description: "MS-20-style monosynth: two VCOs with ring mod, overdrive into screaming \
                  self-oscillating 12 dB high-pass and low-pass filters, EG-1 / EG-2, an MG \
                  with symmetry, portamento. Acid, squelchy bass, ring bells, sirens, noise FX.",
    params: &[
        ParamInfo::choice("v1_wave", "Wave", &["Triangle", "Saw", "Pulse", "Noise"], 1)
            .group("VCO-1"),
        ParamInfo::new("v1_pw", "Pulse Width", 0.0, 1.0, 0.5, Unit::Normal).group("VCO-1"),
        ParamInfo::choice("v1_scale", "Scale", SCALES, 1).group("VCO-1"),
        ParamInfo::new("v1_level", "Level", 0.0, 1.0, 1.0, Unit::Normal).group("VCO-1"),
        ParamInfo::choice(
            "v2_wave",
            "Wave",
            &["Saw", "Square", "Narrow Pulse", "Ring"],
            0,
        )
        .group("VCO-2"),
        ParamInfo::choice("v2_scale", "Scale", SCALES, 1).group("VCO-2"),
        ParamInfo::new("v2_pitch", "Pitch", -12.0, 12.0, 0.0, Unit::Semitones).group("VCO-2"),
        ParamInfo::new("v2_level", "Level", 0.0, 1.0, 0.0, Unit::Normal).group("VCO-2"),
        ParamInfo::new("mg_pitch", "MG > Pitch", 0.0, 1.0, 0.0, Unit::Normal).group("Pitch Mod"),
        ParamInfo::new("eg1_pitch", "EG-1 > Pitch", -1.0, 1.0, 0.0, Unit::Normal)
            .group("Pitch Mod"),
        ParamInfo::new("drive", "Drive", 0.0, 1.0, 0.2, Unit::Normal).group("Filters"),
        ParamInfo::new("hp_cutoff", "HP Cutoff", 20.0, 10_000.0, 20.0, Unit::Hz).group("Filters"),
        ParamInfo::new("hp_peak", "HP Peak", 0.0, 1.0, 0.0, Unit::Normal).group("Filters"),
        ParamInfo::new("lp_cutoff", "LP Cutoff", 30.0, 18_000.0, 1_500.0, Unit::Hz)
            .group("Filters"),
        ParamInfo::new("lp_peak", "LP Peak", 0.0, 1.0, 0.3, Unit::Normal).group("Filters"),
        ParamInfo::new("f_mg", "MG Mod", 0.0, 1.0, 0.0, Unit::Normal).group("Filters"),
        ParamInfo::new("f_eg", "EG Mod", -1.0, 1.0, 0.5, Unit::Normal).group("Filters"),
        ParamInfo::choice("f_eg_src", "EG Source", &["EG-2", "EG-1"], 0).group("Filters"),
        ParamInfo::new("f_hp_mod", "Mod HP Too", 0.0, 1.0, 0.0, Unit::Toggle).group("Filters"),
        ParamInfo::new("kbd", "Key Track", 0.0, 1.0, 0.5, Unit::Normal).group("Filters"),
        ParamInfo::new("eg1_delay", "Delay", 0.0, 5.0, 0.0, Unit::Seconds).group("EG-1"),
        ParamInfo::new("eg1_attack", "Attack", 0.001, 10.0, 0.01, Unit::Seconds).group("EG-1"),
        ParamInfo::new("eg1_release", "Release", 0.005, 10.0, 0.3, Unit::Seconds).group("EG-1"),
        ParamInfo::new("eg2_hold", "Hold", 0.0, 2.0, 0.0, Unit::Seconds).group("EG-2"),
        ParamInfo::new("eg2_attack", "Attack", 0.001, 10.0, 0.003, Unit::Seconds).group("EG-2"),
        ParamInfo::new("eg2_decay", "Decay", 0.005, 10.0, 0.4, Unit::Seconds).group("EG-2"),
        ParamInfo::new("eg2_sustain", "Sustain", 0.0, 1.0, 0.6, Unit::Normal).group("EG-2"),
        ParamInfo::new("eg2_release", "Release", 0.005, 10.0, 0.2, Unit::Seconds).group("EG-2"),
        ParamInfo::new("mg_rate", "Frequency", 0.05, 50.0, 4.0, Unit::Hz).group("MG"),
        ParamInfo::new("mg_shape", "Symmetry", 0.0, 1.0, 0.5, Unit::Normal).group("MG"),
        ParamInfo::choice("mg_out", "Output", &["Triangle", "Square"], 0).group("MG"),
        ParamInfo::new("glide", "Portamento", 0.0, 2.0, 0.0, Unit::Seconds).group("Performance"),
        ParamInfo::new("legato", "Legato", 0.0, 1.0, 0.0, Unit::Toggle).group("Performance"),
        ParamInfo::new("vel_sens", "Velocity", 0.0, 1.0, 0.0, Unit::Normal).group("Performance"),
        ParamInfo::new(
            "vel_filter",
            "Velocity > Filter",
            0.0,
            1.0,
            0.0,
            Unit::Normal,
        )
        .group("Performance"),
        ParamInfo::new("gain", "Gain", -48.0, 12.0, 0.0, Unit::Db),
        wheels::BEND_RANGE,
        wheels::WHEEL_VIB,
    ],
};

/// Samples per control period.
const CONTROL: usize = 8;
const STACK: usize = 16;
const MIX: f32 = 0.5;
const OUT: f32 = 0.45;
/// Octaves of filter sweep at full EG mod, and at full MG mod.
const EG_OCT: f32 = 6.0;
const MG_OCT: f32 = 3.0;
const VEL_FILTER_OCT: f32 = 3.0;

#[inline]
fn soft_clip(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    x * (27.0 + x * x) / (27.0 + 9.0 * x * x)
}

/// A 12 dB state-variable filter (trapezoidal, as `studio_dsp::Svf`) whose integrators
/// saturate, so the peak can be pushed past self-oscillation and still stays bounded: the
/// MS-20's filters scream rather than whistle cleanly.
#[derive(Clone, Default)]
struct ScreamFilter {
    ic1: f32,
    ic2: f32,
    g: f32,
    k: f32,
}

#[derive(Clone, Copy)]
struct FilterOut {
    low: f32,
    high: f32,
}

impl ScreamFilter {
    fn set(&mut self, cutoff: f32, peak: f32, sr: f32) {
        let fc = cutoff.clamp(10.0, sr * 0.45);
        self.g = (std::f32::consts::PI * fc / sr).tan();
        // Past about 0.9 the damping goes slightly negative: the filter rings on by itself.
        self.k = 2.0 - 2.06 * peak.clamp(0.0, 1.0);
    }

    fn reset(&mut self) {
        self.ic1 = 0.0;
        self.ic2 = 0.0;
    }

    #[inline]
    fn process(&mut self, x: f32) -> FilterOut {
        let (g, k) = (self.g, self.k);
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;
        let v3 = x - self.ic2;
        let v1 = a1 * self.ic1 + a2 * v3;
        let v2 = self.ic2 + a2 * self.ic1 + a3 * v3;
        self.ic1 = soft_clip(2.0 * v1 - self.ic1);
        self.ic2 = soft_clip(2.0 * v2 - self.ic2);
        FilterOut {
            low: v2,
            high: x - k * v1 - v2,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Eg1Stage {
    Idle,
    Delay,
    Attack,
    Hold,
    Release,
}

/// EG-1: waits `delay`, rises over `attack`, stays at the top while the key is held, then
/// falls over `release`.
#[derive(Clone)]
struct Eg1 {
    stage: Eg1Stage,
    value: f32,
    wait: f32,
    delay: f32,
    attack_step: f32,
    release_coef: f32,
}

impl Eg1 {
    fn new() -> Self {
        Self {
            stage: Eg1Stage::Idle,
            value: 0.0,
            wait: 0.0,
            delay: 0.0,
            attack_step: 1.0,
            release_coef: 0.0,
        }
    }

    /// `rate`: calls of `next` per second.
    fn set(&mut self, delay: f32, attack: f32, release: f32, rate: f32) {
        self.delay = delay.max(0.0) * rate;
        self.attack_step = 1.0 / (attack.max(0.0005) * rate);
        self.release_coef = (-9.21 / (release.max(0.001) * rate)).exp();
    }

    fn gate_on(&mut self) {
        self.wait = 0.0;
        self.stage = if self.delay > 0.0 {
            Eg1Stage::Delay
        } else {
            Eg1Stage::Attack
        };
    }

    fn gate_off(&mut self) {
        if self.stage != Eg1Stage::Idle {
            self.stage = Eg1Stage::Release;
        }
    }

    fn next(&mut self) -> f32 {
        match self.stage {
            Eg1Stage::Idle | Eg1Stage::Hold => {}
            Eg1Stage::Delay => {
                self.wait += 1.0;
                if self.wait >= self.delay {
                    self.stage = Eg1Stage::Attack;
                }
            }
            Eg1Stage::Attack => {
                self.value += self.attack_step;
                if self.value >= 1.0 {
                    self.value = 1.0;
                    self.stage = Eg1Stage::Hold;
                }
            }
            Eg1Stage::Release => {
                self.value *= self.release_coef;
                if self.value < 1e-4 {
                    self.value = 0.0;
                    self.stage = Eg1Stage::Idle;
                }
            }
        }
        self.value
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Eg2Stage {
    Idle,
    Attack,
    Decay,
    Release,
}

/// EG-2: ADSR with a hold time; once triggered it holds the gate at least `hold` seconds
/// before the release can begin.
#[derive(Clone)]
struct Eg2 {
    stage: Eg2Stage,
    value: f32,
    held_for: f32,
    hold: f32,
    gate: bool,
    attack_step: f32,
    decay_coef: f32,
    sustain: f32,
    release_coef: f32,
}

impl Eg2 {
    fn new() -> Self {
        Self {
            stage: Eg2Stage::Idle,
            value: 0.0,
            held_for: 0.0,
            hold: 0.0,
            gate: false,
            attack_step: 1.0,
            decay_coef: 0.0,
            sustain: 1.0,
            release_coef: 0.0,
        }
    }

    fn set(&mut self, hold: f32, [a, d, s, r]: [f32; 4], sr: f32) {
        self.hold = hold.max(0.0) * sr;
        self.attack_step = 1.0 / (a.max(0.0005) * sr);
        self.decay_coef = (-9.21 / (d.max(0.001) * sr)).exp();
        self.sustain = s.clamp(0.0, 1.0);
        self.release_coef = (-9.21 / (r.max(0.001) * sr)).exp();
    }

    fn gate_on(&mut self) {
        self.gate = true;
        self.held_for = 0.0;
        self.stage = Eg2Stage::Attack;
    }

    fn gate_off(&mut self) {
        self.gate = false;
    }

    fn is_active(&self) -> bool {
        self.stage != Eg2Stage::Idle
    }

    #[inline]
    fn next(&mut self) -> f32 {
        if self.stage != Eg2Stage::Idle {
            self.held_for += 1.0;
            if !self.gate && self.held_for >= self.hold && self.stage != Eg2Stage::Release {
                self.stage = Eg2Stage::Release;
            }
        }
        match self.stage {
            Eg2Stage::Idle => {}
            Eg2Stage::Attack => {
                self.value += self.attack_step;
                if self.value >= 1.0 {
                    self.value = 1.0;
                    self.stage = Eg2Stage::Decay;
                }
            }
            Eg2Stage::Decay => {
                self.value = self.sustain + (self.value - self.sustain) * self.decay_coef;
            }
            Eg2Stage::Release => {
                self.value *= self.release_coef;
                if self.value < 1e-4 {
                    self.value = 0.0;
                    self.stage = Eg2Stage::Idle;
                }
            }
        }
        self.value
    }
}

pub struct Ms20 {
    sr: f32,
    v1: Vco,
    v2: Vco,
    hp: ScreamFilter,
    lp: ScreamFilter,
    eg1: Eg1,
    eg2: Eg2,
    glide: Glide,
    noise_state: u32,
    velocity: f32,
    eg1_value: f32,
    eg2_value: f32,

    v1_wave: u8,
    v1_pw: f32,
    v1_scale: f32,
    v1_level: f32,
    v2_wave: u8,
    v2_scale: f32,
    v2_pitch: f32,
    v2_level: f32,
    mg_pitch: f32,
    eg1_pitch: f32,
    drive: f32,
    hp_cutoff: f32,
    hp_peak: f32,
    lp_cutoff: f32,
    lp_peak: f32,
    f_mg: f32,
    f_eg: f32,
    f_eg1: bool,
    f_hp_mod: bool,
    kbd: f32,
    eg1_times: [f32; 3],
    eg2_hold: f32,
    eg2_adsr: [f32; 4],
    mg_inc: f32,
    mg_phase: f32,
    mg_shape: f32,
    mg_square: bool,
    glide_time: f32,
    legato: bool,
    vel_sens: f32,
    vel_filter: f32,
    gain: f32,
    wheels: Wheels,

    stack: [u8; STACK],
    held: usize,
}

impl Ms20 {
    pub fn new(sample_rate: f32) -> Self {
        let control_rate = sample_rate / CONTROL as f32;
        let mut s = Self {
            sr: sample_rate,
            v1: Vco::default(),
            v2: Vco::default(),
            hp: ScreamFilter::default(),
            lp: ScreamFilter::default(),
            eg1: Eg1::new(),
            eg2: Eg2::new(),
            glide: Glide::new(60.0),
            noise_state: 0x0005_2020,
            velocity: 1.0,
            eg1_value: 0.0,
            eg2_value: 0.0,
            v1_wave: 1,
            v1_pw: 0.5,
            v1_scale: 0.0,
            v1_level: 1.0,
            v2_wave: 0,
            v2_scale: 0.0,
            v2_pitch: 0.0,
            v2_level: 0.0,
            mg_pitch: 0.0,
            eg1_pitch: 0.0,
            drive: 0.2,
            hp_cutoff: 20.0,
            hp_peak: 0.0,
            lp_cutoff: 1_500.0,
            lp_peak: 0.3,
            f_mg: 0.0,
            f_eg: 0.5,
            f_eg1: false,
            f_hp_mod: false,
            kbd: 0.5,
            eg1_times: [0.0, 0.01, 0.3],
            eg2_hold: 0.0,
            eg2_adsr: [0.003, 0.4, 0.6, 0.2],
            mg_inc: 0.0,
            mg_phase: 0.0,
            mg_shape: 0.5,
            mg_square: false,
            glide_time: 0.0,
            legato: false,
            vel_sens: 0.0,
            vel_filter: 0.0,
            gain: 1.0,
            wheels: Wheels::new(control_rate),
            stack: [0; STACK],
            held: 0,
        };
        for p in INFO.params {
            s.set_param(p.id, p.default);
        }
        s
    }

    fn update_envs(&mut self) {
        let control_rate = self.sr / CONTROL as f32;
        let [d, a, r] = self.eg1_times;
        self.eg1.set(d, a, r, control_rate);
        self.eg2.set(self.eg2_hold, self.eg2_adsr, self.sr);
    }

    fn play(&mut self, pitch: u8, velocity: f32, retrigger: bool) {
        let sounding = self.eg2.is_active();
        if sounding && self.glide_time > 0.0 {
            self.glide.set_target(pitch as f32);
        } else {
            self.glide.jump(pitch as f32);
        }
        if retrigger || !sounding {
            self.velocity = velocity.clamp(0.0, 1.0);
            if !sounding {
                self.hp.reset();
                self.lp.reset();
            }
            self.eg1.gate_on();
            self.eg2.gate_on();
        }
    }

    fn remove(&mut self, pitch: u8) {
        if let Some(i) = self.stack[..self.held].iter().position(|&p| p == pitch) {
            self.stack.copy_within(i + 1..self.held, i);
            self.held -= 1;
        }
    }

    #[inline]
    fn noise(&mut self) -> f32 {
        let mut x = self.noise_state;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.noise_state = x;
        (x >> 8) as f32 * (2.0 / 16_777_216.0) - 1.0
    }

    /// Advances the MG one control period; -1..1. Symmetry 0 is a falling saw, 0.5 a
    /// triangle, 1 a rising saw.
    fn mg(&mut self) -> f32 {
        self.mg_phase += self.mg_inc;
        if self.mg_phase >= 1.0 {
            self.mg_phase -= 1.0;
        }
        let p = self.mg_phase;
        if self.mg_square {
            return if p < 0.5 { 1.0 } else { -1.0 };
        }
        let peak = self.mg_shape.clamp(0.02, 0.98);
        if p < peak {
            2.0 * p / peak - 1.0
        } else {
            1.0 - 2.0 * (p - peak) / (1.0 - peak)
        }
    }
}

fn scale(value: f32) -> f32 {
    (value.round().clamp(0.0, 3.0) - 2.0) * 12.0
}

impl Instrument for Ms20 {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }

    fn set_param(&mut self, id: &str, value: f32) {
        let control_rate = self.sr / CONTROL as f32;
        let pick = |n: u8| value.round().clamp(0.0, (n - 1) as f32) as u8;
        let on = value >= 0.5;
        match id {
            "v1_wave" => self.v1_wave = pick(4),
            "v1_pw" => self.v1_pw = value.clamp(0.0, 1.0),
            "v1_scale" => self.v1_scale = scale(value),
            "v1_level" => self.v1_level = value.clamp(0.0, 1.0),
            "v2_wave" => self.v2_wave = pick(4),
            "v2_scale" => self.v2_scale = scale(value),
            "v2_pitch" => self.v2_pitch = value.clamp(-12.0, 12.0),
            "v2_level" => self.v2_level = value.clamp(0.0, 1.0),
            "mg_pitch" => self.mg_pitch = value.clamp(0.0, 1.0),
            "eg1_pitch" => self.eg1_pitch = value.clamp(-1.0, 1.0),
            "drive" => self.drive = value.clamp(0.0, 1.0),
            "hp_cutoff" => self.hp_cutoff = value.clamp(20.0, 10_000.0),
            "hp_peak" => self.hp_peak = value.clamp(0.0, 1.0),
            "lp_cutoff" => self.lp_cutoff = value.clamp(30.0, 18_000.0),
            "lp_peak" => self.lp_peak = value.clamp(0.0, 1.0),
            "f_mg" => self.f_mg = value.clamp(0.0, 1.0),
            "f_eg" => self.f_eg = value.clamp(-1.0, 1.0),
            "f_eg_src" => self.f_eg1 = pick(2) == 1,
            "f_hp_mod" => self.f_hp_mod = on,
            "kbd" => self.kbd = value.clamp(0.0, 1.0),
            "eg1_delay" => self.eg1_times[0] = value,
            "eg1_attack" => self.eg1_times[1] = value,
            "eg1_release" => self.eg1_times[2] = value,
            "eg2_hold" => self.eg2_hold = value,
            "eg2_attack" => self.eg2_adsr[0] = value,
            "eg2_decay" => self.eg2_adsr[1] = value,
            "eg2_sustain" => self.eg2_adsr[2] = value,
            "eg2_release" => self.eg2_adsr[3] = value,
            "mg_rate" => self.mg_inc = value.clamp(0.05, 50.0) / control_rate,
            "mg_shape" => self.mg_shape = value.clamp(0.0, 1.0),
            "mg_out" => self.mg_square = pick(2) == 1,
            "glide" => {
                self.glide_time = value;
                self.glide.set_time(value, control_rate);
            }
            "legato" => self.legato = on,
            "vel_sens" => self.vel_sens = value.clamp(0.0, 1.0),
            "vel_filter" => self.vel_filter = value.clamp(0.0, 1.0),
            "gain" => self.gain = db_to_gain(value),
            _ => {
                self.wheels.set_param(id, value);
                return;
            }
        }
        if id.starts_with("eg1_d")
            || id.starts_with("eg1_a")
            || id.starts_with("eg1_r")
            || id.starts_with("eg2_")
        {
            self.update_envs();
        }
    }

    fn note_on(&mut self, pitch: u8, velocity: f32) {
        self.remove(pitch);
        if self.held == STACK {
            self.stack.copy_within(1.., 0);
            self.held -= 1;
        }
        let legato = self.legato && self.held > 0;
        self.stack[self.held] = pitch;
        self.held += 1;
        self.play(pitch, velocity, !legato);
    }

    fn note_off(&mut self, pitch: u8) {
        let top = self.held > 0 && self.stack[self.held - 1] == pitch;
        self.remove(pitch);
        if !top {
            return;
        }
        if self.held > 0 {
            // Fall back to the key still held, without retriggering.
            let note = self.stack[self.held - 1];
            let vel = self.velocity;
            self.play(note, vel, false);
        } else {
            self.eg1.gate_off();
            self.eg2.gate_off();
        }
    }

    fn all_notes_off(&mut self) {
        self.held = 0;
        self.eg1.gate_off();
        self.eg2.gate_off();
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
        let out = OUT * self.gain;
        let drive = 1.0 + self.drive * 5.0;
        // Overdrive raises the level into the filters; give most of it back afterwards.
        let makeup = 1.0 / (1.0 + self.drive * 1.5);
        let mut start = 0;
        while start < n {
            let len = (n - start).min(CONTROL);
            let bend = self.wheels.tick();
            let mg = self.mg();
            self.eg1_value = self.eg1.next();
            if !self.eg2.is_active() {
                // Keep the glide moving so a silent instrument starts its next note in place.
                self.glide.next();
                start += len;
                continue;
            }
            let pitch = self.glide.next() + bend;
            let eg1 = self.eg1_value;
            let pitch_mod = mg * self.mg_pitch * 2.0 + eg1 * self.eg1_pitch * 24.0;
            self.v1
                .set_freq(midi_to_hz(pitch + self.v1_scale + pitch_mod), sr);
            self.v2.set_freq(
                midi_to_hz(pitch + self.v2_scale + self.v2_pitch + pitch_mod),
                sr,
            );
            self.v1.pw = 0.05 + 0.9 * self.v1_pw;
            self.v2.pw = if self.v2_wave == 2 { 0.1 } else { 0.5 };
            let eg = if self.f_eg1 { eg1 } else { self.eg2_value };
            let mod_oct = eg * self.f_eg * EG_OCT + mg * self.f_mg * MG_OCT;
            let track = self.kbd * (pitch - 60.0) / 12.0;
            let vel_oct = self.vel_filter * VEL_FILTER_OCT * (1.0 - self.velocity);
            let lp_oct = (mod_oct + track - vel_oct).clamp(-12.0, 12.0);
            let hp_oct = if self.f_hp_mod {
                (mod_oct + track).clamp(-12.0, 12.0)
            } else {
                track
            };
            self.lp
                .set(self.lp_cutoff * lp_oct.exp2(), self.lp_peak, sr);
            self.hp
                .set(self.hp_cutoff * hp_oct.exp2(), self.hp_peak, sr);
            let vel = 1.0 - self.vel_sens * (1.0 - self.velocity);
            let gain = out * vel * makeup;
            for i in start..start + len {
                let noise = self.noise();
                let a = self.v1.next();
                let b = self.v2.next();
                let w1 = match self.v1_wave {
                    0 => a.tri,
                    2 => a.pulse,
                    3 => noise,
                    _ => a.saw,
                };
                let w2 = match self.v2_wave {
                    1 | 2 => b.pulse,
                    // Ring: VCO-2's square times VCO-1's pulse, as the MS-20 multiplies them.
                    3 => b.pulse * a.pulse,
                    _ => b.saw,
                };
                let x = soft_clip((w1 * self.v1_level + w2 * self.v2_level) * MIX * drive);
                let h = self.hp.process(x).high;
                let y = self.lp.process(h).low;
                self.eg2_value = self.eg2.next();
                let s = y * self.eg2_value * gain;
                left[i] += s;
                right[i] += s;
            }
            start += len;
        }
    }
}

static PRESETS: &[Preset] = &[
    Preset {
        name: "Scream Lead",
        tags: &["lead", "screaming", "resonant", "aggressive"],
        params: &[
            ("vel_sens", 0.3),
            ("v2_level", 0.6),
            ("v2_pitch", 7.0),
            ("drive", 0.6),
            ("lp_cutoff", 900.0),
            ("lp_peak", 0.85),
            ("hp_cutoff", 150.0),
            ("hp_peak", 0.5),
            ("f_eg", 0.4),
            ("eg2_sustain", 0.8),
            ("glide", 0.06),
            ("legato", 1.0),
        ],
    },
    Preset {
        name: "Acid Squelch",
        tags: &["bass", "acid", "squelch", "303"],
        params: &[
            ("vel_sens", 0.4),
            ("v1_scale", 0.0),
            ("drive", 0.5),
            ("lp_cutoff", 250.0),
            ("lp_peak", 0.8),
            ("f_eg", 0.75),
            ("f_eg_src", 0.0),
            ("eg2_decay", 0.25),
            ("eg2_sustain", 0.0),
            ("eg2_release", 0.12),
            ("glide", 0.05),
            ("legato", 1.0),
            ("vel_filter", 0.5),
        ],
    },
    Preset {
        name: "Fat Bass",
        tags: &["bass", "fat", "warm", "mono"],
        params: &[
            ("vel_sens", 0.3),
            ("v1_scale", 0.0),
            ("v2_scale", 0.0),
            ("v2_wave", 1.0),
            ("v2_level", 0.7),
            ("v2_pitch", 0.1),
            ("drive", 0.4),
            ("lp_cutoff", 350.0),
            ("lp_peak", 0.25),
            ("f_eg", 0.45),
            ("eg2_decay", 0.4),
            ("eg2_sustain", 0.7),
            ("eg2_release", 0.1),
        ],
    },
    Preset {
        name: "Ring Bell",
        tags: &["bell", "ring-mod", "metallic", "percussive"],
        params: &[
            ("vel_sens", 0.4),
            ("v1_wave", 2.0),
            ("v1_level", 0.2),
            ("v2_wave", 3.0),
            ("v2_level", 1.0),
            ("v2_pitch", 5.0),
            ("v2_scale", 3.0),
            ("lp_cutoff", 6_000.0),
            ("lp_peak", 0.1),
            ("f_eg", 0.2),
            ("eg2_attack", 0.001),
            ("eg2_decay", 1.5),
            ("eg2_sustain", 0.0),
            ("eg2_release", 1.0),
        ],
    },
    Preset {
        name: "Laser Zap",
        tags: &["fx", "zap", "pitch-sweep", "sci-fi"],
        params: &[
            ("eg1_pitch", 1.0),
            ("eg1_attack", 0.001),
            ("eg1_release", 0.15),
            ("eg2_hold", 0.0),
            ("eg2_attack", 0.001),
            ("eg2_decay", 0.3),
            ("eg2_sustain", 0.0),
            ("eg2_release", 0.2),
            ("lp_cutoff", 3_000.0),
            ("lp_peak", 0.6),
            ("v1_wave", 2.0),
            ("v1_pw", 0.2),
        ],
    },
    Preset {
        name: "Wah Lead",
        tags: &["lead", "wah", "funky", "movement"],
        params: &[
            ("vel_sens", 0.3),
            ("v1_wave", 2.0),
            ("v1_pw", 0.35),
            ("lp_cutoff", 700.0),
            ("lp_peak", 0.7),
            ("f_mg", 0.5),
            ("mg_rate", 3.0),
            ("mg_shape", 0.5),
            ("f_eg", 0.2),
            ("eg2_sustain", 0.9),
        ],
    },
    Preset {
        name: "Noise Snare",
        tags: &["drum", "noise", "snare", "percussive"],
        params: &[
            ("v1_wave", 3.0),
            ("hp_cutoff", 600.0),
            ("hp_peak", 0.3),
            ("lp_cutoff", 5_000.0),
            ("lp_peak", 0.2),
            ("kbd", 0.0),
            ("f_eg", 0.3),
            ("eg2_attack", 0.001),
            ("eg2_decay", 0.18),
            ("eg2_sustain", 0.0),
            ("eg2_release", 0.15),
            ("eg2_hold", 0.0),
        ],
    },
    Preset {
        name: "Wind",
        tags: &["fx", "noise", "ambient", "resonant"],
        params: &[
            ("v1_wave", 3.0),
            ("lp_cutoff", 800.0),
            ("lp_peak", 0.85),
            ("hp_cutoff", 300.0),
            ("hp_peak", 0.6),
            ("f_eg", 0.0),
            ("f_mg", 0.6),
            ("f_hp_mod", 1.0),
            ("mg_rate", 0.2),
            ("mg_shape", 0.3),
            ("eg2_attack", 0.3),
            ("eg2_sustain", 1.0),
            ("eg2_release", 1.5),
        ],
    },
    Preset {
        name: "Siren",
        tags: &["fx", "siren", "mg", "alarm"],
        params: &[
            ("v1_wave", 0.0),
            ("v2_level", 0.5),
            ("v2_wave", 1.0),
            ("v2_scale", 2.0),
            ("mg_pitch", 1.0),
            ("mg_rate", 0.8),
            ("mg_shape", 0.5),
            ("lp_cutoff", 4_000.0),
            ("f_eg", 0.0),
            ("eg2_sustain", 1.0),
            ("eg2_release", 0.4),
        ],
    },
    Preset {
        name: "Delayed Sweep",
        tags: &["lead", "sweep", "expressive", "eg-1"],
        params: &[
            ("vel_sens", 0.3),
            ("v2_level", 0.5),
            ("v2_pitch", -12.0),
            ("lp_cutoff", 400.0),
            ("lp_peak", 0.55),
            ("f_eg_src", 1.0),
            ("f_eg", 0.8),
            ("eg1_delay", 0.3),
            ("eg1_attack", 1.0),
            ("eg1_release", 0.5),
            ("eg2_sustain", 1.0),
            ("eg2_release", 0.4),
        ],
    },
    Preset {
        name: "Hollow Pulse",
        tags: &["lead", "hollow", "pulse", "soft"],
        params: &[
            ("vel_sens", 0.4),
            ("v1_wave", 2.0),
            ("v1_pw", 0.8),
            ("hp_cutoff", 400.0),
            ("hp_peak", 0.4),
            ("lp_cutoff", 2_000.0),
            ("lp_peak", 0.2),
            ("f_eg", 0.2),
            ("mg_pitch", 0.03),
            ("mg_rate", 5.5),
            ("eg2_attack", 0.05),
            ("eg2_sustain", 0.8),
            ("eg2_release", 0.3),
        ],
    },
    Preset {
        name: "Sub Drone",
        tags: &["drone", "dark", "bass", "evolving"],
        params: &[
            ("v1_scale", 0.0),
            ("v2_scale", 0.0),
            ("v2_level", 0.8),
            ("v2_pitch", 0.15),
            ("drive", 0.7),
            ("lp_cutoff", 450.0),
            ("lp_peak", 0.6),
            ("kbd", 0.2),
            ("f_eg", 0.0),
            ("f_mg", 0.3),
            ("mg_rate", 0.1),
            ("mg_shape", 0.9),
            ("eg2_attack", 0.4),
            ("eg2_sustain", 1.0),
            ("eg2_release", 1.5),
        ],
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0f32, |m, v| m.max(v.abs()))
    }

    fn render(s: &mut Ms20, n: usize) -> Vec<f32> {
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
        let mut s = Ms20::new(48_000.0);
        s.note_on(48, 1.0);
        let l = render(&mut s, 9_600);
        assert!(l.iter().all(|x| x.is_finite()));
        let p = peak(&l);
        assert!(p > 0.1 && p < 0.9, "peak {p}");
        s.note_off(48);
        render(&mut s, 24_000);
        assert!(peak(&render(&mut s, 4_800)) < 1e-3);
    }

    #[test]
    fn the_low_pass_self_oscillates_at_full_peak_and_stays_bounded() {
        let mut s = Ms20::new(48_000.0);
        s.set_param("v1_level", 0.0);
        s.set_param("lp_peak", 1.0);
        s.set_param("lp_cutoff", 800.0);
        s.set_param("f_eg", 0.0);
        s.set_param("eg2_sustain", 1.0);
        // A click to start it ringing: the mix is silent, so any sound is the filter's own.
        s.note_on(60, 1.0);
        s.lp.ic1 = 0.1;
        render(&mut s, 24_000);
        let l = render(&mut s, 9_600);
        let p = peak(&l);
        assert!(l.iter().all(|x| x.is_finite()));
        assert!(p > 0.02 && p < 1.0, "self-oscillation peak {p}");
    }

    #[test]
    fn high_pass_thins_and_peak_brightens() {
        let tone = |id: &str, v: f32| {
            let mut s = Ms20::new(48_000.0);
            s.set_param("f_eg", 0.0);
            s.set_param("lp_peak", 0.0);
            s.set_param(id, v);
            s.note_on(36, 1.0);
            brightness(&render(&mut s, 9_600)[4_800..])
        };
        let base = tone("gain", 0.0);
        assert!(
            tone("hp_cutoff", 1_000.0) > 1.5 * base,
            "HPF removes the lows"
        );
        assert!(
            (tone("lp_peak", 0.9) - base).abs() > 0.1 * base,
            "peak changes the tone"
        );
    }

    #[test]
    fn ring_mod_changes_vco2() {
        let play = |wave: f32| {
            let mut s = Ms20::new(48_000.0);
            s.set_param("v1_level", 0.0);
            s.set_param("v2_level", 1.0);
            s.set_param("v2_pitch", 5.0);
            s.set_param("v2_wave", wave);
            s.set_param("lp_cutoff", 10_000.0);
            s.note_on(48, 1.0);
            render(&mut s, 4_800)
        };
        let diff: f32 = play(1.0)
            .iter()
            .zip(&play(3.0))
            .map(|(a, b)| (a - b).abs())
            .sum();
        assert!(diff > 10.0, "ring made no difference ({diff})");
    }

    #[test]
    fn eg1_delay_waits_before_rising() {
        let mut s = Ms20::new(48_000.0);
        s.set_param("eg1_delay", 0.2);
        s.set_param("eg1_attack", 0.05);
        s.note_on(60, 1.0);
        render(&mut s, 4_800);
        assert_eq!(s.eg1_value, 0.0, "still in the delay");
        render(&mut s, 9_600);
        assert!(s.eg1_value > 0.99, "risen after delay + attack");
    }

    #[test]
    fn eg2_hold_keeps_a_short_note_open() {
        let mut s = Ms20::new(48_000.0);
        s.set_param("eg2_hold", 0.3);
        s.set_param("eg2_release", 0.01);
        s.note_on(60, 1.0);
        render(&mut s, 480);
        s.note_off(60);
        let l = render(&mut s, 9_600);
        assert!(
            peak(&l[4_800..]) > 0.05,
            "still holding after the key is up"
        );
        render(&mut s, 9_600);
        assert!(peak(&render(&mut s, 4_800)) < 1e-3);
    }

    #[test]
    fn legato_falls_back_to_the_held_key_without_retriggering() {
        let mut s = Ms20::new(48_000.0);
        s.set_param("legato", 1.0);
        s.note_on(48, 1.0);
        s.note_on(55, 1.0);
        assert_eq!(s.glide.target(), 55.0);
        s.note_off(55);
        assert_eq!(s.glide.target(), 48.0);
        assert!(s.eg2.gate);
        s.note_off(48);
        assert!(!s.eg2.gate);
    }

    #[test]
    fn wheels_bend_the_pitch_and_stay_in_range() {
        let mut s = Ms20::new(48_000.0);
        s.set_param("lp_cutoff", 4_000.0);
        s.set_param("lp_peak", 0.0);
        crate::wheels::test_util::check_wheels(&mut s, 57, 0.9);
    }

    #[test]
    fn presets_are_valid_tagged_and_in_range() {
        assert!((10..=16).contains(&PRESETS.len()));
        for preset in PRESETS {
            assert!(!preset.tags.is_empty(), "{}", preset.name);
            let mut s = Ms20::new(48_000.0);
            for &(id, value) in preset.params {
                let p = INFO.params.iter().find(|p| p.id == id);
                let p = p.unwrap_or_else(|| panic!("{}: unknown param {id}", preset.name));
                assert!(value >= p.min && value <= p.max, "{}: {id}", preset.name);
                s.set_param(id, value);
            }
            for pitch in [36, 48, 60, 72] {
                s.note_on(pitch, 1.0);
                let l = render(&mut s, 12_000);
                assert!(l.iter().all(|x| x.is_finite()), "{}", preset.name);
                let p = peak(&l);
                assert!(p > 0.02 && p < 1.0, "{} at {pitch}: peak {p}", preset.name);
                s.note_off(pitch);
            }
        }
    }
}
