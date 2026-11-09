//! Roland Jupiter-8-style polysynth: eight voices, each with two VCOs (VCO-1: triangle, saw,
//! pulse, square; VCO-2: sine, saw, pulse, noise, with a low-frequency mode), audio-rate cross
//! modulation from VCO-2 into VCO-1 and hard sync of VCO-1 to VCO-2, a Source Mix crossfade,
//! a non-resonant high-pass, an IR3109-style 24 dB (or 12 dB) resonant low-pass, two ADSRs
//! with key follow (Env-1 for pitch and filter, Env-2 for the VCA), an LFO with delay, PWM
//! from the LFO or Env-1, unison, portamento, voice pan spread and the shared tempo-synced
//! arpeggiator.

use crate::arp::{self, Arp};
use crate::wheels::{self, Wheels};
use studio_device::{
    db_to_gain, midi_to_hz, DeviceInfo, DeviceRole, Instrument, ParamInfo, Preset, Unit,
};
use studio_dsp::{Adsr, DcBlocker, Drift, Glide, OnePole, OtaLowpass, Svf, Vco};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "synth.jupiter",
    name: "Jupiter",
    role: DeviceRole::Instrument,
    category: "Analog",
    description: "Jupiter-8-style 8-voice poly: two VCOs with cross-mod and sync, source mix, \
                  high-pass, 24/12 dB IR3109-style resonant filter, two key-follow ADSRs, \
                  delayed LFO, PWM, unison and a tempo-synced arpeggiator. Pads, brass, \
                  sync leads, cross-mod bells, arpeggios.",
    params: &[
        ParamInfo::choice(
            "v1_wave",
            "Wave",
            &["Triangle", "Saw", "Pulse", "Square"],
            1,
        )
        .group("VCO-1"),
        ParamInfo::choice("v1_range", "Range", &["16'", "8'", "4'", "2'"], 1).group("VCO-1"),
        ParamInfo::new("cross_mod", "Cross Mod", 0.0, 1.0, 0.0, Unit::Normal).group("VCO-1"),
        ParamInfo::new("sync", "Sync 1 > 2", 0.0, 1.0, 0.0, Unit::Toggle).group("VCO-1"),
        ParamInfo::choice("v2_wave", "Wave", &["Sine", "Saw", "Pulse", "Noise"], 1).group("VCO-2"),
        ParamInfo::choice("v2_range", "Range", &["16'", "8'", "4'", "2'"], 1).group("VCO-2"),
        ParamInfo::new("v2_fine", "Fine", -50.0, 50.0, 8.0, Unit::Cents).group("VCO-2"),
        ParamInfo::new("v2_low", "Low Freq", 0.0, 1.0, 0.0, Unit::Toggle).group("VCO-2"),
        ParamInfo::new("pw", "Pulse Width", 0.0, 1.0, 0.0, Unit::Normal).group("VCO Mod"),
        ParamInfo::new("pwm", "PWM", 0.0, 1.0, 0.0, Unit::Normal).group("VCO Mod"),
        ParamInfo::choice("pwm_src", "PWM Source", &["LFO", "Env-1"], 0).group("VCO Mod"),
        ParamInfo::new("pitch_lfo", "LFO > Pitch", 0.0, 1.0, 0.0, Unit::Normal).group("VCO Mod"),
        ParamInfo::new("pitch_env", "Env-1 > Pitch", 0.0, 1.0, 0.0, Unit::Normal).group("VCO Mod"),
        ParamInfo::choice("pitch_dest", "Pitch Dest", &["VCO-1", "VCO-2", "Both"], 0)
            .group("VCO Mod"),
        ParamInfo::new("mix", "Source Mix", 0.0, 1.0, 0.5, Unit::Normal).group("Mixer"),
        ParamInfo::new("hpf", "HPF", 0.0, 1.0, 0.0, Unit::Normal).group("Filter"),
        ParamInfo::new("cutoff", "Cutoff", 30.0, 18_000.0, 2_500.0, Unit::Hz).group("Filter"),
        ParamInfo::new("resonance", "Resonance", 0.0, 1.0, 0.1, Unit::Normal).group("Filter"),
        ParamInfo::choice("slope", "Slope", &["12 dB", "24 dB"], 1).group("Filter"),
        ParamInfo::new("env_amt", "Env Mod", 0.0, 1.0, 0.4, Unit::Normal).group("Filter"),
        ParamInfo::choice("env_src", "Env Source", &["Env-1", "Env-2"], 0).group("Filter"),
        ParamInfo::new("lfo_filter", "LFO Mod", 0.0, 1.0, 0.0, Unit::Normal).group("Filter"),
        ParamInfo::new("kbd", "Key Follow", 0.0, 1.0, 0.5, Unit::Normal).group("Filter"),
        ParamInfo::new("e1_attack", "Attack", 0.001, 10.0, 0.005, Unit::Seconds).group("Env-1"),
        ParamInfo::new("e1_decay", "Decay", 0.005, 10.0, 0.6, Unit::Seconds).group("Env-1"),
        ParamInfo::new("e1_sustain", "Sustain", 0.0, 1.0, 0.4, Unit::Normal).group("Env-1"),
        ParamInfo::new("e1_release", "Release", 0.005, 10.0, 0.4, Unit::Seconds).group("Env-1"),
        ParamInfo::new("e1_key", "Key Follow", 0.0, 1.0, 0.0, Unit::Toggle).group("Env-1"),
        ParamInfo::new("e2_attack", "Attack", 0.001, 10.0, 0.003, Unit::Seconds).group("Env-2"),
        ParamInfo::new("e2_decay", "Decay", 0.005, 10.0, 0.5, Unit::Seconds).group("Env-2"),
        ParamInfo::new("e2_sustain", "Sustain", 0.0, 1.0, 0.9, Unit::Normal).group("Env-2"),
        ParamInfo::new("e2_release", "Release", 0.005, 10.0, 0.3, Unit::Seconds).group("Env-2"),
        ParamInfo::new("e2_key", "Key Follow", 0.0, 1.0, 0.0, Unit::Toggle).group("Env-2"),
        ParamInfo::new("lfo_rate", "Rate", 0.05, 30.0, 5.0, Unit::Hz).group("LFO"),
        ParamInfo::new("lfo_delay", "Delay", 0.0, 5.0, 0.0, Unit::Seconds).group("LFO"),
        ParamInfo::choice("lfo_wave", "Wave", &["Sine", "Saw", "Square", "Random"], 0).group("LFO"),
        ParamInfo::new("lfo_vca", "LFO > VCA", 0.0, 1.0, 0.0, Unit::Normal).group("VCA"),
        ParamInfo::new("level", "Level", 0.0, 1.0, 0.8, Unit::Normal).group("VCA"),
        ParamInfo::new("glide", "Portamento", 0.0, 2.0, 0.0, Unit::Seconds).group("Performance"),
        ParamInfo::choice("voice_mode", "Mode", &["Poly", "Mono", "Legato"], 0)
            .group("Performance"),
        ParamInfo::new("unison", "Unison", 0.0, 1.0, 0.0, Unit::Toggle).group("Performance"),
        ParamInfo::new(
            "unison_detune",
            "Unison Detune",
            0.0,
            1.0,
            0.3,
            Unit::Normal,
        )
        .group("Performance"),
        ParamInfo::new("spread", "Voice Pan", 0.0, 1.0, 0.3, Unit::Normal).group("Performance"),
        ParamInfo::new("slop", "Slop", 0.0, 1.0, 0.2, Unit::Normal).group("Performance"),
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
        arp::MODE,
        arp::RANGE,
        arp::RATE,
        arp::GATE,
        arp::HOLD,
        ParamInfo::new("gain", "Gain", -48.0, 12.0, 0.0, Unit::Db),
        wheels::BEND_RANGE,
        wheels::WHEEL_VIB,
    ],
};

