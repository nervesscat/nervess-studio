//! Yamaha CS-80-style polysynth: eight voices, each with two complete layers (Channel I and
//! Channel II) mixed together. A layer is a VCO (saw, pulse with its own PWM, sine, noise), a
//! resonant 12 dB high-pass into a resonant 12 dB low-pass, a filter envelope that runs from an
//! initial level to an attack level and decays away (the CS-80's IL / AL envelope), and an amp
//! ADSR. Shared: a sub-oscillator LFO into pitch, filter and amp; the ring modulator with its
//! own attack/decay sweep; Brilliance and Resonance masters; touch (velocity) into brilliance
//! and level; portamento; a slop control for per-voice detune and drift; layer stereo spread.

use crate::wheels::{self, Wheels};
use studio_device::{
    db_to_gain, midi_to_hz, DeviceInfo, DeviceRole, Instrument, ParamInfo, Preset, Unit,
};
use studio_dsp::{Adsr, Drift, Glide, Svf, Vco};

/// The params of both channels, then the shared ones. One macro so the two channels can never
/// drift apart in what they offer.
macro_rules! cs80_params {
    ($(($p:literal, $osc:literal, $filt:literal, $fenv:literal, $aenv:literal, $lvl:expr)),*) => {
        &[
            $(
                ParamInfo::choice(concat!($p, "feet"), "Feet", &["16'", "8'", "4'"], 1).group($osc),
                ParamInfo::new(concat!($p, "fine"), "Fine", -50.0, 50.0, 0.0, Unit::Cents).group($osc),
                ParamInfo::new(concat!($p, "saw"), "Saw", 0.0, 1.0, 1.0, Unit::Toggle).group($osc),
                ParamInfo::new(concat!($p, "pulse"), "Square", 0.0, 1.0, 0.0, Unit::Toggle).group($osc),
                ParamInfo::new(concat!($p, "pw"), "Pulse Width", 0.0, 1.0, 0.5, Unit::Normal).group($osc),
                ParamInfo::new(concat!($p, "pwm"), "PWM", 0.0, 1.0, 0.0, Unit::Normal).group($osc),
                ParamInfo::new(concat!($p, "pwm_rate"), "PWM Speed", 0.1, 12.0, 1.5, Unit::Hz).group($osc),
                ParamInfo::new(concat!($p, "sine"), "Sine", 0.0, 1.0, 0.0, Unit::Normal).group($osc),
                ParamInfo::new(concat!($p, "noise"), "Noise", 0.0, 1.0, 0.0, Unit::Normal).group($osc),
                ParamInfo::new(concat!($p, "hpf"), "High-Pass", 20.0, 8_000.0, 20.0, Unit::Hz).group($filt),
                ParamInfo::new(concat!($p, "hpf_res"), "HP Res", 0.0, 1.0, 0.0, Unit::Normal).group($filt),
                ParamInfo::new(concat!($p, "lpf"), "Low-Pass", 40.0, 18_000.0, 2_500.0, Unit::Hz).group($filt),
                ParamInfo::new(concat!($p, "lpf_res"), "LP Res", 0.0, 1.0, 0.1, Unit::Normal).group($filt),
                ParamInfo::new(concat!($p, "env_amt"), "Env Amount", 0.0, 1.0, 0.4, Unit::Normal).group($filt),
                ParamInfo::new(concat!($p, "f_il"), "Initial Level", 0.0, 1.0, 0.0, Unit::Normal).group($fenv),
                ParamInfo::new(concat!($p, "f_al"), "Attack Level", 0.0, 1.0, 1.0, Unit::Normal).group($fenv),
                ParamInfo::new(concat!($p, "f_attack"), "Attack", 0.001, 10.0, 0.01, Unit::Seconds).group($fenv),
                ParamInfo::new(concat!($p, "f_decay"), "Decay", 0.005, 10.0, 0.8, Unit::Seconds).group($fenv),
                ParamInfo::new(concat!($p, "f_release"), "Release", 0.005, 10.0, 0.4, Unit::Seconds).group($fenv),
                ParamInfo::new(concat!($p, "attack"), "Attack", 0.001, 10.0, 0.005, Unit::Seconds).group($aenv),
                ParamInfo::new(concat!($p, "decay"), "Decay", 0.005, 10.0, 0.5, Unit::Seconds).group($aenv),
                ParamInfo::new(concat!($p, "sustain"), "Sustain", 0.0, 1.0, 0.9, Unit::Normal).group($aenv),
                ParamInfo::new(concat!($p, "release"), "Release", 0.005, 10.0, 0.4, Unit::Seconds).group($aenv),
                ParamInfo::new(concat!($p, "level"), "Level", 0.0, 1.0, $lvl, Unit::Normal).group($aenv),
            )*
            ParamInfo::new("detune", "Detune", 0.0, 1.0, 0.15, Unit::Normal).group("Voice"),
            ParamInfo::new("brilliance", "Brilliance", -1.0, 1.0, 0.0, Unit::Normal).group("Voice"),
            ParamInfo::new("resonance", "Resonance", 0.0, 1.0, 0.0, Unit::Normal).group("Voice"),
            ParamInfo::new("touch_brill", "Touch Brilliance", 0.0, 1.0, 0.3, Unit::Normal).group("Voice"),
            ParamInfo::new("touch_level", "Touch Level", 0.0, 1.0, 0.3, Unit::Normal).group("Voice"),
            ParamInfo::new("lfo_rate", "Speed", 0.05, 30.0, 5.5, Unit::Hz).group("Sub Osc"),
            ParamInfo::choice("lfo_wave", "Wave", &["Sine", "Square", "Saw Up", "Saw Down", "S/H"], 0)
                .group("Sub Osc"),
            ParamInfo::new("lfo_vco", "VCO", 0.0, 1.0, 0.0, Unit::Normal).group("Sub Osc"),
            ParamInfo::new("lfo_vcf", "VCF", 0.0, 1.0, 0.0, Unit::Normal).group("Sub Osc"),
            ParamInfo::new("lfo_vca", "VCA", 0.0, 1.0, 0.0, Unit::Normal).group("Sub Osc"),
            ParamInfo::new("ring_depth", "Depth", 0.0, 1.0, 0.0, Unit::Normal).group("Ring Mod"),
            ParamInfo::new("ring_speed", "Speed", 1.0, 2_000.0, 120.0, Unit::Hz).group("Ring Mod"),
            ParamInfo::new("ring_attack", "Attack", 0.001, 5.0, 0.001, Unit::Seconds).group("Ring Mod"),
            ParamInfo::new("ring_decay", "Decay", 0.005, 5.0, 1.0, Unit::Seconds).group("Ring Mod"),
            ParamInfo::new("glide", "Portamento", 0.0, 2.0, 0.0, Unit::Seconds).group("Performance"),
            ParamInfo::new("stereo", "Layer Spread", 0.0, 1.0, 0.3, Unit::Normal).group("Performance"),
            ParamInfo::new("slop", "Slop", 0.0, 1.0, 0.3, Unit::Normal).group("Performance"),
            ParamInfo::new("gain", "Gain", -48.0, 12.0, 0.0, Unit::Db),
            wheels::BEND_RANGE,
            wheels::WHEEL_VIB,
        ]
    };
}

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "synth.cs80",
    name: "CS-80",
    role: DeviceRole::Instrument,
    category: "Analog",
    description: "CS-80-style 8-voice poly with two full layers per voice: VCO (saw, square \
                  with PWM, sine, noise), resonant high-pass into low-pass, IL/AL filter \
                  envelope and ADSR per layer; sub-osc LFO, sweeping ring modulator, touch \
                  brilliance. Brass, pads, bells, expressive leads.",
    params: cs80_params!(
        ("i_", "I Osc", "I Filter", "I Filter Env", "I Amp Env", 1.0),
        (
            "ii_",
            "II Osc",
            "II Filter",
            "II Filter Env",
            "II Amp Env",
            0.0
        )
    ),
};

