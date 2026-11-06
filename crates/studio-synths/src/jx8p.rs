//! Roland JX-8P-style polysynth: six voices of two DCOs (saw, pulse, square or noise each, 16'
//! to 4', DCO-2 tune and fine) with the JX's Cross Mod (sync, X-mod or both, DCO-1 into
//! DCO-2), a DCO envelope into pitch, a 4-step high-pass, a 24 dB resonant low-pass with a
//! choice of envelope and its polarity, two ADSRs, a VCA on Env-2 or the gate, a delayed LFO,
//! velocity into filter and level, and the Juno-style BBD chorus (I or II).

use crate::wheels::{self, Wheels};
use studio_device::{
    db_to_gain, midi_to_hz, DeviceInfo, DeviceRole, Instrument, ParamInfo, Preset, Unit,
};
use studio_dsp::{Adsr, Glide, JunoChorus, JunoChorusMode, OnePole, OtaLowpass, Vco};

const WAVES: &[&str] = &["Saw", "Pulse", "Square", "Noise"];
const RANGES: &[&str] = &["16'", "8'", "4'"];

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "synth.jx8p",
    name: "JX-8P",
    role: DeviceRole::Instrument,
    category: "Analog",
    description: "JX-8P-style 6-voice DCO poly: two DCOs with sync and X-mod, DCO envelope, \
                  HPF, 24 dB VCF with envelope polarity, two ADSRs, delayed LFO, velocity and \
                  BBD chorus. Glassy keys, brass, bells, digital-era pads.",
    params: &[
        ParamInfo::choice("d1_wave", "Wave", WAVES, 0).group("DCO-1"),
        ParamInfo::choice("d1_range", "Range", RANGES, 1).group("DCO-1"),
        ParamInfo::new("d1_level", "Level", 0.0, 1.0, 1.0, Unit::Normal).group("DCO-1"),
        ParamInfo::choice("d2_wave", "Wave", WAVES, 0).group("DCO-2"),
        ParamInfo::choice("d2_range", "Range", RANGES, 1).group("DCO-2"),
        ParamInfo::new("d2_tune", "Tune", -12.0, 12.0, 0.0, Unit::Semitones).group("DCO-2"),
        ParamInfo::new("d2_fine", "Fine", -50.0, 50.0, 6.0, Unit::Cents).group("DCO-2"),
        ParamInfo::new("d2_level", "Level", 0.0, 1.0, 0.8, Unit::Normal).group("DCO-2"),
        ParamInfo::choice(
            "cross_mod",
            "Cross Mod",
            &["Off", "Sync", "X-Mod", "Sync + X-Mod"],
            0,
        )
        .group("DCO-2"),
        ParamInfo::new("xmod_depth", "X-Mod Depth", 0.0, 1.0, 0.4, Unit::Normal).group("DCO-2"),
        ParamInfo::new("dco_env", "Env Depth", -1.0, 1.0, 0.0, Unit::Normal).group("DCO Mod"),
        ParamInfo::choice("dco_env_src", "Env", &["Env-1", "Env-2"], 0).group("DCO Mod"),
        ParamInfo::new("dco_lfo", "LFO Depth", 0.0, 1.0, 0.0, Unit::Normal).group("DCO Mod"),
        ParamInfo::choice("hpf", "HPF", &["0", "1", "2", "3"], 0).group("Filter"),
        ParamInfo::new("cutoff", "Cutoff", 30.0, 18_000.0, 2_000.0, Unit::Hz).group("Filter"),
        ParamInfo::new("resonance", "Resonance", 0.0, 1.0, 0.1, Unit::Normal).group("Filter"),
        ParamInfo::new("env_amt", "Env Mod", 0.0, 1.0, 0.4, Unit::Normal).group("Filter"),
        ParamInfo::choice(
            "env_mode",
            "Env Mode",
            &["Env-1 +", "Env-1 -", "Env-2 +", "Env-2 -"],
            0,
        )
        .group("Filter"),
        ParamInfo::new("lfo_filter", "LFO Mod", 0.0, 1.0, 0.0, Unit::Normal).group("Filter"),
        ParamInfo::new("kbd", "Key Follow", 0.0, 1.0, 0.5, Unit::Normal).group("Filter"),
        ParamInfo::new("e1_attack", "Attack", 0.001, 10.0, 0.005, Unit::Seconds).group("Env-1"),
        ParamInfo::new("e1_decay", "Decay", 0.005, 10.0, 0.6, Unit::Seconds).group("Env-1"),
        ParamInfo::new("e1_sustain", "Sustain", 0.0, 1.0, 0.4, Unit::Normal).group("Env-1"),
        ParamInfo::new("e1_release", "Release", 0.005, 10.0, 0.4, Unit::Seconds).group("Env-1"),
        ParamInfo::new("e2_attack", "Attack", 0.001, 10.0, 0.003, Unit::Seconds).group("Env-2"),
        ParamInfo::new("e2_decay", "Decay", 0.005, 10.0, 0.5, Unit::Seconds).group("Env-2"),
        ParamInfo::new("e2_sustain", "Sustain", 0.0, 1.0, 0.9, Unit::Normal).group("Env-2"),
        ParamInfo::new("e2_release", "Release", 0.005, 10.0, 0.3, Unit::Seconds).group("Env-2"),
        ParamInfo::choice("vca", "VCA", &["Env-2", "Gate"], 0).group("VCA"),
        ParamInfo::new("lfo_rate", "Rate", 0.05, 30.0, 5.0, Unit::Hz).group("LFO"),
        ParamInfo::new("lfo_delay", "Delay", 0.0, 5.0, 0.0, Unit::Seconds).group("LFO"),
        ParamInfo::choice("lfo_wave", "Wave", &["Sine", "Square", "Random"], 0).group("LFO"),
        ParamInfo::choice("chorus", "Chorus", &["Off", "I", "II"], 1).group("Effects"),
        ParamInfo::new("glide", "Portamento", 0.0, 2.0, 0.0, Unit::Seconds).group("Performance"),
        ParamInfo::new("vel_sens", "Velocity", 0.0, 1.0, 0.3, Unit::Normal).group("Performance"),
        ParamInfo::new(
            "vel_filter",
            "Velocity > Filter",
            0.0,
            1.0,
            0.3,
            Unit::Normal,
        )
        .group("Performance"),
        ParamInfo::new("gain", "Gain", -48.0, 12.0, 0.0, Unit::Db),
        wheels::BEND_RANGE,
        wheels::WHEEL_VIB,
    ],
};

