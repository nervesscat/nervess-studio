//! Sequential Pro-One-style monosynth: the Prophet-5's voice alone, with Osc A (saw and pulse,
//! hard-synced to Osc B), Osc B (saw, triangle and pulse, low-frequency mode, keyboard on or
//! off), noise, a 24 dB resonant low-pass, filter and amp ADSRs, and the Pro-One's modulation
//! panel: three sources (filter envelope, Osc B, LFO) each with a Direct amount and a Wheel
//! amount (scaled by the mod wheel), sent to any of Osc A freq, Osc A PW, Osc B freq, Osc B PW
//! and the filter. Glide, single or multiple triggering, and the shared arpeggiator.

use crate::arp::{self, Arp};
use crate::wheels::{self, Wheels};
use studio_device::{
    db_to_gain, midi_to_hz, DeviceInfo, DeviceRole, Instrument, ParamInfo, Preset, Unit,
};
use studio_dsp::{Adsr, Glide, OtaLowpass, Vco};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "synth.proone",
    name: "Pro-One",
    role: DeviceRole::Instrument,
    category: "Analog",
    description: "Pro-One-style monosynth: two VCOs with sync, a low-freq Osc B, noise, 24 dB \
                  filter, two ADSRs and the Pro-One mod panel (filter env, Osc B and LFO, \
                  direct or by wheel, into osc pitch, PW and filter), glide, arpeggiator.",
    params: &[
        ParamInfo::new("a_freq", "Frequency", -24.0, 24.0, 0.0, Unit::Semitones).group("Osc A"),
        ParamInfo::new("a_saw", "Saw", 0.0, 1.0, 1.0, Unit::Toggle).group("Osc A"),
        ParamInfo::new("a_pulse", "Pulse", 0.0, 1.0, 0.0, Unit::Toggle).group("Osc A"),
        ParamInfo::new("a_pw", "Pulse Width", 0.0, 1.0, 0.5, Unit::Normal).group("Osc A"),
        ParamInfo::new("a_sync", "Sync", 0.0, 1.0, 0.0, Unit::Toggle).group("Osc A"),
        ParamInfo::new("b_freq", "Frequency", -24.0, 24.0, 0.0, Unit::Semitones).group("Osc B"),
        ParamInfo::new("b_fine", "Fine", -50.0, 50.0, 7.0, Unit::Cents).group("Osc B"),
        ParamInfo::new("b_saw", "Saw", 0.0, 1.0, 1.0, Unit::Toggle).group("Osc B"),
        ParamInfo::new("b_tri", "Triangle", 0.0, 1.0, 0.0, Unit::Toggle).group("Osc B"),
        ParamInfo::new("b_pulse", "Pulse", 0.0, 1.0, 0.0, Unit::Toggle).group("Osc B"),
        ParamInfo::new("b_pw", "Pulse Width", 0.0, 1.0, 0.5, Unit::Normal).group("Osc B"),
        ParamInfo::new("b_lofreq", "Lo Freq", 0.0, 1.0, 0.0, Unit::Toggle).group("Osc B"),
        ParamInfo::new("b_kbd", "Kbd", 0.0, 1.0, 1.0, Unit::Toggle).group("Osc B"),
        ParamInfo::new("a_level", "Osc A", 0.0, 1.0, 1.0, Unit::Normal).group("Mixer"),
        ParamInfo::new("b_level", "Osc B", 0.0, 1.0, 0.7, Unit::Normal).group("Mixer"),
        ParamInfo::new("noise", "Noise", 0.0, 1.0, 0.0, Unit::Normal).group("Mixer"),
        ParamInfo::new("cutoff", "Cutoff", 30.0, 18_000.0, 1_200.0, Unit::Hz).group("Filter"),
        ParamInfo::new("resonance", "Resonance", 0.0, 1.0, 0.2, Unit::Normal).group("Filter"),
        ParamInfo::new("env_amt", "Env Amount", 0.0, 1.0, 0.45, Unit::Normal).group("Filter"),
        ParamInfo::choice("kbd", "Keyboard", &["Off", "Half", "Full"], 1).group("Filter"),
        ParamInfo::new("f_attack", "Attack", 0.001, 10.0, 0.005, Unit::Seconds).group("Filter Env"),
        ParamInfo::new("f_decay", "Decay", 0.005, 10.0, 0.4, Unit::Seconds).group("Filter Env"),
        ParamInfo::new("f_sustain", "Sustain", 0.0, 1.0, 0.3, Unit::Normal).group("Filter Env"),
        ParamInfo::new("f_release", "Release", 0.005, 10.0, 0.3, Unit::Seconds).group("Filter Env"),
        ParamInfo::new("amp_attack", "Attack", 0.001, 10.0, 0.003, Unit::Seconds).group("Amp Env"),
        ParamInfo::new("amp_decay", "Decay", 0.005, 10.0, 0.5, Unit::Seconds).group("Amp Env"),
        ParamInfo::new("amp_sustain", "Sustain", 0.0, 1.0, 0.9, Unit::Normal).group("Amp Env"),
        ParamInfo::new("amp_release", "Release", 0.005, 10.0, 0.2, Unit::Seconds).group("Amp Env"),
        ParamInfo::new("mod_fenv", "Filter Env", 0.0, 1.0, 0.0, Unit::Normal).group("Mod Direct"),
        ParamInfo::new("mod_oscb", "Osc B", 0.0, 1.0, 0.0, Unit::Normal).group("Mod Direct"),
        ParamInfo::new("mod_lfo", "LFO", 0.0, 1.0, 0.0, Unit::Normal).group("Mod Direct"),
        ParamInfo::new("wheel_fenv", "Filter Env", 0.0, 1.0, 0.0, Unit::Normal).group("Mod Wheel"),
        ParamInfo::new("wheel_oscb", "Osc B", 0.0, 1.0, 0.0, Unit::Normal).group("Mod Wheel"),
        ParamInfo::new("wheel_lfo", "LFO", 0.0, 1.0, 0.5, Unit::Normal).group("Mod Wheel"),
        ParamInfo::new("dest_a_freq", "Osc A Freq", 0.0, 1.0, 1.0, Unit::Toggle).group("Mod Dest"),
        ParamInfo::new("dest_a_pw", "Osc A PW", 0.0, 1.0, 0.0, Unit::Toggle).group("Mod Dest"),
        ParamInfo::new("dest_b_freq", "Osc B Freq", 0.0, 1.0, 1.0, Unit::Toggle).group("Mod Dest"),
        ParamInfo::new("dest_b_pw", "Osc B PW", 0.0, 1.0, 0.0, Unit::Toggle).group("Mod Dest"),
        ParamInfo::new("dest_filter", "Filter", 0.0, 1.0, 0.0, Unit::Toggle).group("Mod Dest"),
        ParamInfo::new("lfo_rate", "Rate", 0.05, 30.0, 5.0, Unit::Hz).group("LFO"),
        ParamInfo::choice("lfo_wave", "Wave", &["Saw", "Triangle", "Square"], 1).group("LFO"),
        ParamInfo::new("glide", "Glide", 0.0, 2.0, 0.0, Unit::Seconds).group("Performance"),
        ParamInfo::choice("trigger", "Trigger", &["Single", "Multiple"], 1).group("Performance"),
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
    ],
};