const VOICES: usize = 8;
/// Samples per control period: pitch, PWM and filter coefficients update this often.
const CONTROL: usize = 8;
const STACK: usize = 16;
const MIX: f32 = 0.45;
const OUT: f32 = 0.4;
const VEL_FILTER_OCT: f32 = 3.0;
/// Octaves of filter sweep at full env mod.
const ENV_OCT: f32 = 7.0;
/// Env-1 > Pitch at full: semitones.
const PITCH_ENV_SEMIS: f32 = 36.0;
/// Envelope times at full key follow halve every this many semitones above middle C.
const KEY_FOLLOW_SEMIS: f32 = 24.0;

struct Voice {
    pitch: u8,
    velocity: f32,
    age: u64,
    held: bool,
    glide: Glide,
    /// The output coupling capacitor: pulses off 50% duty carry an offset.
    dc: DcBlocker,
    v1: Vco,
    v2: Vco,
    hp: OnePole,
    lp24: OtaLowpass,
    lp12: Svf,
    env1: Adsr,
    env2: Adsr,
    /// Slop: fixed per-voice offsets (semitones per VCO, filter octaves) and a slow wander.
    tune: [f32; 2],
    cut_off: f32,
    wander: Drift,
    spread: f32,
    pan: [f32; 2],
    noise: u32,
    /// Env-2's latest level, for Env Source = Env-2.
    e2_value: f32,
}

pub struct Jupiter {
    sr: f32,
    voices: Vec<Voice>,
    clock: u64,
    rng: u32,

    v1_wave: u8,
    v1_range: f32,
    cross_mod: f32,
    sync: bool,
    v2_wave: u8,
    v2_range: f32,
    v2_fine: f32,
    v2_low: bool,
    pw: f32,
    pwm: f32,
    pwm_env: bool,
    pitch_lfo: f32,
    pitch_env: f32,
    pitch_dest: u8,
    mix: f32,
    hpf: f32,
    cutoff: f32,
    resonance: f32,
    slope24: bool,
    env_amt: f32,
    env2_to_filter: bool,
    lfo_filter: f32,
    kbd: f32,
    e1: [f32; 4],
    e1_key: bool,
    e2: [f32; 4],
    e2_key: bool,
    lfo_inc: f32,
    lfo_phase: f32,
    lfo_wave: u8,
    lfo_hold: f32,
    lfo_delay: f32,
    /// Seconds since the last note started from silence, for the LFO delay.
    lfo_time: f32,
    lfo_vca: f32,
    level: f32,
    glide_time: f32,
    /// 0 Poly, 1 Mono (every key retriggers), 2 Legato (overlapping keys glide, no retrigger).
    voice_mode: u8,
    unison: bool,
    unison_detune: f32,
    spread: f32,
    slop: f32,
    vel_sens: f32,
    vel_filter: f32,
    gain: f32,
    wheels: Wheels,
    arp: Arp,

    stack: [u8; STACK],
    held: usize,
}

impl Jupiter {
    pub fn new(sample_rate: f32) -> Self {
        let control_rate = sample_rate / CONTROL as f32;
        let voices = (0..VOICES)
            .map(|i| {
                let mut wander = Drift::new(0x0108_0001 + 15_485_863 * i as u32);
                wander.set_rate(0.3 * (0.8 + 0.07 * i as f32), control_rate);
                Voice {
                    pitch: 60,
                    velocity: 0.0,
                    age: 0,
                    held: false,
                    glide: Glide::new(60.0),
                    v1: Vco::default(),
                    v2: Vco::default(),
                    hp: OnePole::new(20.0, sample_rate),
                    lp24: OtaLowpass::default(),
                    lp12: Svf::default(),
                    env1: Adsr::default(),
                    env2: Adsr::default(),
                    tune: [0.0; 2],
                    cut_off: 0.0,
                    wander,
                    spread: 0.0,
                    pan: [std::f32::consts::FRAC_1_SQRT_2; 2],
                    noise: 0x1234_5678 ^ (i as u32).wrapping_mul(0x9E37_79B9),
                    e2_value: 0.0,
                    dc: DcBlocker::new(5.0, sample_rate),
                }
            })
            .collect();
        let mut s = Self {
            sr: sample_rate,
            voices,
            clock: 0,
            rng: 0x0108_1981,
            v1_wave: 1,
            v1_range: 0.0,
            cross_mod: 0.0,
            sync: false,
            v2_wave: 1,
            v2_range: 0.0,
            v2_fine: 0.08,
            v2_low: false,
            pw: 0.0,
            pwm: 0.0,
            pwm_env: false,
            pitch_lfo: 0.0,
            pitch_env: 0.0,
            pitch_dest: 0,
            mix: 0.5,
            hpf: 0.0,
            cutoff: 2_500.0,
            resonance: 0.1,
            slope24: true,
            env_amt: 0.4,
            env2_to_filter: false,
            lfo_filter: 0.0,
            kbd: 0.5,
            e1: [0.005, 0.6, 0.4, 0.4],
            e1_key: false,
            e2: [0.003, 0.5, 0.9, 0.3],
            e2_key: false,
            lfo_inc: 0.0,
            lfo_phase: 0.0,
            lfo_wave: 0,
            lfo_hold: 0.0,
            lfo_delay: 0.0,
            lfo_time: 0.0,
            lfo_vca: 0.0,
            level: 0.8,
            glide_time: 0.0,
            voice_mode: 0,
            unison: false,
            unison_detune: 0.3,
            spread: 0.3,
            slop: 0.2,
            vel_sens: 0.0,
            vel_filter: 0.0,
            gain: 1.0,
            wheels: Wheels::new(control_rate),
            arp: Arp::new(),
            stack: [0; STACK],
            held: 0,
        };
        for p in INFO.params {
            s.set_param(p.id, p.default);
        }
        s
    }