const VOICES: usize = 6;
const CONTROL: usize = 8;
const MIX: f32 = 0.4;
const OUT: f32 = 0.45;
const ENV_OCT: f32 = 7.0;
const VEL_FILTER_OCT: f32 = 2.5;
/// The four HPF positions.
const HPF_HZ: [f32; 4] = [10.0, 120.0, 350.0, 900.0];

struct Voice {
    pitch: u8,
    velocity: f32,
    age: u64,
    held: bool,
    glide: Glide,
    d1: Vco,
    d2: Vco,
    hp: OnePole,
    lp: OtaLowpass,
    env1: Adsr,
    env2: Adsr,
    e2_value: f32,
    gate_amp: f32,
    noise: u32,
}

impl Voice {
    fn active(&self) -> bool {
        self.env2.is_active() || self.gate_amp > 1e-5
    }
}

pub struct Jx8p {
    sr: f32,
    voices: Vec<Voice>,
    chorus: JunoChorus,
    wheels: Wheels,
    clock: u64,
    rng: u32,
    waves: [u8; 2],
    ranges: [f32; 2],
    levels: [f32; 2],
    d2_tune: f32,
    d2_fine: f32,
    sync: bool,
    xmod: bool,
    xmod_depth: f32,
    dco_env: f32,
    dco_env2: bool,
    dco_lfo: f32,
    hpf: f32,
    cutoff: f32,
    resonance: f32,
    env_amt: f32,
    env_mode: u8,
    lfo_filter: f32,
    kbd: f32,
    e1: [f32; 4],
    e2: [f32; 4],
    vca_gate: bool,
    lfo_inc: f32,
    lfo_phase: f32,
    lfo_hold: f32,
    lfo_wave: u8,
    lfo_delay: f32,
    lfo_time: f32,
    chorus_on: bool,
    glide_time: f32,
    vel_sens: f32,
    vel_filter: f32,
    gain: f32,
}