const CONTROL: usize = 8;
const STACK: usize = 16;
const MIX: f32 = 0.4;
const OUT: f32 = 0.45;
const ENV_OCT: f32 = 7.0;
const VEL_FILTER_OCT: f32 = 3.0;

pub struct ProOne {
    sr: f32,
    a: Vco,
    b: Vco,
    filter: OtaLowpass,
    fenv: Adsr,
    aenv: Adsr,
    glide: Glide,
    wheels: Wheels,
    arp: Arp,
    noise_state: u32,
    velocity: f32,
    fenv_value: f32,
    b_last: f32,
    lfo_phase: f32,

    a_freq: f32,
    a_waves: [bool; 2],
    a_pw: f32,
    a_sync: bool,
    b_freq: f32,
    b_fine: f32,
    b_waves: [bool; 3],
    b_pw: f32,
    b_lofreq: bool,
    b_kbd: bool,
    levels: [f32; 3],
    cutoff: f32,
    resonance: f32,
    env_amt: f32,
    kbd: f32,
    f_adsr: [f32; 4],
    a_adsr: [f32; 4],
    direct: [f32; 3],
    by_wheel: [f32; 3],
    dest: [bool; 5],
    lfo_inc: f32,
    lfo_wave: u8,
    glide_time: f32,
    multiple: bool,
    vel_sens: f32,
    vel_filter: f32,
    gain: f32,