    /// Sets a voice's envelopes for its pitch: with key follow, higher notes run faster.
    fn set_voice_envs(&mut self, i: usize) {
        let sr = self.sr;
        let (e1, e2, k1, k2) = (self.e1, self.e2, self.e1_key, self.e2_key);
        let v = &mut self.voices[i];
        let scale = (-(v.pitch as f32 - 60.0) / KEY_FOLLOW_SEMIS).exp2();
        let times = |e: [f32; 4], key: bool| {
            let k = if key { scale } else { 1.0 };
            [e[0] * k, e[1] * k, e[2], e[3] * k]
        };
        let [a, d, s, r] = times(e1, k1);
        v.env1.set(a, d, s, r, sr);
        let [a, d, s, r] = times(e2, k2);
        v.env2.set(a, d, s, r, sr);
    }

    fn update_layout(&mut self) {
        let n = (VOICES - 1) as f32;
        for (i, v) in self.voices.iter_mut().enumerate() {
            let x = i as f32 / n * 2.0 - 1.0;
            v.spread = if self.unison {
                x * self.unison_detune * 0.3
            } else {
                0.0
            };
            let side = if i % 2 == 0 { -1.0 } else { 1.0 };
            let place = side * (0.35 + 0.65 * (i / 2) as f32 / ((VOICES / 2 - 1) as f32));
            let angle = (place * self.spread + 1.0) * std::f32::consts::FRAC_PI_4;
            v.pan = [angle.cos(), angle.sin()];
        }
    }

    fn rand(&mut self) -> f32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        (x >> 8) as f32 * (2.0 / 16_777_216.0) - 1.0
    }

    fn any_active(&self) -> bool {
        self.voices.iter().any(|v| v.env2.is_active())
    }

    fn start_voice(&mut self, i: usize, pitch: u8, velocity: f32, retrigger: bool) {
        let tune = [
            self.rand() * self.slop * 0.08,
            self.rand() * self.slop * 0.1,
        ];
        let cut_off = self.rand() * self.slop * 0.12;
        let (p1, p2) = (self.rand(), self.rand());
        let glide = self.glide_time > 0.0;
        let v = &mut self.voices[i];
        let first = !v.env2.is_active();
        v.pitch = pitch;
        v.velocity = velocity.clamp(0.0, 1.0);
        v.held = true;
        v.tune = tune;
        v.cut_off = cut_off;
        if first {
            v.v1.set_phase(p1);
            v.v2.set_phase(p2);
            v.lp24.reset();
            v.lp12.reset();
        }
        if first || !glide {
            v.glide.jump(pitch as f32);
        } else {
            v.glide.set_target(pitch as f32);
        }
        if retrigger || first {
            self.set_voice_envs(i);
            let v = &mut self.voices[i];
            v.env1.gate_on();
            v.env2.gate_on();
        }
    }

    /// Mono and Legato: voice 0 plays the newest held key. Legato glides to it without a new
    /// envelope attack while another key is still down.
    fn play_mono(&mut self, pitch: u8, velocity: f32, retrigger: bool) {
        self.clock += 1;
        let vel = if retrigger {
            velocity
        } else {
            self.voices[0].velocity
        };
        self.voices[0].age = self.clock;
        self.start_voice(0, pitch, vel, retrigger);
    }

    fn voice_on(&mut self, pitch: u8, velocity: f32) {
        if !self.any_active() {
            self.lfo_time = 0.0;
        }
        self.clock += 1;
        if self.voice_mode != 0 && !self.unison {
            let legato = self.voice_mode == 2 && self.held > 0;
            self.remove(pitch);
            if self.held == STACK {
                self.stack.copy_within(1.., 0);
                self.held -= 1;
            }
            self.stack[self.held] = pitch;
            self.held += 1;
            self.play_mono(pitch, velocity, !legato);
            return;
        }
        if self.unison {
            self.remove(pitch);
            if self.held == STACK {
                self.stack.copy_within(1.., 0);
                self.held -= 1;
            }
            self.stack[self.held] = pitch;
            self.held += 1;
            for i in 0..VOICES {
                self.voices[i].age = self.clock;
                self.start_voice(i, pitch, velocity, true);
            }
            return;
        }
        let i = self
            .voices
            .iter()
            .position(|v| v.pitch == pitch && v.env2.is_active())
            .or_else(|| self.voices.iter().position(|v| !v.env2.is_active()))
            .unwrap_or_else(|| (0..VOICES).min_by_key(|&i| self.voices[i].age).unwrap_or(0));
        self.voices[i].age = self.clock;
        self.start_voice(i, pitch, velocity, true);
    }

    fn voice_off(&mut self, pitch: u8) {
        if self.voice_mode != 0 && !self.unison {
            let was_top = self.held > 0 && self.stack[self.held - 1] == pitch;
            self.remove(pitch);
            if !was_top {
                return;
            }
            if self.held > 0 {
                // Fall back to the latest key still held: Mono retriggers, Legato does not.
                let note = self.stack[self.held - 1];
                let vel = self.voices[0].velocity;
                self.play_mono(note, vel, self.voice_mode == 1);
            } else {
                let v = &mut self.voices[0];
                v.held = false;
                v.env1.gate_off();
                v.env2.gate_off();
            }
            return;
        }
        if self.unison {
            self.remove(pitch);
            if self.held > 0 {
                let note = self.stack[self.held - 1];
                for i in 0..VOICES {
                    let vel = self.voices[i].velocity;
                    self.start_voice(i, note, vel, false);
                }
                return;
            }
            self.release_voices();
            return;
        }
        for v in self
            .voices
            .iter_mut()
            .filter(|v| v.pitch == pitch && v.held)
        {
            v.held = false;
            v.env1.gate_off();
            v.env2.gate_off();
        }
    }

    fn release_voices(&mut self) {
        self.held = 0;
        for v in &mut self.voices {
            v.held = false;
            v.env1.gate_off();
            v.env2.gate_off();
        }
    }

    fn remove(&mut self, pitch: u8) {
        if let Some(i) = self.stack[..self.held].iter().position(|&p| p == pitch) {
            self.stack.copy_within(i + 1..self.held, i);
            self.held -= 1;
        }
    }

    /// Advances the LFO by one control period; -1..1, before the delay fade.
    fn lfo(&mut self) -> f32 {
        self.lfo_phase += self.lfo_inc;
        if self.lfo_phase >= 1.0 {
            self.lfo_phase -= 1.0;
            if self.lfo_wave == 3 {
                self.lfo_hold = self.rand();
            }
        }
        let p = self.lfo_phase;
        match self.lfo_wave {
            1 => 2.0 * p - 1.0,
            2 => {
                if p < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
            3 => self.lfo_hold,
            _ => (p * std::f32::consts::TAU).sin(),
        }
    }
}