const VOICES: usize = 8;
/// Pitch, pulse width and filter coefficients are updated every `CONTROL` samples.
const CONTROL: usize = 8;
const MIX: f32 = 0.35;
const OUT: f32 = 0.36;
/// Octaves of filter sweep at full envelope amount, and of the brilliance master.
const ENV_OCT: f32 = 6.0;
const BRILL_OCT: f32 = 3.0;
/// How far the filters close for the softest note at full touch brilliance.
const TOUCH_OCT: f32 = 2.5;
/// Max detune between the channels (semitones) at full `detune`.
const DETUNE_SEMIS: f32 = 0.3;
const DRIFT_HZ: f32 = 0.3;

/// One channel's settings.
#[derive(Clone, Copy)]
struct Channel {
    transpose: f32,
    fine: f32,
    saw: bool,
    pulse: bool,
    pw: f32,
    pwm: f32,
    pwm_inc: f32,
    sine: f32,
    noise: f32,
    hpf: f32,
    hpf_res: f32,
    lpf: f32,
    lpf_res: f32,
    env_amt: f32,
    il: f32,
    al: f32,
    f_times: [f32; 3],
    amp: [f32; 4],
    level: f32,
}

impl Default for Channel {
    fn default() -> Self {
        Self {
            transpose: 0.0,
            fine: 0.0,
            saw: true,
            pulse: false,
            pw: 0.5,
            pwm: 0.0,
            pwm_inc: 0.0,
            sine: 0.0,
            noise: 0.0,
            hpf: 20.0,
            hpf_res: 0.0,
            lpf: 2_500.0,
            lpf_res: 0.1,
            env_amt: 0.4,
            il: 0.0,
            al: 1.0,
            f_times: [0.01, 0.8, 0.4],
            amp: [0.005, 0.5, 0.9, 0.4],
            level: 1.0,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Idle,
    Attack,
    Decay,
    Release,
}

/// The CS-80's filter envelope: from the initial level to the attack level over the attack
/// time, then a decay to zero; on release it falls to zero at the release rate.
#[derive(Clone)]
struct IlAlEnv {
    stage: Stage,
    value: f32,
    from: f32,
    to: f32,
    t: f32,
    attack_step: f32,
    decay_coef: f32,
    release_coef: f32,
}

impl Default for IlAlEnv {
    fn default() -> Self {
        Self {
            stage: Stage::Idle,
            value: 0.0,
            from: 0.0,
            to: 1.0,
            t: 0.0,
            attack_step: 1.0,
            decay_coef: 0.0,
            release_coef: 0.0,
        }
    }
}

fn coef(seconds: f32, rate: f32) -> f32 {
    (-9.21 / (seconds.max(0.001) * rate)).exp()
}

impl IlAlEnv {
    /// Times in seconds; `rate` is how often `next` is called.
    fn set(&mut self, [a, d, r]: [f32; 3], rate: f32) {
        self.attack_step = 1.0 / (a.max(0.0005) * rate);
        self.decay_coef = coef(d, rate);
        self.release_coef = coef(r, rate);
    }

    fn gate_on(&mut self, il: f32, al: f32) {
        self.from = il;
        self.to = al;
        self.value = il;
        self.t = 0.0;
        self.stage = Stage::Attack;
    }

    fn gate_off(&mut self) {
        if self.stage != Stage::Idle {
            self.stage = Stage::Release;
        }
    }

    #[inline]
    fn next(&mut self) -> f32 {
        match self.stage {
            Stage::Idle => {}
            Stage::Attack => {
                self.t += self.attack_step;
                if self.t >= 1.0 {
                    self.t = 1.0;
                    self.stage = Stage::Decay;
                }
                self.value = self.from + (self.to - self.from) * self.t;
            }
            Stage::Decay => self.value *= self.decay_coef,
            Stage::Release => {
                self.value *= self.release_coef;
                if self.value < 1e-4 {
                    self.value = 0.0;
                    self.stage = Stage::Idle;
                }
            }
        }
        self.value
    }
}

/// One channel of one voice.
#[derive(Clone)]
struct Layer {
    vco: Vco,
    hp: Svf,
    lp: Svf,
    fenv: IlAlEnv,
    aenv: Adsr,
    pwm_phase: f32,
    fenv_value: f32,
}

impl Default for Layer {
    fn default() -> Self {
        Self {
            vco: Vco::default(),
            hp: Svf::default(),
            lp: Svf::default(),
            fenv: IlAlEnv::default(),
            aenv: Adsr::default(),
            pwm_phase: 0.0,
            fenv_value: 0.0,
        }
    }
}

struct Voice {
    pitch: u8,
    velocity: f32,
    age: u64,
    held: bool,
    glide: Glide,
    layers: [Layer; 2],
    ring_env: Adsr,
    ring_value: f32,
    /// Slop: fixed per-voice offsets (semitones per channel, filter octaves) and a slow wander.
    tune: [f32; 2],
    cut_off: f32,
    wander: Drift,
    wander_value: f32,
    counter: usize,
}

impl Voice {
    fn active(&self) -> bool {
        self.layers.iter().any(|l| l.aenv.is_active())
    }
}

pub struct Cs80 {
    sr: f32,
    voices: Vec<Voice>,
    clock: u64,
    rng: u32,
    noise_state: u32,
    ch: [Channel; 2],
    detune: f32,
    brilliance: f32,
    resonance: f32,
    touch_brill: f32,
    touch_level: f32,
    lfo_inc: f32,
    lfo_phase: f32,
    lfo_wave: u8,
    lfo_hold: f32,
    lfo_depth: [f32; 3],
    ring_depth: f32,
    ring_inc: f32,
    ring_phase: f32,
    ring_times: [f32; 2],
    glide_time: f32,
    stereo: f32,
    slop: f32,
    gain: f32,
    wheels: Wheels,
}

impl Cs80 {
    pub fn new(sample_rate: f32) -> Self {
        let control_rate = sample_rate / CONTROL as f32;
        let voices = (0..VOICES)
            .map(|i| {
                let mut wander = Drift::new(0xC580_0001 + 104_729 * i as u32);
                wander.set_rate(DRIFT_HZ * (0.8 + 0.06 * i as f32), control_rate);
                Voice {
                    pitch: 60,
                    velocity: 0.0,
                    age: 0,
                    held: false,
                    glide: Glide::new(60.0),
                    layers: [Layer::default(), Layer::default()],
                    ring_env: Adsr::default(),
                    ring_value: 0.0,
                    tune: [0.0; 2],
                    cut_off: 0.0,
                    wander,
                    wander_value: 0.0,
                    counter: 0,
                }
            })
            .collect();
        let mut s = Self {
            sr: sample_rate,
            voices,
            clock: 0,
            rng: 0xC580_1977,
            noise_state: 0x1977_C580,
            ch: [Channel::default(); 2],
            detune: 0.15,
            brilliance: 0.0,
            resonance: 0.0,
            touch_brill: 0.3,
            touch_level: 0.3,
            lfo_inc: 0.0,
            lfo_phase: 0.0,
            lfo_wave: 0,
            lfo_hold: 0.0,
            lfo_depth: [0.0; 3],
            ring_depth: 0.0,
            ring_inc: 0.0,
            ring_phase: 0.0,
            ring_times: [0.001, 1.0],
            glide_time: 0.0,
            stereo: 0.3,
            slop: 0.3,
            gain: 1.0,
            wheels: Wheels::new(control_rate),
        };
        for p in INFO.params {
            s.set_param(p.id, p.default);
        }
        s
    }

    fn update_envs(&mut self) {
        let control_rate = self.sr / CONTROL as f32;
        let [ra, rd] = self.ring_times;
        for v in &mut self.voices {
            for (l, c) in v.layers.iter_mut().zip(&self.ch) {
                l.fenv.set(c.f_times, control_rate);
                let [a, d, s, r] = c.amp;
                l.aenv.set(a, d, s, r, self.sr);
            }
            v.ring_env.set(ra, rd, 0.0, rd, control_rate);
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

    #[inline]
    fn noise(&mut self) -> f32 {
        let mut x = self.noise_state;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.noise_state = x;
        (x >> 8) as f32 * (2.0 / 16_777_216.0) - 1.0
    }

    /// Advances the sub-oscillator by one control period; -1..1.
    fn lfo(&mut self) -> f32 {
        self.lfo_phase += self.lfo_inc;
        if self.lfo_phase >= 1.0 {
            self.lfo_phase -= 1.0;
            if self.lfo_wave == 4 {
                self.lfo_hold = self.noise();
            }
        }
        let p = self.lfo_phase;
        match self.lfo_wave {
            1 => {
                if p < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
            2 => 2.0 * p - 1.0,
            3 => 1.0 - 2.0 * p,
            4 => self.lfo_hold,
            _ => (p * std::f32::consts::TAU).sin(),
        }
    }

    fn set_channel(&mut self, c: usize, key: &str, value: f32) -> bool {
        let control_rate = self.sr / CONTROL as f32;
        let on = value >= 0.5;
        let ch = &mut self.ch[c];
        match key {
            "feet" => ch.transpose = (value.round().clamp(0.0, 2.0) - 1.0) * 12.0,
            "fine" => ch.fine = value.clamp(-50.0, 50.0) * 0.01,
            "saw" => ch.saw = on,
            "pulse" => ch.pulse = on,
            "pw" => ch.pw = value.clamp(0.0, 1.0),
            "pwm" => ch.pwm = value.clamp(0.0, 1.0),
            "pwm_rate" => ch.pwm_inc = value.clamp(0.1, 12.0) / control_rate,
            "sine" => ch.sine = value.clamp(0.0, 1.0),
            "noise" => ch.noise = value.clamp(0.0, 1.0),
            "hpf" => ch.hpf = value.clamp(20.0, 8_000.0),
            "hpf_res" => ch.hpf_res = value.clamp(0.0, 1.0),
            "lpf" => ch.lpf = value.clamp(40.0, 18_000.0),
            "lpf_res" => ch.lpf_res = value.clamp(0.0, 1.0),
            "env_amt" => ch.env_amt = value.clamp(0.0, 1.0),
            "f_il" => ch.il = value.clamp(0.0, 1.0),
            "f_al" => ch.al = value.clamp(0.0, 1.0),
            "f_attack" => ch.f_times[0] = value,
            "f_decay" => ch.f_times[1] = value,
            "f_release" => ch.f_times[2] = value,
            "attack" => ch.amp[0] = value,
            "decay" => ch.amp[1] = value,
            "sustain" => ch.amp[2] = value.clamp(0.0, 1.0),
            "release" => ch.amp[3] = value,
            "level" => ch.level = value.clamp(0.0, 1.0),
            _ => return false,
        }
        true
    }
}

/// Gentle, level-preserving saturation ahead of the filters.
#[inline]
fn soft(x: f32) -> f32 {
    x / (1.0 + x * x * 0.25).sqrt()
}

impl Instrument for Cs80 {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }

    fn set_param(&mut self, id: &str, value: f32) {
        let control_rate = self.sr / CONTROL as f32;
        if let Some((c, key)) = id
            .strip_prefix("ii_")
            .map(|k| (1, k))
            .or_else(|| id.strip_prefix("i_").map(|k| (0, k)))
        {
            let known = self.set_channel(c, key, value);
            if known
                && matches!(
                    key,
                    "f_attack"
                        | "f_decay"
                        | "f_release"
                        | "attack"
                        | "decay"
                        | "sustain"
                        | "release"
                )
            {
                self.update_envs();
            }
            return;
        }
        match id {
            "detune" => self.detune = value.clamp(0.0, 1.0),
            "brilliance" => self.brilliance = value.clamp(-1.0, 1.0),
            "resonance" => self.resonance = value.clamp(0.0, 1.0),
            "touch_brill" => self.touch_brill = value.clamp(0.0, 1.0),
            "touch_level" => self.touch_level = value.clamp(0.0, 1.0),
            "lfo_rate" => self.lfo_inc = value.clamp(0.05, 30.0) / control_rate,
            "lfo_wave" => self.lfo_wave = value.round().clamp(0.0, 4.0) as u8,
            "lfo_vco" => self.lfo_depth[0] = value.clamp(0.0, 1.0),
            "lfo_vcf" => self.lfo_depth[1] = value.clamp(0.0, 1.0),
            "lfo_vca" => self.lfo_depth[2] = value.clamp(0.0, 1.0),
            "ring_depth" => self.ring_depth = value.clamp(0.0, 1.0),
            "ring_speed" => self.ring_inc = value.clamp(1.0, 2_000.0) / self.sr,
            "ring_attack" => {
                self.ring_times[0] = value;
                self.update_envs();
            }
            "ring_decay" => {
                self.ring_times[1] = value;
                self.update_envs();
            }
            "glide" => {
                self.glide_time = value;
                for v in &mut self.voices {
                    v.glide.set_time(value, control_rate);
                }
            }
            "stereo" => self.stereo = value.clamp(0.0, 1.0),
            "slop" => self.slop = value.clamp(0.0, 1.0),
            "gain" => self.gain = db_to_gain(value),
            _ => {
                self.wheels.set_param(id, value);
            }
        }
    }

    fn note_on(&mut self, pitch: u8, velocity: f32) {
        self.clock += 1;
        let i = self
            .voices
            .iter()
            .position(|v| v.pitch == pitch && v.active())
            .or_else(|| self.voices.iter().position(|v| !v.active()))
            .unwrap_or_else(|| (0..VOICES).min_by_key(|&i| self.voices[i].age).unwrap_or(0));
        let tune = [self.rand() * self.slop * 0.1, self.rand() * self.slop * 0.1];
        let cut_off = self.rand() * self.slop * 0.15;
        let phases = [self.rand(), self.rand()];
        let glide = self.glide_time > 0.0;
        let ch = self.ch;
        let v = &mut self.voices[i];
        let first = !v.active();
        v.age = self.clock;
        v.pitch = pitch;
        v.velocity = velocity.clamp(0.0, 1.0);
        v.held = true;
        v.tune = tune;
        v.cut_off = cut_off;
        if first || !glide {
            v.glide.jump(pitch as f32);
        } else {
            v.glide.set_target(pitch as f32);
        }
        for ((l, c), phase) in v.layers.iter_mut().zip(&ch).zip(phases) {
            if first {
                l.vco.set_phase(phase);
                l.hp.reset();
                l.lp.reset();
            }
            l.fenv.gate_on(c.il, c.al);
            l.fenv_value = c.il;
            l.aenv.gate_on();
        }
        if first {
            v.counter = 0;
        }
        v.ring_env.gate_on();
    }

    fn note_off(&mut self, pitch: u8) {
        for v in self
            .voices
            .iter_mut()
            .filter(|v| v.pitch == pitch && v.held)
        {
            v.held = false;
            for l in &mut v.layers {
                l.fenv.gate_off();
                l.aenv.gate_off();
            }
        }
    }

    fn all_notes_off(&mut self) {
        for v in &mut self.voices {
            v.held = false;
            for l in &mut v.layers {
                l.fenv.gate_off();
                l.aenv.gate_off();
            }
        }
    }

    fn pitch_bend(&mut self, bend: f32) {
        self.wheels.set_bend(bend);
    }

    fn mod_wheel(&mut self, amount: f32) {
        self.wheels.set_wheel(amount);
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let sr = self.sr;
        let out = OUT * self.gain;
        let ch = self.ch;
        let norm = ch.map(|c| {
            if c.saw && c.pulse {
                std::f32::consts::FRAC_1_SQRT_2
            } else {
                1.0
            }
        });
        // Equal-power pan: channel I to the left, channel II to the right.
        let pans = [-self.stereo, self.stereo].map(|p| {
            let a = (p + 1.0) * std::f32::consts::FRAC_PI_4;
            [a.cos(), a.sin()]
        });
        let ring_depth = self.ring_depth;
        let mut bend = 0.0;
        let mut lfo = 0.0;
        let mut count = 0;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let control = count == 0;
            if control {
                bend = self.wheels.tick();
                lfo = self.lfo();
            }
            count = (count + 1) % CONTROL;
            let noise = self.noise();
            self.ring_phase += self.ring_inc;
            if self.ring_phase >= 1.0 {
                self.ring_phase -= 1.0;
            }
            let ring = (self.ring_phase * std::f32::consts::TAU).sin();
            let vca_lfo = 1.0 - self.lfo_depth[2] * 0.5 * (1.0 - lfo);

            let (mut sl, mut sr_) = (0.0, 0.0);
            for v in self.voices.iter_mut() {
                if !v.active() {
                    continue;
                }
                if v.counter == 0 {
                    let pitch = v.glide.next() + bend + lfo * self.lfo_depth[0];
                    v.wander_value = v.wander.next() * self.slop;
                    v.ring_value = v.ring_env.next();
                    let touch = (1.0 - v.velocity) * self.touch_brill * TOUCH_OCT;
                    let shared_oct = self.brilliance * BRILL_OCT
                        + lfo * self.lfo_depth[1] * 2.0
                        + v.cut_off
                        + v.wander_value * 0.1
                        - touch
                        + (pitch - 60.0) / 24.0;
                    let res = self.resonance;
                    for (k, (layer, c)) in v.layers.iter_mut().zip(&ch).enumerate() {
                        let split = if k == 0 { -0.5 } else { 0.5 };
                        let semis = pitch
                            + c.transpose
                            + c.fine
                            + v.tune[k]
                            + split * self.detune * DETUNE_SEMIS
                            + v.wander_value * 0.06 * split * 2.0;
                        layer.vco.set_freq(midi_to_hz(semis), sr);
                        layer.pwm_phase += c.pwm_inc;
                        if layer.pwm_phase >= 1.0 {
                            layer.pwm_phase -= 1.0;
                        }
                        let pwm = (layer.pwm_phase * std::f32::consts::TAU).sin() * c.pwm * 0.4;
                        layer.vco.pw = 0.05 + 0.9 * c.pw + pwm;
                        layer.fenv_value = layer.fenv.next();
                        let oct = (shared_oct + c.env_amt * layer.fenv_value * ENV_OCT)
                            .clamp(-10.0, 10.0);
                        let sweep = oct.exp2();
                        layer
                            .hp
                            .set(c.hpf * sweep, (c.hpf_res + res * 0.5).min(1.0) * 0.9, sr);
                        layer
                            .lp
                            .set(c.lpf * sweep, (c.lpf_res + res * 0.5).min(1.0) * 0.92, sr);
                    }
                }
                v.counter = (v.counter + 1) % CONTROL;
                let level = 1.0 - self.touch_level * (1.0 - v.velocity);
                let ring_amt = ring_depth * v.ring_value;
                for (k, (layer, c)) in v.layers.iter_mut().zip(&ch).enumerate() {
                    if !layer.aenv.is_active() {
                        continue;
                    }
                    let phase = layer.vco.phase();
                    let o = layer.vco.next();
                    let wave = (if c.saw { o.saw } else { 0.0 }
                        + if c.pulse { o.pulse } else { 0.0 })
                        * norm[k]
                        + (phase * std::f32::consts::TAU).sin() * c.sine
                        + noise * c.noise;
                    let x = soft(wave * MIX);
                    let hp = layer.hp.process(x).high;
                    let lp = layer.lp.process(hp).low;
                    let y = lp * (1.0 - ring_amt + ring_amt * ring);
                    let s = y * layer.aenv.next() * c.level * level;
                    sl += s * pans[k][0];
                    sr_ += s * pans[k][1];
                }
            }
            *l += sl * out * vca_lfo * std::f32::consts::SQRT_2;
            *r += sr_ * out * vca_lfo * std::f32::consts::SQRT_2;
        }
    }
}

static PRESETS: &[Preset] = &[
    Preset {
        name: "Noir Brass",
        tags: &["brass", "cinematic", "80s", "expressive", "classic"],
        params: &[
            ("i_lpf", 600.0),
            ("i_lpf_res", 0.15),
            ("i_env_amt", 0.45),
            ("i_f_il", 0.0),
            ("i_f_al", 1.0),
            ("i_f_attack", 0.15),
            ("i_f_decay", 2.5),
            ("i_attack", 0.06),
            ("i_sustain", 1.0),
            ("i_release", 0.8),
            ("ii_level", 0.8),
            ("ii_pulse", 1.0),
            ("ii_saw", 0.0),
            ("ii_pw", 0.4),
            ("ii_lpf", 900.0),
            ("ii_env_amt", 0.3),
            ("ii_f_attack", 0.3),
            ("ii_f_decay", 3.0),
            ("ii_attack", 0.12),
            ("ii_sustain", 1.0),
            ("ii_release", 0.9),
            ("detune", 0.35),
            ("touch_brill", 0.6),
            ("wheel_vib", 0.4),
            ("stereo", 0.5),
        ],
    },
    Preset {
        name: "Brass Swell",
        tags: &["brass", "swell", "slow", "warm"],
        params: &[
            ("i_lpf", 400.0),
            ("i_env_amt", 0.5),
            ("i_f_il", 0.0),
            ("i_f_al", 0.9),
            ("i_f_attack", 0.8),
            ("i_f_decay", 4.0),
            ("i_attack", 0.4),
            ("i_release", 1.0),
            ("ii_level", 0.7),
            ("ii_feet", 0.0),
            ("ii_lpf", 500.0),
            ("ii_env_amt", 0.4),
            ("ii_f_attack", 1.0),
            ("ii_f_decay", 4.0),
            ("ii_attack", 0.5),
            ("ii_release", 1.0),
            ("detune", 0.25),
            ("touch_level", 0.5),
        ],
    },
    Preset {
        name: "Velvet Strings",
        tags: &["strings", "lush", "pad", "vintage"],
        params: &[
            ("i_pulse", 1.0),
            ("i_saw", 0.0),
            ("i_pwm", 0.5),
            ("i_pwm_rate", 1.1),
            ("i_hpf", 180.0),
            ("i_lpf", 3_000.0),
            ("i_env_amt", 0.1),
            ("i_attack", 0.5),
            ("i_release", 1.5),
            ("ii_level", 0.9),
            ("ii_lpf", 2_400.0),
            ("ii_hpf", 120.0),
            ("ii_env_amt", 0.1),
            ("ii_attack", 0.7),
            ("ii_release", 1.6),
            ("detune", 0.6),
            ("lfo_rate", 5.6),
            ("lfo_vco", 0.06),
            ("stereo", 0.8),
            ("slop", 0.5),
        ],
    },
    Preset {
        name: "Sine Pad",
        tags: &["pad", "soft", "pure", "ambient"],
        params: &[
            ("i_saw", 0.0),
            ("i_sine", 1.0),
            ("i_lpf", 5_000.0),
            ("i_env_amt", 0.0),
            ("i_attack", 1.0),
            ("i_release", 1.8),
            ("ii_level", 0.6),
            ("ii_feet", 2.0),
            ("ii_saw", 0.0),
            ("ii_sine", 1.0),
            ("ii_lpf", 5_000.0),
            ("ii_env_amt", 0.0),
            ("ii_attack", 1.5),
            ("ii_release", 1.8),
            ("detune", 0.3),
            ("lfo_vca", 0.15),
            ("lfo_rate", 0.4),
            ("stereo", 0.7),
        ],
    },
    Preset {
        name: "Ring Bells",
        tags: &["bell", "metallic", "ring-mod", "percussive"],
        params: &[
            ("i_saw", 0.0),
            ("i_sine", 1.0),
            ("i_lpf", 8_000.0),
            ("i_env_amt", 0.0),
            ("i_attack", 0.001),
            ("i_decay", 2.0),
            ("i_sustain", 0.0),
            ("i_release", 1.5),
            ("ii_level", 0.4),
            ("ii_feet", 2.0),
            ("ii_pulse", 1.0),
            ("ii_saw", 0.0),
            ("ii_lpf", 3_000.0),
            ("ii_attack", 0.001),
            ("ii_decay", 0.8),
            ("ii_sustain", 0.0),
            ("ii_release", 0.6),
            ("ring_depth", 0.8),
            ("ring_speed", 420.0),
            ("ring_decay", 2.0),
            ("touch_level", 0.5),
        ],
    },
    Preset {
        name: "Ring Sweep",
        tags: &["fx", "ring-mod", "sweep", "sci-fi"],
        params: &[
            ("i_lpf", 1_500.0),
            ("i_lpf_res", 0.4),
            ("i_attack", 0.02),
            ("i_release", 1.2),
            ("ring_depth", 1.0),
            ("ring_speed", 35.0),
            ("ring_attack", 0.8),
            ("ring_decay", 2.0),
            ("lfo_wave", 4.0),
            ("lfo_rate", 7.0),
            ("lfo_vcf", 0.4),
        ],
    },
    Preset {
        name: "Touch Keys",
        tags: &["keys", "expressive", "percussive", "warm"],
        params: &[
            ("i_pulse", 1.0),
            ("i_saw", 0.0),
            ("i_pw", 0.3),
            ("i_lpf", 900.0),
            ("i_env_amt", 0.5),
            ("i_f_il", 1.0),
            ("i_f_al", 1.0),
            ("i_f_attack", 0.001),
            ("i_f_decay", 0.6),
            ("i_attack", 0.002),
            ("i_decay", 1.5),
            ("i_sustain", 0.2),
            ("i_release", 0.4),
            ("ii_level", 0.5),
            ("ii_sine", 0.8),
            ("ii_saw", 0.0),
            ("ii_feet", 0.0),
            ("ii_attack", 0.002),
            ("ii_decay", 2.0),
            ("ii_sustain", 0.3),
            ("ii_release", 0.5),
            ("touch_brill", 0.8),
            ("touch_level", 0.6),
            ("gain", -4.0),
        ],
    },
    Preset {
        name: "Gliding Lead",
        tags: &["lead", "portamento", "expressive", "70s"],
        params: &[
            ("i_lpf", 1_400.0),
            ("i_lpf_res", 0.35),
            ("i_env_amt", 0.35),
            ("i_f_decay", 1.5),
            ("ii_level", 0.7),
            ("ii_pulse", 1.0),
            ("ii_saw", 0.0),
            ("ii_lpf", 1_800.0),
            ("detune", 0.4),
            ("glide", 0.15),
            ("wheel_vib", 0.6),
            ("lfo_vco", 0.05),
        ],
    },
    Preset {
        name: "Breath Choir",
        tags: &["pad", "choir", "breathy", "vocal"],
        params: &[
            ("i_hpf", 400.0),
            ("i_hpf_res", 0.5),
            ("i_lpf", 1_200.0),
            ("i_lpf_res", 0.5),
            ("i_noise", 0.2),
            ("i_env_amt", 0.15),
            ("i_attack", 0.6),
            ("i_release", 1.4),
            ("ii_level", 0.7),
            ("ii_feet", 2.0),
            ("ii_hpf", 700.0),
            ("ii_lpf", 2_000.0),
            ("ii_lpf_res", 0.4),
            ("ii_attack", 0.8),
            ("ii_release", 1.5),
            ("detune", 0.5),
            ("lfo_vco", 0.05),
            ("stereo", 0.6),
        ],
    },
    Preset {
        name: "Dark Cellos",
        tags: &["strings", "dark", "low", "orchestral"],
        params: &[
            ("i_feet", 0.0),
            ("i_lpf", 700.0),
            ("i_lpf_res", 0.1),
            ("i_env_amt", 0.25),
            ("i_f_attack", 0.4),
            ("i_attack", 0.25),
            ("i_release", 0.8),
            ("ii_level", 0.6),
            ("ii_lpf", 1_100.0),
            ("ii_attack", 0.35),
            ("ii_release", 0.9),
            ("detune", 0.45),
            ("lfo_rate", 5.0),
            ("lfo_vco", 0.05),
            ("touch_brill", 0.5),
        ],
    },
    Preset {
        name: "Square Organ",
        tags: &["organ", "hollow", "keys", "retro"],
        params: &[
            ("i_saw", 0.0),
            ("i_pulse", 1.0),
            ("i_lpf", 2_500.0),
            ("i_env_amt", 0.0),
            ("i_attack", 0.003),
            ("i_release", 0.1),
            ("ii_level", 0.6),
            ("ii_feet", 2.0),
            ("ii_saw", 0.0),
            ("ii_pulse", 1.0),
            ("ii_lpf", 3_000.0),
            ("ii_env_amt", 0.0),
            ("ii_attack", 0.003),
            ("ii_release", 0.1),
            ("lfo_vca", 0.2),
            ("lfo_rate", 6.5),
            ("touch_level", 0.0),
            ("gain", -3.0),
        ],
    },
    Preset {
        name: "Resonant Pluck",
        tags: &["pluck", "resonant", "percussive", "bright"],
        params: &[
            ("i_lpf", 300.0),
            ("i_lpf_res", 0.6),
            ("i_env_amt", 0.7),
            ("i_f_il", 1.0),
            ("i_f_al", 1.0),
            ("i_f_attack", 0.001),
            ("i_f_decay", 0.3),
            ("i_attack", 0.001),
            ("i_decay", 0.6),
            ("i_sustain", 0.0),
            ("i_release", 0.3),
            ("touch_brill", 0.7),
            ("touch_level", 0.5),
        ],
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0f32, |m, v| m.max(v.abs()))
    }

    fn render(s: &mut Cs80, n: usize) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
        s.render(&mut l, &mut r);
        (l, r)
    }

    fn brightness(x: &[f32]) -> f32 {
        let e: f32 = x.iter().map(|v| v * v).sum();
        let d: f32 = x.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum();
        d / e.max(1e-12)
    }

    #[test]
    fn both_channels_have_every_param() {
        let ids: Vec<&str> = INFO.params.iter().map(|p| p.id).collect();
        let i: Vec<&str> = ids.iter().filter_map(|id| id.strip_prefix("i_")).collect();
        let ii: Vec<&str> = ids.iter().filter_map(|id| id.strip_prefix("ii_")).collect();
        assert_eq!(i, ii);
        let mut sorted = ids.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), ids.len(), "param ids are unique");
        for p in INFO.params {
            assert!(p.min <= p.default && p.default <= p.max, "{}", p.id);
        }
    }

    #[test]
    fn a_note_makes_sound_and_release_ends_it() {
        let mut s = Cs80::new(48_000.0);
        s.note_on(60, 1.0);
        let (l, r) = render(&mut s, 9_600);
        assert!(l.iter().chain(&r).all(|x| x.is_finite()));
        let p = peak(&l).max(peak(&r));
        assert!(p > 0.05 && p < 0.9, "peak {p}");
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
            let mut s = Cs80::new(48_000.0);
            for &(id, v) in PRESETS[0].params {
                s.set_param(id, v);
            }
            s.set_param("slop", 1.0);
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
        let b = play(60);
        let diff = a
            .iter()
            .zip(&b)
            .fold(0f32, |m, (x, y)| m.max((x - y).abs()));
        assert!(diff < 1e-4, "block size changed the output by {diff}");
    }

    #[test]
    fn the_filter_envelope_runs_from_initial_to_attack_level() {
        // IL high, AL low: the note starts bright and closes during the attack.
        let mut s = Cs80::new(48_000.0);
        s.set_param("slop", 0.0);
        s.set_param("i_lpf", 300.0);
        s.set_param("i_env_amt", 0.8);
        s.set_param("i_f_il", 1.0);
        s.set_param("i_f_al", 0.0);
        s.set_param("i_f_attack", 0.3);
        s.note_on(48, 1.0);
        let (l, _) = render(&mut s, 24_000);
        assert!(brightness(&l[1_000..3_000]) > 2.0 * brightness(&l[20_000..22_000]));
    }

    #[test]
    fn soft_touch_is_darker_and_quieter() {
        let play = |vel: f32| {
            let mut s = Cs80::new(48_000.0);
            s.set_param("slop", 0.0);
            s.set_param("touch_brill", 1.0);
            s.set_param("touch_level", 0.5);
            s.note_on(48, vel);
            render(&mut s, 9_600).0
        };
        let (hard, soft) = (play(1.0), play(0.2));
        assert!(brightness(&soft[4_800..]) < 0.6 * brightness(&hard[4_800..]));
        assert!(peak(&soft) < peak(&hard));
    }

    #[test]
    fn ring_mod_and_high_pass_change_the_sound() {
        let play = |id: &str, v: f32| {
            let mut s = Cs80::new(48_000.0);
            s.set_param("slop", 0.0);
            s.set_param(id, v);
            s.note_on(48, 1.0);
            render(&mut s, 9_600).0
        };
        let base = play("gain", 0.0);
        for (id, v) in [("ring_depth", 1.0), ("i_hpf", 2_000.0)] {
            let diff: f32 = base
                .iter()
                .zip(&play(id, v))
                .map(|(a, b)| (a - b).abs())
                .sum();
            assert!(diff > 10.0, "{id} made no difference ({diff})");
        }
    }

    #[test]
    fn full_resonance_and_modulation_stay_finite() {
        let mut s = Cs80::new(48_000.0);
        for (id, v) in [
            ("resonance", 1.0),
            ("i_lpf_res", 1.0),
            ("i_hpf_res", 1.0),
            ("ii_level", 1.0),
            ("ii_lpf_res", 1.0),
            ("i_noise", 1.0),
            ("lfo_vcf", 1.0),
            ("lfo_rate", 30.0),
            ("ring_depth", 1.0),
            ("brilliance", 1.0),
        ] {
            s.set_param(id, v);
        }
        for p in [24, 48, 72, 96, 108] {
            s.note_on(p, 1.0);
        }
        let (l, r) = render(&mut s, 48_000);
        assert!(l.iter().chain(&r).all(|x| x.is_finite()));
        assert!(peak(&l).max(peak(&r)) < 2.0);
    }

    #[test]
    fn wheels_bend_the_pitch_and_stay_in_range() {
        let mut s = Cs80::new(48_000.0);
        s.set_param("slop", 0.0);
        s.set_param("stereo", 0.0);
        crate::wheels::test_util::check_wheels(&mut s, 57, 0.9);
    }

    #[test]
    fn presets_are_valid_tagged_and_a_chord_stays_in_range() {
        assert!((10..=16).contains(&PRESETS.len()));
        for preset in PRESETS {
            assert!(!preset.tags.is_empty(), "{}", preset.name);
            let mut s = Cs80::new(48_000.0);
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
}