    stack: [u8; STACK],
    held: usize,
}

impl ProOne {
    pub fn new(sample_rate: f32) -> Self {
        let control_rate = sample_rate / CONTROL as f32;
        let mut s = Self {
            sr: sample_rate,
            a: Vco::default(),
            b: Vco::default(),
            filter: OtaLowpass::default(),
            fenv: Adsr::default(),
            aenv: Adsr::default(),
            glide: Glide::new(48.0),
            wheels: Wheels::new(control_rate),
            arp: Arp::new(),
            noise_state: 0x0001_0E5C,
            velocity: 1.0,
            fenv_value: 0.0,
            b_last: 0.0,
            lfo_phase: 0.0,
            a_freq: 0.0,
            a_waves: [true, false],
            a_pw: 0.5,
            a_sync: false,
            b_freq: 0.0,
            b_fine: 0.07,
            b_waves: [true, false, false],
            b_pw: 0.5,
            b_lofreq: false,
            b_kbd: true,
            levels: [1.0, 0.7, 0.0],
            cutoff: 1_200.0,
            resonance: 0.2,
            env_amt: 0.45,
            kbd: 0.5,
            f_adsr: [0.005, 0.4, 0.3, 0.3],
            a_adsr: [0.003, 0.5, 0.9, 0.2],
            direct: [0.0; 3],
            by_wheel: [0.0, 0.0, 0.5],
            dest: [true, false, true, false, false],
            lfo_inc: 0.0,
            lfo_wave: 1,
            glide_time: 0.0,
            multiple: true,
            vel_sens: 0.0,
            vel_filter: 0.0,
            gain: 1.0,
            stack: [0; STACK],
            held: 0,
        };
        for p in INFO.params {
            s.set_param(p.id, p.default);
        }
        // The wheel drives the mod panel's Wheel amounts, not a vibrato of its own.
        s.wheels.set_param("wheel_vib", 0.0);
        s
    }

    fn voice_on(&mut self, pitch: u8, velocity: f32, legato: bool) {
        let sounding = self.aenv.is_active();
        if sounding && self.glide_time > 0.0 {
            self.glide.set_target(pitch as f32);
        } else {
            self.glide.jump(pitch as f32);
        }
        if !sounding {
            self.filter.reset();
        }
        if !legato || self.multiple || !sounding {
            self.velocity = velocity.clamp(0.0, 1.0);
            self.fenv.gate_on();
            self.aenv.gate_on();
        }
    }

    fn voice_off(&mut self) {
        self.fenv.gate_off();
        self.aenv.gate_off();
    }

    fn key_on(&mut self, pitch: u8, velocity: f32) {
        self.remove(pitch);
        if self.held == STACK {
            self.stack.copy_within(1.., 0);
            self.held -= 1;
        }
        let legato = self.held > 0;
        self.stack[self.held] = pitch;
        self.held += 1;
        self.voice_on(pitch, velocity, legato);
    }