#[inline]
fn white(state: &mut u32) -> f32 {
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *state = x;
    (x >> 8) as f32 * (2.0 / 16_777_216.0) - 1.0
}

/// A footage switch as semitones: 16' is an octave down, 2' two up.
fn range(value: f32) -> f32 {
    (value.round().clamp(0.0, 3.0) - 1.0) * 12.0
}

impl Instrument for Jupiter {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }

    fn set_param(&mut self, id: &str, value: f32) {
        let on = value >= 0.5;
        let control_rate = self.sr / CONTROL as f32;
        let pick = |n: u8| value.round().clamp(0.0, (n - 1) as f32) as u8;
        match id {
            "v1_wave" => self.v1_wave = pick(4),
            "v1_range" => self.v1_range = range(value),
            "cross_mod" => self.cross_mod = value.clamp(0.0, 1.0),
            "sync" => self.sync = on,
            "v2_wave" => self.v2_wave = pick(4),
            "v2_range" => self.v2_range = range(value),
            "v2_fine" => self.v2_fine = value.clamp(-50.0, 50.0) * 0.01,
            "v2_low" => self.v2_low = on,
            "pw" => self.pw = value.clamp(0.0, 1.0),
            "pwm" => self.pwm = value.clamp(0.0, 1.0),
            "pwm_src" => self.pwm_env = pick(2) == 1,
            "pitch_lfo" => self.pitch_lfo = value.clamp(0.0, 1.0),
            "pitch_env" => self.pitch_env = value.clamp(0.0, 1.0),
            "pitch_dest" => self.pitch_dest = pick(3),
            "mix" => self.mix = value.clamp(0.0, 1.0),
            "hpf" => self.hpf = value.clamp(0.0, 1.0),
            "cutoff" => self.cutoff = value.clamp(30.0, 18_000.0),
            "resonance" => self.resonance = value.clamp(0.0, 1.0),
            "slope" => self.slope24 = pick(2) == 1,
            "env_amt" => self.env_amt = value.clamp(0.0, 1.0),
            "env_src" => self.env2_to_filter = pick(2) == 1,
            "lfo_filter" => self.lfo_filter = value.clamp(0.0, 1.0),
            "kbd" => self.kbd = value.clamp(0.0, 1.0),
            "e1_attack" => self.e1[0] = value,
            "e1_decay" => self.e1[1] = value,
            "e1_sustain" => self.e1[2] = value.clamp(0.0, 1.0),
            "e1_release" => self.e1[3] = value,
            "e1_key" => self.e1_key = on,
            "e2_attack" => self.e2[0] = value,
            "e2_decay" => self.e2[1] = value,
            "e2_sustain" => self.e2[2] = value.clamp(0.0, 1.0),
            "e2_release" => self.e2[3] = value,
            "e2_key" => self.e2_key = on,
            "lfo_rate" => self.lfo_inc = value.clamp(0.05, 30.0) / control_rate,
            "lfo_delay" => self.lfo_delay = value.clamp(0.0, 5.0),
            "lfo_wave" => self.lfo_wave = pick(4),
            "lfo_vca" => self.lfo_vca = value.clamp(0.0, 1.0),
            "level" => self.level = value.clamp(0.0, 1.0),
            "glide" => {
                self.glide_time = value;
                for v in &mut self.voices {
                    v.glide.set_time(value, control_rate);
                }
            }
            "voice_mode" => {
                let mode = value.round().clamp(0.0, 2.0) as u8;
                if mode != self.voice_mode {
                    self.voice_mode = mode;
                    self.release_voices();
                }
            }
            "unison" => {
                self.unison = on;
                self.held = 0;
                self.update_layout();
            }
            "unison_detune" => {
                self.unison_detune = value.clamp(0.0, 1.0);
                self.update_layout();
            }
            "spread" => {
                self.spread = value.clamp(0.0, 1.0);
                self.update_layout();
            }
            "slop" => self.slop = value.clamp(0.0, 1.0),
            "vel_sens" => self.vel_sens = value.clamp(0.0, 1.0),
            "vel_filter" => self.vel_filter = value.clamp(0.0, 1.0),
            "gain" => self.gain = db_to_gain(value),
            _ => {
                if !self.wheels.set_param(id, value) {
                    let was = self.arp.enabled();
                    if self.arp.set_param(id, value) && !was && self.arp.enabled() {
                        // Notes played straight on the voices give way to the arpeggio.
                        self.release_voices();
                    }
                }
                return;
            }
        }
        if id.starts_with("e1_") || id.starts_with("e2_") {
            for i in 0..VOICES {
                self.set_voice_envs(i);
            }
        }
    }

    fn note_on(&mut self, pitch: u8, velocity: f32) {
        self.arp.key_on(pitch, velocity);
        if !self.arp.enabled() {
            self.voice_on(pitch, velocity);
        }
    }

    fn note_off(&mut self, pitch: u8) {
        self.arp.key_off(pitch);
        if !self.arp.enabled() {
            self.voice_off(pitch);
        }
    }

    fn all_notes_off(&mut self) {
        self.arp.clear();
        self.release_voices();
    }

    fn pitch_bend(&mut self, bend: f32) {
        self.wheels.set_bend(bend);
    }

    fn mod_wheel(&mut self, amount: f32) {
        self.wheels.set_wheel(amount);
    }

    fn set_tempo(&mut self, bpm: f32) {
        self.arp.set_tempo(bpm);
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let sr = self.sr;
        let n = left.len().min(right.len());
        let out = OUT * self.gain * self.level * std::f32::consts::SQRT_2
            / if self.unison {
                VOICES as f32 * 0.4
            } else {
                1.0
            };
        let (g1, g2) = (
            (1.0 - self.mix).sqrt() * MIX * 1.2,
            self.mix.sqrt() * MIX * 1.2,
        );
        // The JP-8's HPF is a fixed four-position affair; here a smooth 20 Hz .. 2 kHz sweep.
        let hp_hz = 20.0 * (100f32).powf(self.hpf);
        let hp_on = self.hpf > 0.001;
        let res24 = self.resonance * 0.97;
        let res12 = self.resonance * 0.95;
        let mut start = 0;
        while start < n {
            let len = (n - start).min(CONTROL);
            let step = self.arp.step(len, sr);
            if let Some(pitch) = step.off {
                self.voice_off(pitch);
            }
            if let Some((pitch, velocity)) = step.on {
                self.voice_on(pitch, velocity);
            }
            let bend = self.wheels.tick();
            let fade = if self.lfo_delay > 0.0 {
                (self.lfo_time / self.lfo_delay).min(1.0)
            } else {
                1.0
            };
            let lfo = self.lfo() * fade;
            self.lfo_time += len as f32 / sr;
            let vca_lfo = 1.0 - self.lfo_vca * 0.5 * (1.0 - lfo);
            let gain = out * vca_lfo;
            let pitch_lfo = lfo * self.pitch_lfo * 2.0;

            for v in self.voices.iter_mut() {
                if !v.env2.is_active() {
                    continue;
                }
                // Control-rate values from the envelopes' current levels.
                let e1 = v.env1.next();
                let pitch = v.glide.next() + v.spread + bend;
                let wander = v.wander.next() * self.slop;
                let penv = e1 * self.pitch_env * PITCH_ENV_SEMIS;
                let (pm1, pm2) = match self.pitch_dest {
                    0 => (penv, 0.0),
                    1 => (0.0, penv),
                    _ => (penv, penv),
                };
                let s1 = pitch + self.v1_range + v.tune[0] + wander * 0.06 + pitch_lfo + pm1;
                let v2_base = if self.v2_low { -48.0 } else { 0.0 };
                let s2 = pitch + self.v2_range + self.v2_fine + v.tune[1] - wander * 0.06
                    + pitch_lfo
                    + pm2
                    + v2_base;
                let hz1 = midi_to_hz(s1);
                v.v2.set_freq(midi_to_hz(s2), sr);
                let pwm_src = if self.pwm_env { e1 } else { lfo };
                let pw = (0.5 - 0.45 * self.pw + self.pwm * 0.4 * pwm_src).clamp(0.05, 0.95);
                // VCO-1's Square is its pulse held at 50 %.
                v.v1.pw = if self.v1_wave == 3 { 0.5 } else { pw };
                v.v2.pw = pw;
                let fenv = if self.env2_to_filter { v.e2_value } else { e1 };
                let oct = self.env_amt * fenv * ENV_OCT
                    + self.kbd * (pitch - 60.0) / 12.0
                    + lfo * self.lfo_filter * 3.0
                    + v.cut_off
                    + wander * 0.1
                    - self.vel_filter * VEL_FILTER_OCT * (1.0 - v.velocity);
                let fc = self.cutoff * oct.clamp(-12.0, 12.0).exp2();
                if self.slope24 {
                    v.lp24.set(fc, res24, sr);
                } else {
                    v.lp12.set(fc, res12, sr);
                }
                if hp_on {
                    v.hp.set(hp_hz, sr);
                }
                let vel = 1.0 - self.vel_sens * (1.0 - v.velocity);
                for i in start..start + len {
                    // VCO-2 first: it drives cross mod and is the sync master.
                    let o2 = v.v2.next();
                    let w2 = match self.v2_wave {
                        0 => (v.v2.phase() * std::f32::consts::TAU).sin(),
                        2 => o2.pulse,
                        3 => white(&mut v.noise),
                        _ => o2.saw,
                    };
                    let xm = if self.cross_mod > 0.0 {
                        (w2 * self.cross_mod * 3.0).exp2()
                    } else {
                        1.0
                    };
                    v.v1.set_freq(hz1 * xm, sr);
                    if self.sync {
                        if let Some(f) = o2.wrapped {
                            v.v1.sync(f);
                        }
                    }
                    let o1 = v.v1.next();
                    let w1 = match self.v1_wave {
                        0 => o1.tri,
                        2 => o1.pulse,
                        3 => o1.pulse,
                        _ => o1.saw,
                    };
                    let mut x = v.dc.process(w1 * g1 + w2 * g2);
                    if hp_on {
                        x = v.hp.highpass(x);
                    }
                    let y = if self.slope24 {
                        v.lp24.process(x)
                    } else {
                        v.lp12.process(x).low
                    };
                    v.e2_value = v.env2.next();
                    let s = y * v.e2_value * vel * gain;
                    left[i] += s * v.pan[0];
                    right[i] += s * v.pan[1];
                }
                // Env-1 advanced once above; keep it in step with the samples.
                for _ in 1..len {
                    v.env1.next();
                }
            }
            start += len;
        }
    }
}