impl Jx8p {
    pub fn new(sample_rate: f32) -> Self {
        let control_rate = sample_rate / CONTROL as f32;
        let voices = (0..VOICES)
            .map(|i| Voice {
                pitch: 60,
                velocity: 0.0,
                age: 0,
                held: false,
                glide: Glide::new(60.0),
                d1: Vco::default(),
                d2: Vco::default(),
                hp: OnePole::new(10.0, sample_rate),
                lp: OtaLowpass::default(),
                env1: Adsr::default(),
                env2: Adsr::default(),
                e2_value: 0.0,
                gate_amp: 0.0,
                noise: 0x0A8B_0001 ^ (i as u32).wrapping_mul(0x9E37_79B9),
            })
            .collect();
        let mut s = Self {
            sr: sample_rate,
            voices,
            chorus: JunoChorus::new(sample_rate),
            wheels: Wheels::new(control_rate),
            clock: 0,
            rng: 0x0A8B_1985,
            waves: [0, 0],
            ranges: [0.0; 2],
            levels: [1.0, 0.8],
            d2_tune: 0.0,
            d2_fine: 0.06,
            sync: false,
            xmod: false,
            xmod_depth: 0.4,
            dco_env: 0.0,
            dco_env2: false,
            dco_lfo: 0.0,
            hpf: 10.0,
            cutoff: 2_000.0,
            resonance: 0.1,
            env_amt: 0.4,
            env_mode: 0,
            lfo_filter: 0.0,
            kbd: 0.5,
            e1: [0.005, 0.6, 0.4, 0.4],
            e2: [0.003, 0.5, 0.9, 0.3],
            vca_gate: false,
            lfo_inc: 0.0,
            lfo_phase: 0.0,
            lfo_hold: 0.0,
            lfo_wave: 0,
            lfo_delay: 0.0,
            lfo_time: 0.0,
            chorus_on: true,
            glide_time: 0.0,
            vel_sens: 0.3,
            vel_filter: 0.3,
            gain: 1.0,
        };
        for p in INFO.params {
            s.set_param(p.id, p.default);
        }
        s
    }