    fn key_off(&mut self, pitch: u8) {
        let top = self.held > 0 && self.stack[self.held - 1] == pitch;
        self.remove(pitch);
        if !top {
            return;
        }
        if self.held > 0 {
            let note = self.stack[self.held - 1];
            if self.glide_time > 0.0 {
                self.glide.set_target(note as f32);
            } else {
                self.glide.jump(note as f32);
            }
        } else {
            self.voice_off();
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

    fn lfo(&mut self) -> f32 {
        self.lfo_phase += self.lfo_inc;
        if self.lfo_phase >= 1.0 {
            self.lfo_phase -= 1.0;
        }
        let p = self.lfo_phase;
        match self.lfo_wave {
            0 => 2.0 * p - 1.0,
            2 => {
                if p < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
            _ => 1.0 - 4.0 * (p - 0.5).abs(),
        }
    }
}

impl Instrument for ProOne {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }

    fn set_param(&mut self, id: &str, value: f32) {
        let on = value >= 0.5;
        let control_rate = self.sr / CONTROL as f32;
        match id {
            "a_freq" => self.a_freq = value.round().clamp(-24.0, 24.0),
            "a_saw" => self.a_waves[0] = on,
            "a_pulse" => self.a_waves[1] = on,
            "a_pw" => self.a_pw = value.clamp(0.0, 1.0),
            "a_sync" => self.a_sync = on,
            "b_freq" => self.b_freq = value.round().clamp(-24.0, 24.0),
            "b_fine" => self.b_fine = value.clamp(-50.0, 50.0) * 0.01,
            "b_saw" => self.b_waves[0] = on,
            "b_tri" => self.b_waves[1] = on,
            "b_pulse" => self.b_waves[2] = on,
            "b_pw" => self.b_pw = value.clamp(0.0, 1.0),
            "b_lofreq" => self.b_lofreq = on,
            "b_kbd" => self.b_kbd = on,
            "a_level" => self.levels[0] = value.clamp(0.0, 1.0),
            "b_level" => self.levels[1] = value.clamp(0.0, 1.0),
            "noise" => self.levels[2] = value.clamp(0.0, 1.0),
            "cutoff" => self.cutoff = value.clamp(30.0, 18_000.0),
            "resonance" => self.resonance = value.clamp(0.0, 1.0),
            "env_amt" => self.env_amt = value.clamp(0.0, 1.0),
            "kbd" => self.kbd = value.round().clamp(0.0, 2.0) * 0.5,
            "f_attack" => self.f_adsr[0] = value,
            "f_decay" => self.f_adsr[1] = value,
            "f_sustain" => self.f_adsr[2] = value.clamp(0.0, 1.0),
            "f_release" => self.f_adsr[3] = value,
            "amp_attack" => self.a_adsr[0] = value,
            "amp_decay" => self.a_adsr[1] = value,
            "amp_sustain" => self.a_adsr[2] = value.clamp(0.0, 1.0),
            "amp_release" => self.a_adsr[3] = value,
            "mod_fenv" => self.direct[0] = value.clamp(0.0, 1.0),
            "mod_oscb" => self.direct[1] = value.clamp(0.0, 1.0),
            "mod_lfo" => self.direct[2] = value.clamp(0.0, 1.0),
            "wheel_fenv" => self.by_wheel[0] = value.clamp(0.0, 1.0),
            "wheel_oscb" => self.by_wheel[1] = value.clamp(0.0, 1.0),
            "wheel_lfo" => self.by_wheel[2] = value.clamp(0.0, 1.0),
            "dest_a_freq" => self.dest[0] = on,
            "dest_a_pw" => self.dest[1] = on,
            "dest_b_freq" => self.dest[2] = on,
            "dest_b_pw" => self.dest[3] = on,
            "dest_filter" => self.dest[4] = on,
            "lfo_rate" => self.lfo_inc = value.clamp(0.05, 30.0) / control_rate,
            "lfo_wave" => self.lfo_wave = value.round().clamp(0.0, 2.0) as u8,
            "glide" => {
                self.glide_time = value.clamp(0.0, 2.0);
                self.glide.set_time(self.glide_time, control_rate);
            }
            "trigger" => self.multiple = value >= 0.5,
            "vel_sens" => self.vel_sens = value.clamp(0.0, 1.0),
            "vel_filter" => self.vel_filter = value.clamp(0.0, 1.0),
            "gain" => self.gain = db_to_gain(value),
            _ => {
                if !self.wheels.set_param(id, value) {
                    let was = self.arp.enabled();
                    if self.arp.set_param(id, value) && !was && self.arp.enabled() {
                        self.held = 0;
                        self.voice_off();
                    }
                }
                return;
            }
        }
        if id.starts_with("f_") || id.starts_with("amp_") {
            let [a, d, s, r] = self.f_adsr;
            self.fenv.set(a, d, s, r, self.sr);
            let [a, d, s, r] = self.a_adsr;
            self.aenv.set(a, d, s, r, self.sr);
        }
    }

    fn note_on(&mut self, pitch: u8, velocity: f32) {
        self.arp.key_on(pitch, velocity);
        if !self.arp.enabled() {
            self.key_on(pitch, velocity);
        }
    }

    fn note_off(&mut self, pitch: u8) {
        self.arp.key_off(pitch);
        if !self.arp.enabled() {
            self.key_off(pitch);
        }
    }

    fn all_notes_off(&mut self) {
        self.arp.clear();
        self.held = 0;
        self.voice_off();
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
        let a_norm = if self.a_waves[0] && self.a_waves[1] {
            std::f32::consts::FRAC_1_SQRT_2
        } else {
            1.0
        };
        let b_count = self.b_waves.iter().filter(|&&w| w).count().max(1) as f32;
        let b_norm = 1.0 / b_count.sqrt();
        let mut start = 0;
        while start < n {
            let len = (n - start).min(CONTROL);
            let step = self.arp.step(len, sr);
            if step.off.is_some() {
                self.voice_off();
            }
            if let Some((pitch, velocity)) = step.on {
                self.voice_on(pitch, velocity, false);
            }
            let bend = self.wheels.tick();
            let wheel = self.wheels.wheel();
            let lfo = self.lfo();
            let pitch = self.glide.next() + bend;
            if !self.aenv.is_active() {
                start += len;
                continue;
            }
            // Each source: its Direct amount plus its Wheel amount times the wheel.
            let amt = |k: usize| (self.direct[k] + self.by_wheel[k] * wheel).min(1.0);
            let fenv = self.fenv_value;
            let slow = amt(0) * fenv + amt(2) * lfo;
            let b_amt = amt(1);
            let b_base = if self.b_kbd { pitch } else { 48.0 };
            let lo = if self.b_lofreq { -60.0 } else { 0.0 };
            let mut b_semis = b_base + self.b_freq + self.b_fine + lo;
            let mut a_semis = pitch + self.a_freq;
            if self.dest[0] {
                a_semis += slow * 12.0;
            }
            if self.dest[2] {
                b_semis += slow * 12.0;
            }
            self.b.set_freq(midi_to_hz(b_semis), sr);
            let pw = |x: f32| 0.05 + 0.9 * x;
            self.b.pw = pw(self.b_pw) + if self.dest[3] { slow * 0.4 } else { 0.0 };
            let a_pw = pw(self.a_pw) + if self.dest[1] { slow * 0.4 } else { 0.0 };
            let hz_a = midi_to_hz(a_semis);
            let oct_base = self.env_amt * fenv * ENV_OCT + self.kbd * (pitch - 60.0) / 12.0
                - self.vel_filter * VEL_FILTER_OCT * (1.0 - self.velocity)
                + if self.dest[4] { slow * 3.0 } else { 0.0 };
            let vel = 1.0 - self.vel_sens * (1.0 - self.velocity);
            let gain = OUT * self.gain * vel;
            let audio_b = b_amt > 0.0;
            for i in start..start + len {
                // Osc B first: the sync master and the audio-rate mod source.
                let bo = self.b.next();
                let b = (if self.b_waves[0] { bo.saw } else { 0.0 }
                    + if self.b_waves[1] { bo.tri } else { 0.0 }
                    + if self.b_waves[2] { bo.pulse } else { 0.0 })
                    * b_norm;
                self.b_last = b;
                let bm = b * b_amt;
                let a_hz = if audio_b && self.dest[0] {
                    hz_a * (bm * 2.0).exp2()
                } else {
                    hz_a
                };
                self.a.set_freq(a_hz, sr);
                self.a.pw = (a_pw
                    + if audio_b && self.dest[1] {
                        bm * 0.3
                    } else {
                        0.0
                    })
                .clamp(0.05, 0.95);
                if self.a_sync {
                    if let Some(f) = bo.wrapped {
                        self.a.sync(f);
                    }
                }
                let ao = self.a.next();
                let a = (if self.a_waves[0] { ao.saw } else { 0.0 }
                    + if self.a_waves[1] { ao.pulse } else { 0.0 })
                    * a_norm;
                if i == start || (audio_b && self.dest[4]) {
                    let oct = oct_base + if self.dest[4] { bm * 3.0 } else { 0.0 };
                    self.filter.set(
                        self.cutoff * oct.clamp(-12.0, 12.0).exp2(),
                        self.resonance * 0.98,
                        sr,
                    );
                }
                let noise = self.noise();
                let x = (a * self.levels[0] + b * self.levels[1] + noise * self.levels[2]) * MIX;
                let y = self.filter.process(x);
                self.fenv_value = self.fenv.next();
                let s = y * self.aenv.next() * gain;
                left[i] += s;
                right[i] += s;
            }
            start += len;
        }
    }
}

static PRESETS: &[Preset] = &[
    Preset {
        name: "Pro Bass",
        tags: &["bass", "punchy", "mono", "classic"],
        params: &[
            ("a_freq", -12.0),
            ("b_freq", -12.0),
            ("cutoff", 350.0),
            ("resonance", 0.25),
            ("env_amt", 0.55),
            ("f_decay", 0.3),
            ("f_sustain", 0.1),
            ("amp_release", 0.08),
            ("vel_filter", 0.4),
        ],
    },
    Preset {
        name: "Sync Sweep",
        tags: &["lead", "sync", "aggressive", "80s"],
        params: &[
            ("a_sync", 1.0),
            ("a_freq", 12.0),
            ("b_fine", 0.0),
            ("b_level", 0.0),
            ("mod_fenv", 0.6),
            ("dest_b_freq", 0.0),
            ("f_decay", 1.2),
            ("f_sustain", 0.2),
            ("cutoff", 3_000.0),
            ("env_amt", 0.2),
        ],
    },
    Preset {
        name: "Wheel Vibrato Lead",
        tags: &["lead", "vibrato", "expressive", "solo"],
        params: &[
            ("a_pulse", 1.0),
            ("a_saw", 0.0),
            ("a_pw", 0.35),
            ("cutoff", 1_800.0),
            ("resonance", 0.3),
            ("wheel_lfo", 0.15),
            ("lfo_rate", 5.5),
            ("glide", 0.08),
            ("trigger", 0.0),
        ],
    },
    Preset {
        name: "Osc B Growl",
        tags: &["bass", "growl", "fm", "dirty"],
        params: &[
            ("a_freq", -12.0),
            ("b_freq", -12.0),
            ("b_fine", 0.0),
            ("b_tri", 1.0),
            ("b_saw", 0.0),
            ("mod_oscb", 0.4),
            ("dest_filter", 1.0),
            ("dest_b_freq", 0.0),
            ("cutoff", 400.0),
            ("resonance", 0.4),
            ("env_amt", 0.4),
        ],
    },
    Preset {
        name: "LFO Wah",
        tags: &["lead", "wah", "movement", "funky"],
        params: &[
            ("a_pulse", 1.0),
            ("mod_lfo", 0.3),
            ("dest_a_freq", 0.0),
            ("dest_b_freq", 0.0),
            ("dest_filter", 1.0),
            ("lfo_rate", 3.0),
            ("cutoff", 900.0),
            ("resonance", 0.55),
        ],
    },
    Preset {
        name: "Arp Pulse",
        tags: &["arp", "sequence", "pluck", "80s"],
        params: &[
            ("arp", 1.0),
            ("arp_range", 1.0),
            ("a_saw", 0.0),
            ("a_pulse", 1.0),
            ("a_pw", 0.3),
            ("cutoff", 700.0),
            ("resonance", 0.4),
            ("env_amt", 0.55),
            ("f_decay", 0.18),
            ("f_sustain", 0.0),
            ("amp_decay", 0.3),
            ("amp_sustain", 0.3),
        ],
    },
    Preset {
        name: "PWM Strings",
        tags: &["strings", "pwm", "soft", "vintage"],
        params: &[
            ("a_saw", 0.0),
            ("a_pulse", 1.0),
            ("b_saw", 0.0),
            ("b_pulse", 1.0),
            ("b_fine", 12.0),
            ("mod_lfo", 0.4),
            ("dest_a_freq", 0.0),
            ("dest_b_freq", 0.0),
            ("dest_a_pw", 1.0),
            ("dest_b_pw", 1.0),
            ("lfo_rate", 0.8),
            ("cutoff", 2_200.0),
            ("env_amt", 0.1),
            ("amp_attack", 0.3),
            ("amp_release", 0.8),
        ],
    },
    Preset {
        name: "Laser Drop",
        tags: &["fx", "zap", "sweep", "sci-fi"],
        params: &[
            ("mod_fenv", 1.0),
            ("f_attack", 0.001),
            ("f_decay", 0.3),
            ("f_sustain", 0.0),
            ("amp_decay", 0.4),
            ("amp_sustain", 0.0),
            ("amp_release", 0.2),
            ("cutoff", 2_500.0),
            ("resonance", 0.5),
        ],
    },
    Preset {
        name: "Fifth Lead",
        tags: &["lead", "fifths", "fat", "prog"],
        params: &[
            ("b_freq", 7.0),
            ("b_fine", 3.0),
            ("b_level", 0.8),
            ("cutoff", 1_500.0),
            ("resonance", 0.3),
            ("env_amt", 0.35),
            ("glide", 0.1),
        ],
    },
    Preset {
        name: "Noise Snap",
        tags: &["drum", "noise", "percussive", "snare"],
        params: &[
            ("a_level", 0.3),
            ("b_level", 0.0),
            ("noise", 1.0),
            ("cutoff", 3_000.0),
            ("kbd", 0.0),
            ("env_amt", 0.4),
            ("f_decay", 0.12),
            ("f_sustain", 0.0),
            ("amp_decay", 0.15),
            ("amp_sustain", 0.0),
            ("amp_release", 0.1),
            ("gain", 3.0),
        ],
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0f32, |m, v| m.max(v.abs()))
    }

    fn render(s: &mut ProOne, n: usize) -> Vec<f32> {
        let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
        s.render(&mut l, &mut r);
        l
    }

    #[test]
    fn a_note_makes_sound_and_release_ends_it() {
        let mut s = ProOne::new(48_000.0);
        s.note_on(48, 1.0);
        let l = render(&mut s, 9_600);
        assert!(l.iter().all(|x| x.is_finite()));
        let p = peak(&l);
        assert!(p > 0.05 && p < 0.9, "peak {p}");
        s.note_off(48);
        render(&mut s, 24_000);
        assert!(peak(&render(&mut s, 4_800)) < 1e-3);
    }

    #[test]
    fn the_wheel_amount_only_acts_with_the_wheel_up() {
        let play = |wheel: f32| {
            let mut s = ProOne::new(48_000.0);
            s.set_param("wheel_lfo", 1.0);
            s.set_param("lfo_rate", 6.0);
            s.mod_wheel(wheel);
            s.note_on(57, 1.0);
            render(&mut s, 2_400);
            render(&mut s, 9_600)
        };
        let still = play(0.0);
        let still2 = play(0.0);
        assert_eq!(still, still2);
        let diff: f32 = still
            .iter()
            .zip(&play(1.0))
            .map(|(a, b)| (a - b).abs())
            .sum();
        assert!(diff > 10.0, "the wheel made no difference ({diff})");
    }

    #[test]
    fn sync_and_osc_b_mod_change_the_tone() {
        let tone = |id: &str, v: f32| {
            let mut s = ProOne::new(48_000.0);
            s.set_param("a_freq", 7.0);
            s.set_param("b_level", 0.0);
            s.set_param("cutoff", 8_000.0);
            s.set_param(id, v);
            s.note_on(48, 1.0);
            render(&mut s, 4_800)
        };
        let base = tone("gain", 0.0);
        for (id, v) in [("a_sync", 1.0), ("mod_oscb", 0.5)] {
            let diff: f32 = base
                .iter()
                .zip(&tone(id, v))
                .map(|(a, b)| (a - b).abs())
                .sum();
            assert!(diff > 10.0, "{id} made no difference ({diff})");
        }
    }

    #[test]
    fn single_trigger_does_not_retrigger_legato_notes() {
        let mut s = ProOne::new(48_000.0);
        s.set_param("trigger", 0.0);
        s.set_param("f_decay", 0.05);
        s.set_param("f_sustain", 0.0);
        s.note_on(48, 1.0);
        render(&mut s, 9_600);
        let settled = s.fenv_value;
        s.note_on(55, 1.0);
        render(&mut s, 480);
        assert!(
            s.fenv_value <= settled + 1e-6,
            "single trigger kept the envelope"
        );
        s.set_param("trigger", 1.0);
        s.note_on(60, 1.0);
        render(&mut s, 200);
        assert!(s.fenv_value > 0.5, "multiple trigger restarts it");
    }

    #[test]
    fn the_arpeggiator_plays_and_stops() {
        let mut s = ProOne::new(48_000.0);
        s.set_param("arp", 1.0);
        s.set_tempo(120.0);
        s.note_on(48, 1.0);
        s.note_on(55, 1.0);
        assert!(peak(&render(&mut s, 12_000)) > 0.05);
        s.note_off(48);
        s.note_off(55);
        render(&mut s, 24_000);
        assert!(peak(&render(&mut s, 4_800)) < 1e-3);
    }

    #[test]
    fn full_modulation_stays_finite() {
        let mut s = ProOne::new(48_000.0);
        for id in [
            "resonance",
            "env_amt",
            "mod_fenv",
            "mod_oscb",
            "mod_lfo",
            "dest_a_pw",
            "dest_b_pw",
            "dest_filter",
            "noise",
        ] {
            s.set_param(id, 1.0);
        }
        s.mod_wheel(1.0);
        for p in [24, 48, 72, 96] {
            s.note_on(p, 1.0);
            let l = render(&mut s, 12_000);
            assert!(l.iter().all(|x| x.is_finite()));
            assert!(peak(&l) < 1.5);
            s.note_off(p);
        }
    }

    #[test]
    fn wheels_bend_the_pitch_and_stay_in_range() {
        let mut s = ProOne::new(48_000.0);
        s.set_param("b_fine", 0.0);
        s.set_param("cutoff", 4_000.0);
        s.set_param("wheel_lfo", 0.1);
        crate::wheels::test_util::check_wheels(&mut s, 57, 0.9);
    }

    #[test]
    fn presets_are_valid_tagged_and_in_range() {
        assert!((8..=16).contains(&PRESETS.len()));
        for preset in PRESETS {
            assert!(!preset.tags.is_empty(), "{}", preset.name);
            let mut s = ProOne::new(48_000.0);
            s.set_tempo(120.0);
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