static PRESETS: &[Preset] = &[
    Preset {
        name: "Jupiter Pad",
        tags: &["pad", "lush", "80s", "warm", "classic"],
        params: &[
            ("vel_sens", 0.2),
            ("v2_fine", 10.0),
            ("cutoff", 1_400.0),
            ("env_amt", 0.2),
            ("e1_attack", 1.0),
            ("e1_sustain", 0.7),
            ("e2_attack", 0.8),
            ("e2_release", 1.8),
            ("lfo_rate", 4.8),
            ("lfo_delay", 1.0),
            ("pitch_lfo", 0.04),
            ("pitch_dest", 2.0),
            ("spread", 0.8),
            ("slop", 0.4),
        ],
    },
    Preset {
        name: "Poly Brass",
        tags: &["brass", "80s", "bright", "poly"],
        params: &[
            ("vel_sens", 0.3),
            ("v2_fine", 7.0),
            ("cutoff", 500.0),
            ("resonance", 0.1),
            ("env_amt", 0.55),
            ("e1_attack", 0.08),
            ("e1_decay", 0.9),
            ("e1_sustain", 0.55),
            ("e2_attack", 0.03),
            ("e2_sustain", 1.0),
            ("vel_filter", 0.5),
        ],
    },
    Preset {
        name: "Silk Strings",
        tags: &["strings", "lush", "slow", "vintage"],
        params: &[
            ("vel_sens", 0.2),
            ("v1_wave", 2.0),
            ("v2_fine", 12.0),
            ("pw", 0.3),
            ("pwm", 0.5),
            ("lfo_rate", 0.8),
            ("hpf", 0.3),
            ("cutoff", 3_000.0),
            ("slope", 0.0),
            ("env_amt", 0.1),
            ("e2_attack", 0.5),
            ("e2_release", 1.4),
            ("spread", 0.9),
            ("slop", 0.5),
        ],
    },
    Preset {
        name: "Sync Sweep Lead",
        tags: &["lead", "sync", "aggressive", "80s"],
        params: &[
            ("vel_sens", 0.3),
            ("sync", 1.0),
            ("v1_range", 2.0),
            ("mix", 0.0),
            ("pitch_env", 0.35),
            ("pitch_dest", 0.0),
            ("e1_decay", 1.0),
            ("e1_sustain", 0.1),
            ("cutoff", 3_500.0),
            ("resonance", 0.2),
            ("env_amt", 0.15),
            ("glide", 0.05),
        ],
    },
    Preset {
        name: "Cross-Mod Bell",
        tags: &["bell", "metallic", "cross-mod", "fm"],
        params: &[
            ("vel_sens", 0.4),
            ("v1_wave", 0.0),
            ("v2_wave", 0.0),
            ("v2_range", 3.0),
            ("v2_fine", 0.0),
            ("cross_mod", 0.45),
            ("mix", 0.0),
            ("cutoff", 5_000.0),
            ("env_amt", 0.1),
            ("e2_attack", 0.001),
            ("e2_decay", 2.2),
            ("e2_sustain", 0.0),
            ("e2_release", 1.5),
            ("e2_key", 1.0),
        ],
    },
    Preset {
        name: "Arp Sequence",
        tags: &["arp", "sequence", "pluck", "80s"],
        params: &[
            ("arp", 3.0),
            ("arp_range", 1.0),
            ("arp_rate", 3.0),
            ("arp_gate", 0.6),
            ("v1_wave", 2.0),
            ("pw", 0.4),
            ("cutoff", 700.0),
            ("resonance", 0.4),
            ("env_amt", 0.5),
            ("e1_decay", 0.25),
            ("e1_sustain", 0.0),
            ("e2_decay", 0.3),
            ("e2_sustain", 0.4),
            ("e2_release", 0.15),
        ],
    },
    Preset {
        name: "Unison Bass",
        tags: &["bass", "unison", "fat", "mono"],
        params: &[
            ("unison", 1.0),
            ("unison_detune", 0.3),
            ("gain", 2.0),
            ("v1_range", 0.0),
            ("v2_range", 0.0),
            ("v1_wave", 3.0),
            ("cutoff", 300.0),
            ("resonance", 0.3),
            ("env_amt", 0.55),
            ("e1_decay", 0.35),
            ("e1_sustain", 0.1),
            ("e2_sustain", 0.8),
            ("e2_release", 0.12),
            ("glide", 0.03),
            ("spread", 0.2),
            ("vel_filter", 0.4),
        ],
    },
    Preset {
        name: "Synth Stab",
        tags: &["stab", "chord", "house", "percussive"],
        params: &[
            ("vel_sens", 0.4),
            ("v2_range", 2.0),
            ("v2_fine", 5.0),
            ("cutoff", 900.0),
            ("resonance", 0.45),
            ("env_amt", 0.5),
            ("e1_decay", 0.3),
            ("e1_sustain", 0.0),
            ("e2_decay", 0.4),
            ("e2_sustain", 0.0),
            ("e2_release", 0.2),
            ("vel_filter", 0.4),
        ],
    },
    Preset {
        name: "Glass Keys",
        tags: &["keys", "glassy", "bright", "soft"],
        params: &[
            ("vel_sens", 0.5),
            ("v1_wave", 0.0),
            ("v2_wave", 2.0),
            ("v2_range", 2.0),
            ("pw", 0.6),
            ("mix", 0.4),
            ("hpf", 0.35),
            ("cutoff", 2_200.0),
            ("slope", 0.0),
            ("env_amt", 0.3),
            ("e1_decay", 1.0),
            ("e1_sustain", 0.2),
            ("e2_decay", 1.8),
            ("e2_sustain", 0.2),
            ("e2_release", 0.6),
            ("e2_key", 1.0),
            ("vel_filter", 0.5),
        ],
    },
    Preset {
        name: "Resonant Sweep Pad",
        tags: &["pad", "sweep", "resonant", "movement"],
        params: &[
            ("vel_sens", 0.2),
            ("v2_fine", 9.0),
            ("cutoff", 400.0),
            ("resonance", 0.65),
            ("env_amt", 0.45),
            ("env_src", 0.0),
            ("e1_attack", 2.5),
            ("e1_decay", 3.0),
            ("e1_sustain", 0.3),
            ("e2_attack", 0.6),
            ("e2_release", 1.8),
            ("lfo_rate", 0.25),
            ("lfo_filter", 0.15),
            ("spread", 1.0),
        ],
    },
    Preset {
        name: "Sine Choir",
        tags: &["pad", "choir", "soft", "airy"],
        params: &[
            ("vel_sens", 0.2),
            ("v2_wave", 0.0),
            ("v2_range", 2.0),
            ("v1_wave", 0.0),
            ("mix", 0.6),
            ("cutoff", 1_800.0),
            ("slope", 0.0),
            ("resonance", 0.3),
            ("env_amt", 0.05),
            ("e2_attack", 0.7),
            ("e2_release", 1.6),
            ("lfo_rate", 5.2),
            ("lfo_delay", 0.6),
            ("pitch_lfo", 0.05),
            ("pitch_dest", 2.0),
            ("spread", 0.7),
        ],
    },
    Preset {
        name: "PWM Lead",
        tags: &["lead", "pwm", "solo", "vintage"],
        params: &[
            ("vel_sens", 0.3),
            ("v1_wave", 2.0),
            ("v2_wave", 2.0),
            ("pw", 0.4),
            ("pwm", 0.6),
            ("pwm_src", 0.0),
            ("lfo_rate", 3.0),
            ("cutoff", 1_600.0),
            ("resonance", 0.3),
            ("env_amt", 0.3),
            ("glide", 0.1),
            ("lfo_delay", 0.5),
        ],
    },
    Preset {
        name: "Noise Sweep",
        tags: &["fx", "noise", "sweep", "riser"],
        params: &[
            ("v2_wave", 3.0),
            ("mix", 1.0),
            ("cutoff", 300.0),
            ("resonance", 0.7),
            ("env_amt", 0.8),
            ("e1_attack", 3.0),
            ("e1_decay", 2.0),
            ("e1_sustain", 0.2),
            ("e2_attack", 0.5),
            ("e2_release", 1.5),
            ("lfo_rate", 0.3),
            ("lfo_filter", 0.2),
        ],
    },
    Preset {
        name: "Env Pluck",
        tags: &["pluck", "percussive", "funk", "bright"],
        params: &[
            ("vel_sens", 0.5),
            ("v1_wave", 2.0),
            ("pw", 0.7),
            ("pwm", 0.4),
            ("pwm_src", 1.0),
            ("cutoff", 600.0),
            ("resonance", 0.35),
            ("env_amt", 0.6),
            ("e1_decay", 0.25),
            ("e1_sustain", 0.0),
            ("e1_key", 1.0),
            ("e2_decay", 0.5),
            ("e2_sustain", 0.0),
            ("e2_release", 0.15),
            ("vel_filter", 0.6),
        ],
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0f32, |m, v| m.max(v.abs()))
    }

    fn render(s: &mut Jupiter, n: usize) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
        s.render(&mut l, &mut r);
        (l, r)
    }

    fn brightness(x: &[f32]) -> f32 {
        let e: f32 = x.iter().map(|v| v * v).sum();
        let d: f32 = x.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum();
        d / e.max(1e-12)
    }

    fn quiet(s: &mut Jupiter) {
        s.set_param("slop", 0.0);
        s.set_param("spread", 0.0);
    }

    #[test]
    fn a_note_makes_sound_and_release_ends_it() {
        let mut s = Jupiter::new(48_000.0);
        s.note_on(60, 1.0);
        let (l, r) = render(&mut s, 9_600);
        assert!(l.iter().chain(&r).all(|x| x.is_finite()));
        let p = peak(&l).max(peak(&r));
        assert!(p > 0.1 && p < 0.9, "peak {p}");
        s.note_off(60);
        for _ in 0..6 {
            render(&mut s, 9_600);
        }
        let (l, r) = render(&mut s, 4_800);
        assert!(peak(&l).max(peak(&r)) < 1e-3);
    }

    #[test]
    fn renders_are_reproducible_and_independent_of_block_size() {
        let play = |block: usize| {
            let mut s = Jupiter::new(48_000.0);
            s.set_param("slop", 1.0);
            s.set_param("cross_mod", 0.3);
            for p in [48, 55, 60, 64] {
                s.note_on(p, 0.9);
            }
            let mut out = Vec::new();
            let (mut l, mut r) = (vec![0.0; block], vec![0.0; block]);
            while out.len() < 24_000 {
                l.fill(0.0);
                r.fill(0.0);
                s.render(&mut l, &mut r);
                out.extend(l.iter().zip(&r).map(|(a, b)| a + b));
            }
            out.truncate(24_000);
            out
        };
        let a = play(512);
        assert_eq!(a, play(512));
        // Control periods split at block edges; any multiple of the period renders the same.
        assert_eq!(a, play(64));
    }

    #[test]
    fn slope_cross_mod_sync_and_hpf_each_change_the_tone() {
        let tone = |id: &str, v: f32| {
            let mut s = Jupiter::new(48_000.0);
            quiet(&mut s);
            s.set_param("env_amt", 0.0);
            s.set_param("cutoff", 1_500.0);
            s.set_param("v2_range", 2.0);
            s.set_param(id, v);
            s.note_on(48, 1.0);
            render(&mut s, 9_600).0
        };
        let base = tone("gain", 0.0);
        assert!(
            brightness(&tone("slope", 0.0)[4_800..]) > brightness(&base[4_800..]),
            "12 dB is brighter than 24 dB"
        );
        for (id, v) in [("cross_mod", 0.6), ("sync", 1.0), ("hpf", 0.6)] {
            let diff: f32 = base
                .iter()
                .zip(&tone(id, v))
                .map(|(a, b)| (a - b).abs())
                .sum();
            assert!(diff > 10.0, "{id} made no difference ({diff})");
        }
    }

    #[test]
    fn key_follow_shortens_high_notes() {
        let tail = |key: f32, pitch: u8| {
            let mut s = Jupiter::new(48_000.0);
            quiet(&mut s);
            s.set_param("e2_decay", 1.0);
            s.set_param("e2_sustain", 0.0);
            s.set_param("e2_key", key);
            s.note_on(pitch, 1.0);
            render(&mut s, 24_000);
            peak(&render(&mut s, 4_800).0)
        };
        assert!(
            tail(1.0, 96) < 0.5 * tail(0.0, 96),
            "key follow decays high notes faster"
        );
    }

    #[test]
    fn the_lfo_delay_fades_vibrato_in() {
        let mut s = Jupiter::new(48_000.0);
        s.set_param("lfo_delay", 2.0);
        s.note_on(60, 1.0);
        render(&mut s, 4_800);
        assert!(s.lfo_time > 0.09 && s.lfo_time < 0.11);
    }

    #[test]
    fn the_arpeggiator_plays_one_key_at_a_time() {
        let mut s = Jupiter::new(48_000.0);
        s.set_param("arp", 1.0);
        s.set_tempo(120.0);
        for p in [60, 64, 67] {
            s.note_on(p, 1.0);
        }
        render(&mut s, 1_000);
        let sounding = s.voices.iter().filter(|v| v.held).count();
        assert_eq!(sounding, 1);
        let (l, _) = render(&mut s, 12_000);
        assert!(peak(&l) > 0.05);
        for p in [60, 64, 67] {
            s.note_off(p);
        }
        for _ in 0..6 {
            render(&mut s, 9_600);
        }
        assert!(peak(&render(&mut s, 4_800).0) < 1e-3);
    }

    #[test]
    fn full_resonance_and_cross_mod_stay_finite() {
        for slope in [0.0, 1.0] {
            let mut s = Jupiter::new(48_000.0);
            for (id, v) in [
                ("slope", slope),
                ("resonance", 1.0),
                ("cross_mod", 1.0),
                ("sync", 1.0),
                ("env_amt", 1.0),
                ("pitch_env", 1.0),
                ("lfo_filter", 1.0),
                ("lfo_rate", 30.0),
            ] {
                s.set_param(id, v);
            }
            for p in [24, 48, 72, 96, 108] {
                s.note_on(p, 1.0);
            }
            let (l, r) = render(&mut s, 48_000);
            assert!(l.iter().chain(&r).all(|x| x.is_finite()), "slope {slope}");
            assert!(peak(&l).max(peak(&r)) < 2.0, "slope {slope}");
        }
    }

    #[test]
    fn unison_stacks_every_voice_and_returns_to_the_held_note() {
        let mut s = Jupiter::new(48_000.0);
        s.set_param("unison", 1.0);
        s.note_on(48, 1.0);
        s.note_on(55, 1.0);
        assert!(s.voices.iter().all(|v| v.pitch == 55 && v.env2.is_active()));
        s.note_off(55);
        assert!(s.voices.iter().all(|v| v.pitch == 48 && v.held));
        s.note_off(48);
        assert!(s.voices.iter().all(|v| !v.held));
    }

    #[test]
    fn wheels_bend_the_pitch_and_stay_in_range() {
        let mut s = Jupiter::new(48_000.0);
        quiet(&mut s);
        s.set_param("v2_fine", 0.0);
        crate::wheels::test_util::check_wheels(&mut s, 57, 0.9);
    }

    #[test]
    fn presets_are_valid_tagged_and_a_chord_stays_in_range() {
        assert!((12..=16).contains(&PRESETS.len()));
        for preset in PRESETS {
            assert!(!preset.tags.is_empty(), "{}", preset.name);
            let mut s = Jupiter::new(48_000.0);
            for &(id, value) in preset.params {
                let p = INFO.params.iter().find(|p| p.id == id);
                let p = p.unwrap_or_else(|| panic!("{}: unknown param {id}", preset.name));
                assert!(value >= p.min && value <= p.max, "{}: {id}", preset.name);
                s.set_param(id, value);
            }
            for pitch in [48, 55, 60, 64, 67] {
                s.note_on(pitch, 1.0);
            }
            let (l, r) = render(&mut s, 12_000);
            assert!(l.iter().chain(&r).all(|x| x.is_finite()), "{}", preset.name);
            let p = peak(&l).max(peak(&r));
            assert!(p > 0.03 && p < 1.0, "{}: peak {p}", preset.name);
        }
    }

    #[test]
    fn mono_and_legato_play_one_voice_and_return_to_held_keys() {
        for mode in [1.0, 2.0] {
            let mut s = Jupiter::new(48_000.0);
            s.set_param("voice_mode", mode);
            s.note_on(60, 1.0);
            s.note_on(64, 1.0);
            s.note_on(67, 1.0);
            let sounding = |s: &Jupiter| s.voices.iter().filter(|v| v.held).count();
            assert_eq!(sounding(&s), 1, "mode {mode}");
            assert_eq!(s.voices[0].pitch, 67, "the newest key sounds");
            s.note_off(67);
            assert_eq!(sounding(&s), 1, "mode {mode}");
            assert_eq!(
                s.voices[0].pitch, 64,
                "returns to the latest key still held"
            );
            s.note_off(60);
            assert_eq!(
                s.voices[0].pitch, 64,
                "a lower key coming up changes nothing"
            );
            s.note_off(64);
            assert_eq!(sounding(&s), 0, "mode {mode}");
        }
    }

    #[test]
    fn legato_moves_the_held_note_to_the_new_key() {
        let mut s = Jupiter::new(48_000.0);
        s.set_param("voice_mode", 2.0);
        s.note_on(60, 1.0);
        let (mut l, mut r) = (vec![0.0; 4_800], vec![0.0; 4_800]);
        s.render(&mut l, &mut r);
        s.note_on(64, 1.0);
        assert_eq!(s.voices[0].pitch, 64);
        assert_eq!(s.voices.iter().filter(|v| v.held).count(), 1);
    }

    #[test]
    fn poly_is_the_default_and_plays_chords() {
        let mut s = Jupiter::new(48_000.0);
        s.note_on(60, 1.0);
        s.note_on(64, 1.0);
        assert_eq!(s.voices.iter().filter(|v| v.held).count(), 2);
    }
}