    fn update_envs(&mut self) {
        let [a, d, s, r] = self.e1;
        let [a2, d2, s2, r2] = self.e2;
        for v in &mut self.voices {
            v.env1.set(a, d, s, r, self.sr);
            v.env2.set(a2, d2, s2, r2, self.sr);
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

    fn lfo(&mut self) -> f32 {
        self.lfo_phase += self.lfo_inc;
        if self.lfo_phase >= 1.0 {
            self.lfo_phase -= 1.0;
            if self.lfo_wave == 2 {
                self.lfo_hold = self.rand();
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
            2 => self.lfo_hold,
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

impl Instrument for Jx8p {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }

    fn set_param(&mut self, id: &str, value: f32) {
        let control_rate = self.sr / CONTROL as f32;
        let pick = |n: u8| value.round().clamp(0.0, (n - 1) as f32) as u8;
        match id {
            "d1_wave" => self.waves[0] = pick(4),
            "d2_wave" => self.waves[1] = pick(4),
            "d1_range" => self.ranges[0] = (pick(3) as f32 - 1.0) * 12.0,
            "d2_range" => self.ranges[1] = (pick(3) as f32 - 1.0) * 12.0,
            "d1_level" => self.levels[0] = value.clamp(0.0, 1.0),
            "d2_level" => self.levels[1] = value.clamp(0.0, 1.0),
            "d2_tune" => self.d2_tune = value.round().clamp(-12.0, 12.0),
            "d2_fine" => self.d2_fine = value.clamp(-50.0, 50.0) * 0.01,
            "cross_mod" => {
                let m = pick(4);
                self.sync = m == 1 || m == 3;
                self.xmod = m >= 2;
            }
            "xmod_depth" => self.xmod_depth = value.clamp(0.0, 1.0),
            "dco_env" => self.dco_env = value.clamp(-1.0, 1.0),
            "dco_env_src" => self.dco_env2 = pick(2) == 1,
            "dco_lfo" => self.dco_lfo = value.clamp(0.0, 1.0),
            "hpf" => self.hpf = HPF_HZ[pick(4) as usize],
            "cutoff" => self.cutoff = value.clamp(30.0, 18_000.0),
            "resonance" => self.resonance = value.clamp(0.0, 1.0),
            "env_amt" => self.env_amt = value.clamp(0.0, 1.0),
            "env_mode" => self.env_mode = pick(4),
            "lfo_filter" => self.lfo_filter = value.clamp(0.0, 1.0),
            "kbd" => self.kbd = value.clamp(0.0, 1.0),
            "e1_attack" => self.e1[0] = value,
            "e1_decay" => self.e1[1] = value,
            "e1_sustain" => self.e1[2] = value.clamp(0.0, 1.0),
            "e1_release" => self.e1[3] = value,
            "e2_attack" => self.e2[0] = value,
            "e2_decay" => self.e2[1] = value,
            "e2_sustain" => self.e2[2] = value.clamp(0.0, 1.0),
            "e2_release" => self.e2[3] = value,
            "vca" => self.vca_gate = pick(2) == 1,
            "lfo_rate" => self.lfo_inc = value.clamp(0.05, 30.0) / control_rate,
            "lfo_delay" => self.lfo_delay = value.clamp(0.0, 5.0),
            "lfo_wave" => self.lfo_wave = pick(3),
            "chorus" => {
                let m = pick(3);
                self.chorus_on = m > 0;
                self.chorus.set_mode(if m == 2 {
                    JunoChorusMode::II
                } else {
                    JunoChorusMode::I
                });
            }
            "glide" => {
                self.glide_time = value.clamp(0.0, 2.0);
                for v in &mut self.voices {
                    v.glide.set_time(self.glide_time, control_rate);
                }
            }
            "vel_sens" => self.vel_sens = value.clamp(0.0, 1.0),
            "vel_filter" => self.vel_filter = value.clamp(0.0, 1.0),
            "gain" => self.gain = db_to_gain(value),
            _ => {
                self.wheels.set_param(id, value);
                return;
            }
        }
        if id.starts_with("e1_") || id.starts_with("e2_") {
            self.update_envs();
        }
    }

    fn note_on(&mut self, pitch: u8, velocity: f32) {
        self.clock += 1;
        if !self.voices.iter().any(|v| v.active()) {
            self.lfo_time = 0.0;
        }
        let i = self
            .voices
            .iter()
            .position(|v| v.pitch == pitch && v.active())
            .or_else(|| self.voices.iter().position(|v| !v.active()))
            .unwrap_or_else(|| (0..VOICES).min_by_key(|&i| self.voices[i].age).unwrap_or(0));
        let (p1, p2) = (self.rand(), self.rand());
        let glide = self.glide_time > 0.0;
        let v = &mut self.voices[i];
        let first = !v.active();
        v.age = self.clock;
        v.pitch = pitch;
        v.velocity = velocity.clamp(0.0, 1.0);
        v.held = true;
        if first {
            v.d1.set_phase(p1);
            v.d2.set_phase(p2);
            v.lp.reset();
        }
        if first || !glide {
            v.glide.jump(pitch as f32);
        } else {
            v.glide.set_target(pitch as f32);
        }
        v.env1.gate_on();
        v.env2.gate_on();
    }

    fn note_off(&mut self, pitch: u8) {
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

    fn all_notes_off(&mut self) {
        for v in &mut self.voices {
            v.held = false;
            v.env1.gate_off();
            v.env2.gate_off();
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
        let n = left.len().min(right.len());
        let out = OUT * self.gain;
        let res = self.resonance * 0.97;
        let mut start = 0;
        while start < n {
            let len = (n - start).min(CONTROL);
            let bend = self.wheels.tick();
            let fade = if self.lfo_delay > 0.0 {
                (self.lfo_time / self.lfo_delay).min(1.0)
            } else {
                1.0
            };
            let lfo = self.lfo() * fade;
            self.lfo_time += len as f32 / sr;
            let mut buf = [0.0f32; CONTROL];
            for v in self.voices.iter_mut() {
                if !v.active() {
                    continue;
                }
                let e1 = v.env1.next();
                for _ in 1..len {
                    v.env1.next();
                }
                let pitch = v.glide.next() + bend + lfo * self.dco_lfo * 2.0;
                let denv = if self.dco_env2 { v.e2_value } else { e1 } * self.dco_env * 24.0;
                let hz1 = midi_to_hz(pitch + self.ranges[0]);
                let hz2 = midi_to_hz(pitch + self.ranges[1] + self.d2_tune + self.d2_fine + denv);
                v.d1.set_freq(hz1, sr);
                v.d1.pw = if self.waves[0] == 1 { 0.25 } else { 0.5 };
                v.d2.pw = if self.waves[1] == 1 { 0.25 } else { 0.5 };
                let fenv = match self.env_mode {
                    0 => e1,
                    1 => -e1,
                    2 => v.e2_value,
                    _ => -v.e2_value,
                };
                let oct = self.env_amt * fenv * ENV_OCT
                    + self.kbd * (pitch - 60.0) / 12.0
                    + lfo * self.lfo_filter * 3.0
                    - self.vel_filter * VEL_FILTER_OCT * (1.0 - v.velocity);
                v.lp.set(self.cutoff * oct.clamp(-12.0, 12.0).exp2(), res, sr);
                v.hp.set(self.hpf, sr);
                let vel = 1.0 - self.vel_sens * (1.0 - v.velocity);
                for b in buf.iter_mut().take(len) {
                    let o1 = v.d1.next();
                    let w1 = match self.waves[0] {
                        1 | 2 => o1.pulse,
                        3 => white(&mut v.noise),
                        _ => o1.saw,
                    };
                    // Cross Mod: DCO-1 into DCO-2's frequency, and/or a reset on its cycle.
                    let xm = if self.xmod {
                        (o1.saw * self.xmod_depth * 3.0).exp2()
                    } else {
                        1.0
                    };
                    v.d2.set_freq(hz2 * xm, sr);
                    if self.sync {
                        if let Some(f) = o1.wrapped {
                            v.d2.sync(f);
                        }
                    }
                    let o2 = v.d2.next();
                    let w2 = match self.waves[1] {
                        1 | 2 => o2.pulse,
                        3 => white(&mut v.noise),
                        _ => o2.saw,
                    };
                    let mut x = (w1 * self.levels[0] + w2 * self.levels[1]) * MIX;
                    // Position 0 (10 Hz) is flat in the audio band but still blocks the DC of
                    // an asymmetric pulse.
                    x = v.hp.highpass(x);
                    let y = v.lp.process(x);
                    v.e2_value = v.env2.next();
                    let target = if v.held { 1.0 } else { 0.0 };
                    v.gate_amp += (target - v.gate_amp) * 0.01;
                    let amp = if self.vca_gate {
                        v.gate_amp
                    } else {
                        v.e2_value
                    };
                    *b += y * amp * vel;
                }
                if !self.vca_gate {
                    v.gate_amp = 0.0;
                }
            }
            for (k, &x) in buf.iter().take(len).enumerate() {
                let i = start + k;
                let (l, r) = if self.chorus_on {
                    self.chorus.process(x * out)
                } else {
                    (x * out, x * out)
                };
                left[i] += l;
                right[i] += r;
            }
            start += len;
        }
    }
}

static PRESETS: &[Preset] = &[
    Preset {
        name: "JX Brass",
        tags: &["brass", "80s", "poly", "bright"],
        params: &[
            ("cutoff", 600.0),
            ("env_amt", 0.55),
            ("e1_attack", 0.08),
            ("e1_decay", 0.8),
            ("e1_sustain", 0.5),
            ("e2_attack", 0.04),
            ("e2_sustain", 1.0),
            ("vel_filter", 0.5),
        ],
    },
    Preset {
        name: "Glass Keys",
        tags: &["keys", "glassy", "sync", "80s"],
        params: &[
            ("cross_mod", 1.0),
            ("d2_tune", 12.0),
            ("d2_fine", 0.0),
            ("d1_level", 0.4),
            ("dco_env", 0.25),
            ("e1_decay", 0.8),
            ("e1_sustain", 0.1),
            ("hpf", 1.0),
            ("cutoff", 3_500.0),
            ("env_amt", 0.2),
            ("e2_decay", 1.5),
            ("e2_sustain", 0.3),
            ("e2_release", 0.6),
        ],
    },
    Preset {
        name: "X-Mod Bell",
        tags: &["bell", "metallic", "x-mod", "digital"],
        params: &[
            ("cross_mod", 2.0),
            ("xmod_depth", 0.6),
            ("d2_tune", 7.0),
            ("d2_fine", 0.0),
            ("d1_level", 0.0),
            ("cutoff", 6_000.0),
            ("env_amt", 0.1),
            ("e2_attack", 0.001),
            ("e2_decay", 2.0),
            ("e2_sustain", 0.0),
            ("e2_release", 1.5),
        ],
    },
    Preset {
        name: "Square Pad",
        tags: &["pad", "hollow", "soft", "chorus"],
        params: &[
            ("d1_wave", 2.0),
            ("d2_wave", 2.0),
            ("d2_fine", 10.0),
            ("chorus", 2.0),
            ("cutoff", 1_400.0),
            ("env_amt", 0.15),
            ("e1_attack", 0.8),
            ("e2_attack", 0.7),
            ("e2_release", 1.6),
            ("lfo_delay", 1.0),
            ("dco_lfo", 0.03),
        ],
    },
    Preset {
        name: "Analog Strings",
        tags: &["strings", "lush", "vintage", "chorus"],
        params: &[
            ("d2_fine", 12.0),
            ("hpf", 1.0),
            ("cutoff", 2_800.0),
            ("env_amt", 0.1),
            ("e2_attack", 0.45),
            ("e2_release", 1.2),
            ("chorus", 2.0),
            ("vel_sens", 0.2),
        ],
    },
    Preset {
        name: "Inverted Sweep",
        tags: &["pad", "sweep", "inverted", "movement"],
        params: &[
            ("env_mode", 1.0),
            ("cutoff", 5_000.0),
            ("resonance", 0.45),
            ("env_amt", 0.5),
            ("e1_attack", 1.5),
            ("e1_decay", 2.0),
            ("e1_sustain", 0.6),
            ("e2_attack", 0.3),
            ("e2_release", 1.5),
        ],
    },
    Preset {
        name: "Pulse Bass",
        tags: &["bass", "pulse", "punchy", "80s"],
        params: &[
            ("d1_wave", 1.0),
            ("d1_range", 0.0),
            ("d2_range", 0.0),
            ("chorus", 0.0),
            ("cutoff", 400.0),
            ("resonance", 0.3),
            ("env_amt", 0.55),
            ("e1_decay", 0.3),
            ("e1_sustain", 0.1),
            ("e2_sustain", 0.8),
            ("e2_release", 0.1),
            ("vel_filter", 0.5),
        ],
    },
    Preset {
        name: "Sync Lead",
        tags: &["lead", "sync", "aggressive", "solo"],
        params: &[
            ("cross_mod", 1.0),
            ("d2_tune", 12.0),
            ("d2_fine", 0.0),
            ("d1_level", 0.2),
            ("dco_env", 0.5),
            ("e1_decay", 1.0),
            ("e1_sustain", 0.2),
            ("cutoff", 3_000.0),
            ("env_amt", 0.2),
            ("glide", 0.05),
            ("chorus", 0.0),
        ],
    },
    Preset {
        name: "Organ Gate",
        tags: &["organ", "keys", "gated", "retro"],
        params: &[
            ("vca", 1.0),
            ("d1_wave", 2.0),
            ("d2_wave", 2.0),
            ("d2_range", 2.0),
            ("d2_fine", 0.0),
            ("d2_level", 0.6),
            ("cutoff", 3_500.0),
            ("env_amt", 0.0),
            ("vel_sens", 0.0),
        ],
    },
    Preset {
        name: "Noise Breath Pad",
        tags: &["pad", "breathy", "noise", "airy"],
        params: &[
            ("d2_wave", 3.0),
            ("d2_level", 0.25),
            ("hpf", 2.0),
            ("cutoff", 1_800.0),
            ("resonance", 0.3),
            ("env_amt", 0.2),
            ("e1_attack", 1.0),
            ("e2_attack", 0.8),
            ("e2_release", 1.5),
            ("chorus", 2.0),
        ],
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0f32, |m, v| m.max(v.abs()))
    }

    fn render(s: &mut Jx8p, n: usize) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
        s.render(&mut l, &mut r);
        (l, r)
    }

    #[test]
    fn a_note_makes_sound_and_release_ends_it() {
        let mut s = Jx8p::new(48_000.0);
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
    fn cross_mod_modes_change_the_tone() {
        let tone = |mode: f32| {
            let mut s = Jx8p::new(48_000.0);
            s.set_param("chorus", 0.0);
            s.set_param("d1_level", 0.0);
            s.set_param("d2_tune", 7.0);
            s.set_param("cutoff", 10_000.0);
            s.set_param("cross_mod", mode);
            s.note_on(48, 1.0);
            render(&mut s, 4_800).0
        };
        let off = tone(0.0);
        for mode in [1.0, 2.0, 3.0] {
            let diff: f32 = off
                .iter()
                .zip(&tone(mode))
                .map(|(a, b)| (a - b).abs())
                .sum();
            assert!(diff > 10.0, "cross mod {mode} made no difference ({diff})");
        }
    }

    #[test]
    fn chorus_widens_and_off_is_mono() {
        let side = |chorus: f32| {
            let mut s = Jx8p::new(48_000.0);
            s.set_param("chorus", chorus);
            s.note_on(60, 1.0);
            let (l, r) = render(&mut s, 9_600);
            l.iter().zip(&r).map(|(a, b)| (a - b).abs()).sum::<f32>()
        };
        assert!(side(0.0) < 1e-3);
        assert!(side(1.0) > 1.0);
    }

    #[test]
    fn renders_are_reproducible_and_identical_across_block_sizes() {
        let play = |block: usize| {
            let mut s = Jx8p::new(48_000.0);
            s.set_param("cross_mod", 3.0);
            s.set_param("lfo_wave", 2.0);
            s.set_param("lfo_filter", 0.4);
            for p in [48, 55, 60, 64] {
                s.note_on(p, 0.9);
            }
            let mut out = Vec::new();
            let (mut l, mut r) = (vec![0.0; block], vec![0.0; block]);
            for _ in 0..(24_000 / block) {
                l.fill(0.0);
                r.fill(0.0);
                s.render(&mut l, &mut r);
                out.extend(l.iter().zip(&r).map(|(a, b)| a + b));
            }
            out
        };
        let a = play(480);
        assert_eq!(a, play(480));
        assert_eq!(a, play(48));
    }

    #[test]
    fn full_resonance_and_xmod_stay_finite() {
        let mut s = Jx8p::new(48_000.0);
        for (id, v) in [
            ("resonance", 1.0),
            ("env_amt", 1.0),
            ("cross_mod", 3.0),
            ("xmod_depth", 1.0),
            ("dco_env", 1.0),
            ("lfo_filter", 1.0),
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
        let mut s = Jx8p::new(48_000.0);
        s.set_param("chorus", 0.0);
        s.set_param("d2_fine", 0.0);
        crate::wheels::test_util::check_wheels(&mut s, 57, 0.9);
    }

    #[test]
    fn presets_are_valid_tagged_and_a_chord_stays_in_range() {
        assert!((8..=16).contains(&PRESETS.len()));
        for preset in PRESETS {
            assert!(!preset.tags.is_empty(), "{}", preset.name);
            let mut s = Jx8p::new(48_000.0);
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
