//! Oberheim Matrix-6 / Matrix-1000-style polysynth: six voices of two DCOs (saw and pulse with
//! width, DCO-2 also noise; DCO-2 detune, DCO-1 hard-synced to DCO-2, keyclick), a 24 dB
//! resonant low-pass with audio-rate FM from DCO-1 and key tracking, a VCA, three DADSR
//! envelopes with amplitude, two LFOs (triangle, up / down saw, square, random, noise) with
//! speed and lag, two ramp generators, and the modulation matrix: ten slots, each routing one
//! of twelve sources by a signed amount to one of twelve destinations. Env 1 is wired to the
//! filter and Env 2 to the VCA, as on the original. The matrix runs per voice at control rate
//! into fixed arrays; nothing allocates once built.

use crate::arp::{self, Arp};
use crate::wheels::{self, Wheels};
use studio_device::{
    db_to_gain, midi_to_hz, DeviceInfo, DeviceRole, Instrument, ParamInfo, Preset, Unit,
};
use studio_dsp::{Adsr, Drift, Glide, OtaLowpass, Vco};

/// Matrix sources, by index. The last is "Off".
pub const SOURCES: &[&str] = &[
    "Env 1",
    "Env 2",
    "Env 3",
    "LFO 1",
    "LFO 2",
    "Velocity",
    "Key",
    "Mod Wheel",
    "Bend",
    "Ramp 1",
    "Ramp 2",
    "Random",
    "Off",
];
/// Matrix destinations, by index. The last is "Off".
pub const DESTS: &[&str] = &[
    "DCO-1 Pitch",
    "DCO-2 Pitch",
    "DCO-1 PW",
    "DCO-2 PW",
    "Mix",
    "VCF Cutoff",
    "VCF Res",
    "VCA",
    "LFO 1 Speed",
    "LFO 2 Speed",
    "Env 1 Amount",
    "Pan",
    "Off",
];
pub const LFO_WAVES: &[&str] = &[
    "Triangle", "Up Saw", "Down Saw", "Square", "Random", "Noise",
];

const N_SRC: usize = 12;
const N_DST: usize = 12;
const SRC_OFF: usize = N_SRC;
const DST_OFF: usize = N_DST;
const SLOTS: usize = 10;

// Source indices.
const S_ENV1: usize = 0;
const S_LFO1: usize = 3;
const S_VEL: usize = 5;
const S_KEY: usize = 6;
const S_WHEEL: usize = 7;
const S_BEND: usize = 8;
const S_RAMP1: usize = 9;
const S_RANDOM: usize = 11;
// Destination indices.
const D_PITCH1: usize = 0;
const D_PITCH2: usize = 1;
const D_PW1: usize = 2;
const D_PW2: usize = 3;
const D_MIX: usize = 4;
const D_CUTOFF: usize = 5;
const D_RES: usize = 6;
const D_VCA: usize = 7;
const D_LFO1: usize = 8;
const D_ENV1: usize = 10;
const D_PAN: usize = 11;

/// Full-scale depth of each destination, per unit of summed modulation.
const PITCH_SEMIS: f32 = 24.0;
const PW_DEPTH: f32 = 0.45;
const CUTOFF_OCT: f32 = 7.0;
const LFO_SPEED_OCT: f32 = 3.0;
/// Summed modulation into one destination saturates here, as the original's adders do.
const MOD_LIMIT: f32 = 2.0;

/// Builds the param list: the fixed params, a DADSR group per envelope, a group per LFO, the
/// performance params, then three per matrix slot (source, amount, destination) with ids
/// `m<n>_src` / `m<n>_amt` / `m<n>_dst` in group "Matrix <n>".
macro_rules! params {
    (
        [$($fixed:expr),* $(,)?]
        envs [$($ep:literal, $eg:literal, $a:expr, $d:expr, $s:expr, $r:expr;)*]
        lfos [$($lp:literal, $lg:literal, $speed:expr;)*]
        [$($tail:expr),* $(,)?]
        slots [$($n:literal: $src:expr, $amt:expr, $dst:expr;)*]
    ) => {
        &[
            $($fixed,)*
            $(
                ParamInfo::new(concat!($ep, "_delay"), "Delay", 0.0, 5.0, 0.0, Unit::Seconds)
                    .group($eg),
                ParamInfo::new(concat!($ep, "_attack"), "Attack", 0.001, 10.0, $a, Unit::Seconds)
                    .group($eg),
                ParamInfo::new(concat!($ep, "_decay"), "Decay", 0.005, 10.0, $d, Unit::Seconds)
                    .group($eg),
                ParamInfo::new(concat!($ep, "_sustain"), "Sustain", 0.0, 1.0, $s, Unit::Normal)
                    .group($eg),
                ParamInfo::new(concat!($ep, "_release"), "Release", 0.005, 10.0, $r, Unit::Seconds)
                    .group($eg),
                ParamInfo::new(concat!($ep, "_amp"), "Amplitude", 0.0, 1.0, 1.0, Unit::Normal)
                    .group($eg),
            )*
            $(
                ParamInfo::new(concat!($lp, "_speed"), "Speed", 0.05, 30.0, $speed, Unit::Hz)
                    .group($lg),
                ParamInfo::choice(concat!($lp, "_wave"), "Wave", LFO_WAVES, 0).group($lg),
                ParamInfo::new(concat!($lp, "_lag"), "Lag", 0.0, 1.0, 0.0, Unit::Normal).group($lg),
                ParamInfo::new(concat!($lp, "_sync"), "Key Sync", 0.0, 1.0, 0.0, Unit::Toggle)
                    .group($lg),
            )*
            $($tail,)*
            $(
                ParamInfo::choice(concat!("m", $n, "_src"), "Source", SOURCES, $src)
                    .group(concat!("Matrix ", $n)),
                ParamInfo::new(concat!("m", $n, "_amt"), "Amount", -1.0, 1.0, $amt, Unit::Generic)
                    .group(concat!("Matrix ", $n)),
                ParamInfo::choice(concat!("m", $n, "_dst"), "Destination", DESTS, $dst)
                    .group(concat!("Matrix ", $n)),
            )*
        ]
    };
}

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "synth.matrix",
    name: "Matrix",
    role: DeviceRole::Instrument,
    category: "Analog",
    description: "Oberheim Matrix-6-style 6-voice poly: two DCOs with sync and VCF FM, 24 dB \
                  filter, three DADSR envelopes, two LFOs, ramps and a 10-slot modulation \
                  matrix. Brass, sync leads, PWM pads, evolving textures.",
    params: params!([
        ParamInfo::new("dco1_freq", "Frequency", -24.0, 24.0, 0.0, Unit::Semitones).group("DCO 1"),
        ParamInfo::new("dco1_saw", "Saw", 0.0, 1.0, 1.0, Unit::Toggle).group("DCO 1"),
        ParamInfo::new("dco1_pulse", "Pulse", 0.0, 1.0, 0.0, Unit::Toggle).group("DCO 1"),
        ParamInfo::new("dco1_pw", "Pulse Width", 0.0, 1.0, 0.5, Unit::Normal).group("DCO 1"),
        ParamInfo::new("sync", "Sync", 0.0, 1.0, 0.0, Unit::Toggle).group("DCO 1"),
        ParamInfo::new("click", "Click", 0.0, 1.0, 0.0, Unit::Toggle).group("DCO 1"),
        ParamInfo::new("dco2_freq", "Frequency", -24.0, 24.0, 0.0, Unit::Semitones).group("DCO 2"),
        ParamInfo::new("dco2_detune", "Detune", -50.0, 50.0, 5.0, Unit::Cents).group("DCO 2"),
        ParamInfo::new("dco2_saw", "Saw", 0.0, 1.0, 1.0, Unit::Toggle).group("DCO 2"),
        ParamInfo::new("dco2_pulse", "Pulse", 0.0, 1.0, 0.0, Unit::Toggle).group("DCO 2"),
        ParamInfo::new("dco2_noise", "Noise", 0.0, 1.0, 0.0, Unit::Toggle).group("DCO 2"),
        ParamInfo::new("dco2_pw", "Pulse Width", 0.0, 1.0, 0.5, Unit::Normal).group("DCO 2"),
        ParamInfo::new("mix", "DCO 1 / 2", 0.0, 1.0, 0.5, Unit::Normal).group("Mix"),
        ParamInfo::new("cutoff", "Cutoff", 20.0, 20_000.0, 2_500.0, Unit::Hz).group("VCF"),
        ParamInfo::new("resonance", "Resonance", 0.0, 1.0, 0.1, Unit::Normal).group("VCF"),
        ParamInfo::new("vcf_env1", "Env 1 Amount", -1.0, 1.0, 0.4, Unit::Generic).group("VCF"),
        ParamInfo::new("vcf_fm", "VCF FM", 0.0, 1.0, 0.0, Unit::Normal).group("VCF"),
        ParamInfo::new("key_track", "Key Track", 0.0, 1.0, 0.5, Unit::Normal).group("VCF"),
        ParamInfo::new("vel_sens", "Velocity", 0.0, 1.0, 0.3, Unit::Normal).group("VCA"),
    ]
    envs [
        "e1", "Env 1", 0.005, 0.6, 0.4, 0.4;
        "e2", "Env 2", 0.003, 0.5, 0.9, 0.3;
        "e3", "Env 3", 0.2, 1.0, 0.0, 0.5;
    ]
    lfos [
        "lfo1", "LFO 1", 5.0;
        "lfo2", "LFO 2", 0.5;
    ]
    [
        ParamInfo::new("ramp1_time", "Ramp 1", 0.01, 10.0, 1.0, Unit::Seconds).group("Ramps"),
        ParamInfo::new("ramp2_time", "Ramp 2", 0.01, 10.0, 3.0, Unit::Seconds).group("Ramps"),
        ParamInfo::new("glide", "Glide", 0.0, 2.0, 0.0, Unit::Seconds).group("Performance"),
        ParamInfo::choice("voice_mode", "Mode", &["Poly", "Mono", "Legato"], 0)
            .group("Performance"),
        ParamInfo::new("unison", "Unison", 0.0, 1.0, 0.0, Unit::Toggle).group("Performance"),
        ParamInfo::new("unison_detune", "Unison Detune", 0.0, 1.0, 0.3, Unit::Normal)
            .group("Performance"),
        ParamInfo::new("slop", "Slop", 0.0, 1.0, 0.3, Unit::Normal).group("Performance"),
        ParamInfo::new("gain", "Gain", -48.0, 12.0, 0.0, Unit::Db),
        wheels::BEND_RANGE,
        wheels::WHEEL_VIB,
        arp::MODE,
        arp::RANGE,
        arp::RATE,
        arp::GATE,
        arp::HOLD,
    ]
    // Like the Matrix-1000 init patch: velocity opens the filter, LFO 1 is patched to both
    // DCOs at zero depth ready for vibrato; the rest are empty.
    slots [
    1: S_VEL, 0.1, D_CUTOFF;
    2: S_LFO1, 0.0, D_PITCH1;
    3: S_LFO1, 0.0, D_PITCH2;
    4: SRC_OFF, 0.0, DST_OFF;
    5: SRC_OFF, 0.0, DST_OFF;
    6: SRC_OFF, 0.0, DST_OFF;
    7: SRC_OFF, 0.0, DST_OFF;
    8: SRC_OFF, 0.0, DST_OFF;
    9: SRC_OFF, 0.0, DST_OFF;
    10: SRC_OFF, 0.0, DST_OFF;
    ]),
};

const VOICES: usize = 6;
/// Samples per control tick: envelopes, LFOs, ramps and the matrix run once per tick.
const CONTROL: usize = 16;
const STACK: usize = 16;
/// Level into the filter, and of each voice at the output.
const MIX: f32 = 0.5;
const OUT: f32 = 0.4;

#[inline]
fn xorshift(state: &mut u32) -> f32 {
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *state = x;
    (x >> 8) as f32 * (2.0 / 16_777_216.0) - 1.0
}

/// Delay, then ADSR; run at control rate.
#[derive(Clone, Default)]
struct Dadsr {
    adsr: Adsr,
    /// Ticks left before the ADSR starts, while `pending`.
    wait: u32,
    pending: bool,
}

impl Dadsr {
    fn gate_on(&mut self, delay_ticks: u32) {
        if delay_ticks == 0 {
            self.pending = false;
            self.adsr.gate_on();
        } else {
            self.pending = true;
            self.wait = delay_ticks;
        }
    }

    fn gate_off(&mut self) {
        self.pending = false;
        self.adsr.gate_off();
    }

    fn is_active(&self) -> bool {
        self.pending || self.adsr.is_active()
    }

    fn next(&mut self) -> f32 {
        if self.pending {
            self.wait = self.wait.saturating_sub(1);
            if self.wait == 0 {
                self.pending = false;
                self.adsr.gate_on();
            }
        }
        self.adsr.next()
    }
}

/// One voice's LFO, at control rate.
#[derive(Clone, Default)]
struct VoiceLfo {
    phase: f32,
    held: f32,
    out: f32,
}

impl VoiceLfo {
    /// Advances by `inc` cycles; returns the lagged output.
    fn advance(&mut self, inc: f32, wave: u8, lag: f32, rng: &mut u32) -> f32 {
        self.phase += inc;
        let wrapped = self.phase >= 1.0;
        if wrapped {
            self.phase = self.phase.fract();
        }
        let p = self.phase;
        let raw = match wave {
            1 => 2.0 * p - 1.0,
            2 => 1.0 - 2.0 * p,
            3 => {
                if p < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
            4 => {
                if wrapped {
                    self.held = xorshift(rng);
                }
                self.held
            }
            5 => xorshift(rng),
            _ => 1.0 - 4.0 * (p - 0.5).abs(),
        };
        self.out += (raw - self.out) * lag;
        self.out
    }
}

struct Voice {
    pitch: u8,
    velocity: f32,
    age: u64,
    held: bool,
    glide: Glide,
    dco1: Vco,
    dco2: Vco,
    filter: OtaLowpass,
    env: [Dadsr; 3],
    lfo: [VoiceLfo; 2],
    ramp: [f32; 2],
    /// Per-note random value, fixed at note-on.
    random: f32,
    rng: u32,
    noise: u32,
    pitch_drift: Drift,
    cut_drift: Drift,
    /// Unison spread (semitones) and pan.
    spread: f32,
    uni_pan: f32,
    /// The matrix's summed modulation per destination, as of the last tick.
    mods: [f32; N_DST],
    /// VCA gain per side at the end of the last tick, ramped from on the next.
    gain_l: f32,
    gain_r: f32,
}

#[derive(Clone, Copy)]
struct Slot {
    src: usize,
    amt: f32,
    dst: usize,
}

pub struct Matrix {
    sr: f32,
    tick_rate: f32,
    voices: Vec<Voice>,
    clock: u64,

    dco_freq: [f32; 2],
    dco_saw: [bool; 2],
    dco_pulse: [bool; 2],
    dco_pw: [f32; 2],
    dco2_noise: bool,
    detune: f32,
    sync: bool,
    click: bool,
    mix: f32,
    cutoff: f32,
    resonance: f32,
    vcf_env1: f32,
    vcf_fm: f32,
    key_track: f32,
    vel_sens: f32,
    /// Delay, attack, decay, sustain, release of each envelope.
    env_set: [[f32; 5]; 3],
    env_amp: [f32; 3],
    lfo_speed: [f32; 2],
    lfo_wave: [u8; 2],
    lfo_lag: [f32; 2],
    lfo_sync: [bool; 2],
    ramp_time: [f32; 2],
    slots: [Slot; SLOTS],
    glide_time: f32,
    /// 0 Poly, 1 Mono (every key retriggers), 2 Legato (overlapping keys glide, no retrigger).
    voice_mode: u8,
    unison: bool,
    unison_detune: f32,
    slop: f32,
    gain: f32,
    wheels: Wheels,
    bend_target: f32,
    bend: f32,

    stack: [u8; STACK],
    held: usize,
    arp: Arp,
}

impl Matrix {
    pub fn new(sample_rate: f32) -> Self {
        let tick_rate = sample_rate / CONTROL as f32;
        let voices = (0..VOICES as u32)
            .map(|i| {
                let mut pitch_drift = Drift::new(0x1234_5677 ^ (i * 7919 + 1));
                pitch_drift.set_rate(0.4, tick_rate);
                let mut cut_drift = Drift::new(0x7654_3211 ^ (i * 104_729 + 3));
                cut_drift.set_rate(0.25, tick_rate);
                Voice {
                    pitch: 60,
                    velocity: 0.0,
                    age: 0,
                    held: false,
                    glide: Glide::new(60.0),
                    dco1: Vco::default(),
                    dco2: Vco::default(),
                    filter: OtaLowpass::default(),
                    env: Default::default(),
                    lfo: Default::default(),
                    ramp: [0.0; 2],
                    random: 0.0,
                    rng: 0x9E37_79B9 ^ (i + 1).wrapping_mul(0x85EB_CA6B),
                    noise: 0x0BAD_5EED ^ (i + 1).wrapping_mul(0xC2B2_AE35),
                    pitch_drift,
                    cut_drift,
                    spread: 0.0,
                    uni_pan: 0.0,
                    mods: [0.0; N_DST],
                    gain_l: 0.0,
                    gain_r: 0.0,
                }
            })
            .collect();
        let off = Slot {
            src: SRC_OFF,
            amt: 0.0,
            dst: DST_OFF,
        };
        let mut s = Self {
            sr: sample_rate,
            tick_rate,
            voices,
            clock: 0,
            dco_freq: [0.0; 2],
            dco_saw: [true; 2],
            dco_pulse: [false; 2],
            dco_pw: [0.5; 2],
            dco2_noise: false,
            detune: 0.0,
            sync: false,
            click: false,
            mix: 0.5,
            cutoff: 2_500.0,
            resonance: 0.1,
            vcf_env1: 0.4,
            vcf_fm: 0.0,
            key_track: 0.5,
            vel_sens: 0.3,
            env_set: [[0.0, 0.01, 0.5, 0.5, 0.3]; 3],
            env_amp: [1.0; 3],
            lfo_speed: [5.0, 0.5],
            lfo_wave: [0; 2],
            lfo_lag: [1.0; 2],
            lfo_sync: [false; 2],
            ramp_time: [1.0, 3.0],
            slots: [off; SLOTS],
            glide_time: 0.0,
            voice_mode: 0,
            unison: false,
            unison_detune: 0.3,
            slop: 0.3,
            gain: 1.0,
            wheels: Wheels::new(tick_rate),
            bend_target: 0.0,
            bend: 0.0,
            stack: [0; STACK],
            held: 0,
            arp: Arp::new(),
        };
        for p in INFO.params {
            s.set_param(p.id, p.default);
        }
        s
    }

    fn update_envs(&mut self) {
        let rate = self.tick_rate;
        for v in &mut self.voices {
            for (e, set) in v.env.iter_mut().zip(&self.env_set) {
                e.adsr.set(set[1], set[2], set[3], set[4], rate);
            }
        }
    }

    fn update_unison(&mut self) {
        let n = (VOICES - 1) as f32;
        for (i, v) in self.voices.iter_mut().enumerate() {
            let pos = i as f32 / n * 2.0 - 1.0;
            if self.unison {
                v.spread = pos * self.unison_detune * 0.25;
                v.uni_pan = pos * 0.6;
            } else {
                v.spread = 0.0;
                v.uni_pan = 0.0;
            }
        }
    }

    fn start_voice(&mut self, i: usize, pitch: u8, velocity: f32, retrigger: bool) {
        let glide = self.glide_time;
        let delays = self.env_set.map(|e| (e[0] * self.tick_rate) as u32);
        let (click, lfo_sync) = (self.click, self.lfo_sync);
        let v = &mut self.voices[i];
        let first = !v.env[1].is_active();
        v.pitch = pitch;
        v.velocity = velocity.clamp(0.0, 1.0);
        v.held = true;
        if first {
            // Free-running oscillators start a fresh voice at a random phase.
            let (p1, p2) = (xorshift(&mut v.rng), xorshift(&mut v.rng));
            v.dco1.set_phase(p1);
            v.dco2.set_phase(p2);
            v.gain_l = 0.0;
            v.gain_r = 0.0;
            v.mods = [0.0; N_DST];
            v.filter.reset();
        }
        if click && retrigger {
            // Keyclick: both DCOs restart on every note, a hard and repeatable attack.
            v.dco1.set_phase(0.0);
            v.dco2.set_phase(0.0);
        }
        if first || glide <= 0.0 {
            v.glide.jump(pitch as f32);
        } else {
            v.glide.set_target(pitch as f32);
        }
        if retrigger || first {
            v.random = xorshift(&mut v.rng);
            v.ramp = [0.0; 2];
            for (e, &d) in v.env.iter_mut().zip(&delays) {
                e.gate_on(d);
            }
            for (l, &sync) in v.lfo.iter_mut().zip(&lfo_sync) {
                if sync {
                    l.phase = 0.0;
                }
            }
        }
    }

    fn remove(&mut self, pitch: u8) {
        if let Some(i) = self.stack[..self.held].iter().position(|&p| p == pitch) {
            self.stack.copy_within(i + 1..self.held, i);
            self.held -= 1;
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
            .position(|v| v.pitch == pitch && v.env[1].is_active())
            .or_else(|| self.voices.iter().position(|v| !v.env[1].is_active()))
            .unwrap_or_else(|| (0..VOICES).min_by_key(|&i| self.voices[i].age).unwrap_or(0));
        self.voices[i].age = self.clock;
        self.start_voice(i, pitch, velocity, true);
    }

    fn gate_off(v: &mut Voice) {
        v.held = false;
        for e in &mut v.env {
            e.gate_off();
        }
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
                Self::gate_off(&mut self.voices[0]);
            }
            return;
        }
        if self.unison {
            self.remove(pitch);
            if self.held > 0 {
                // Fall back to the last key still held, without retriggering.
                let note = self.stack[self.held - 1];
                for i in 0..VOICES {
                    let vel = self.voices[i].velocity;
                    self.start_voice(i, note, vel, false);
                }
                return;
            }
            self.voices.iter_mut().for_each(Self::gate_off);
            return;
        }
        self.voices
            .iter_mut()
            .filter(|v| v.pitch == pitch && v.held)
            .for_each(Self::gate_off);
    }

    fn release_voices(&mut self) {
        self.held = 0;
        self.voices.iter_mut().for_each(Self::gate_off);
    }

    /// Parses `m<n>_<field>` into (slot index, field).
    fn slot_param(id: &str) -> Option<(usize, &str)> {
        let (num, field) = id.strip_prefix('m')?.split_once('_')?;
        let n: usize = num.parse().ok()?;
        (1..=SLOTS).contains(&n).then_some((n - 1, field))
    }

    /// Parses `<prefix><1..=count>_<field>` into (index, field).
    fn indexed<'a>(id: &'a str, prefix: &str, count: usize) -> Option<(usize, &'a str)> {
        let rest = id.strip_prefix(prefix)?;
        let (num, field) = rest.split_once('_')?;
        let n: usize = num.parse().ok()?;
        (1..=count).contains(&n).then_some((n - 1, field))
    }

    fn set_indexed(&mut self, id: &str, value: f32) -> bool {
        let on = value >= 0.5;
        let pick = |n: usize| value.round().clamp(0.0, (n - 1) as f32) as usize;
        if let Some((i, field)) = Self::slot_param(id) {
            let s = &mut self.slots[i];
            match field {
                "src" => s.src = pick(SOURCES.len()),
                "amt" => s.amt = value.clamp(-1.0, 1.0),
                "dst" => s.dst = pick(DESTS.len()),
                _ => return false,
            }
            return true;
        }
        if let Some((i, field)) = Self::indexed(id, "e", 3) {
            let k = match field {
                "delay" => 0,
                "attack" => 1,
                "decay" => 2,
                "sustain" => 3,
                "release" => 4,
                "amp" => {
                    self.env_amp[i] = value.clamp(0.0, 1.0);
                    return true;
                }
                _ => return false,
            };
            self.env_set[i][k] = value.max(0.0);
            self.update_envs();
            return true;
        }
        if let Some((i, field)) = Self::indexed(id, "lfo", 2) {
            match field {
                "speed" => self.lfo_speed[i] = value.clamp(0.0, 30.0),
                "wave" => self.lfo_wave[i] = pick(LFO_WAVES.len()) as u8,
                "lag" => {
                    // Lag up to a second's time constant; none passes the wave straight.
                    let tau = value.clamp(0.0, 1.0).powi(2);
                    self.lfo_lag[i] = if tau <= 0.0 {
                        1.0
                    } else {
                        1.0 - (-1.0 / (tau * self.tick_rate)).exp()
                    };
                }
                "sync" => self.lfo_sync[i] = on,
                _ => return false,
            }
            return true;
        }
        if let Some((i, "time")) = Self::indexed(id, "ramp", 2) {
            self.ramp_time[i] = value.max(0.01);
            return true;
        }
        false
    }
}

impl Instrument for Matrix {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }

    fn set_param(&mut self, id: &str, value: f32) {
        if !value.is_finite() {
            return;
        }
        let on = value >= 0.5;
        match id {
            "dco1_freq" => self.dco_freq[0] = value.round(),
            "dco1_saw" => self.dco_saw[0] = on,
            "dco1_pulse" => self.dco_pulse[0] = on,
            "dco1_pw" => self.dco_pw[0] = value.clamp(0.0, 1.0),
            "sync" => self.sync = on,
            "click" => self.click = on,
            "dco2_freq" => self.dco_freq[1] = value.round(),
            "dco2_detune" => self.detune = value,
            "dco2_saw" => self.dco_saw[1] = on,
            "dco2_pulse" => self.dco_pulse[1] = on,
            "dco2_noise" => self.dco2_noise = on,
            "dco2_pw" => self.dco_pw[1] = value.clamp(0.0, 1.0),
            "mix" => self.mix = value.clamp(0.0, 1.0),
            "cutoff" => self.cutoff = value.clamp(20.0, 20_000.0),
            "resonance" => self.resonance = value.clamp(0.0, 1.0),
            "vcf_env1" => self.vcf_env1 = value.clamp(-1.0, 1.0),
            "vcf_fm" => self.vcf_fm = value.clamp(0.0, 1.0),
            "key_track" => self.key_track = value.clamp(0.0, 1.0),
            "vel_sens" => self.vel_sens = value.clamp(0.0, 1.0),
            "glide" => {
                self.glide_time = value;
                for v in &mut self.voices {
                    v.glide.set_time(value, self.tick_rate);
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
                self.update_unison();
            }
            "unison_detune" => {
                self.unison_detune = value;
                self.update_unison();
            }
            "slop" => self.slop = value.clamp(0.0, 1.0),
            "gain" => self.gain = db_to_gain(value),
            "bend_range" | "wheel_vib" => {
                self.wheels.set_param(id, value);
            }
            _ => {
                if self.set_indexed(id, value) {
                    return;
                }
                let was = self.arp.enabled();
                if self.arp.set_param(id, value) && !was && self.arp.enabled() {
                    // Notes played straight on the voices give way to the arpeggio.
                    self.release_voices();
                }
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
        if bend.is_finite() {
            self.bend_target = bend.clamp(-1.0, 1.0);
        }
    }

    fn mod_wheel(&mut self, amount: f32) {
        self.wheels.set_wheel(amount);
    }

    fn set_tempo(&mut self, bpm: f32) {
        self.arp.set_tempo(bpm);
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let n = left.len().min(right.len());
        let mut start = 0;
        while start < n {
            let len = (n - start).min(CONTROL);
            let step = self.arp.step(len, self.sr);
            if let Some(pitch) = step.off {
                self.voice_off(pitch);
            }
            if let Some((pitch, velocity)) = step.on {
                self.voice_on(pitch, velocity);
            }
            let end = start + len;
            self.render_tick(&mut left[start..end], &mut right[start..end]);
            start = end;
        }
    }
}

impl Matrix {
    /// One control tick (at most `CONTROL` samples): envelopes, LFOs, ramps and the matrix per
    /// voice, then the audio.
    fn render_tick(&mut self, left: &mut [f32], right: &mut [f32]) {
        let sr = self.sr;
        let len = left.len();
        let wheel_semis = self.wheels.tick();
        let wheel = self.wheels.wheel();
        self.bend += (self.bend_target - self.bend) * 0.2;
        let out = OUT * self.gain
            / if self.unison {
                VOICES as f32 * 0.4
            } else {
                1.0
            };
        let norm = |saw: bool, pulse: bool| {
            if saw && pulse {
                std::f32::consts::FRAC_1_SQRT_2
            } else {
                1.0
            }
        };
        let norm1 = norm(self.dco_saw[0], self.dco_pulse[0]);
        let norm2 = norm(self.dco_saw[1], self.dco_pulse[1]);
        let ramp_inc = self.ramp_time.map(|t| 1.0 / (t * self.tick_rate));
        let lfo_inc = self.lfo_speed.map(|hz| hz / self.tick_rate);
        let inv_len = 1.0 / len as f32;

        for v in self.voices.iter_mut() {
            if !v.env[1].is_active() {
                continue;
            }
            // Sources.
            let e = [v.env[0].next(), v.env[1].next(), v.env[2].next()];
            let env1_amp = (self.env_amp[0] + v.mods[D_ENV1]).clamp(0.0, 1.0);
            let mut src = [0.0f32; N_SRC + 1];
            src[S_ENV1] = e[0] * env1_amp;
            src[1] = e[1] * self.env_amp[1];
            src[2] = e[2] * self.env_amp[2];
            src[S_LFO1] = v.lfo[0].out;
            src[S_LFO1 + 1] = v.lfo[1].out;
            src[S_VEL] = v.velocity;
            src[S_KEY] = ((v.glide.target() - 60.0) / 64.0).clamp(-1.0, 1.0);
            src[S_WHEEL] = wheel;
            src[S_BEND] = self.bend;
            src[S_RAMP1] = v.ramp[0];
            src[S_RAMP1 + 1] = v.ramp[1];
            src[S_RANDOM] = v.random;

            // The matrix: off slots (source or destination) land in the unused last cells.
            let mut m = [0.0f32; N_DST + 1];
            for s in &self.slots {
                m[s.dst] += src[s.src] * s.amt;
            }
            for (dst, x) in v.mods.iter_mut().zip(&m) {
                *dst = x.clamp(-MOD_LIMIT, MOD_LIMIT);
            }
            let m = v.mods;

            for k in 0..2 {
                let inc = lfo_inc[k] * (m[D_LFO1 + k] * LFO_SPEED_OCT).exp2();
                v.lfo[k].advance(inc, self.lfo_wave[k], self.lfo_lag[k], &mut v.rng);
            }
            for (r, inc) in v.ramp.iter_mut().zip(ramp_inc) {
                *r = (*r + inc).min(1.0);
            }

            // Pitch, width, mix, filter, level.
            let pitch = v.glide.next();
            let base = pitch + wheel_semis + v.spread + v.pitch_drift.next() * self.slop * 0.12;
            let hz1 = midi_to_hz(base + self.dco_freq[0] + m[D_PITCH1] * PITCH_SEMIS);
            let hz2 = midi_to_hz(
                base + self.dco_freq[1] + self.detune * 0.01 + m[D_PITCH2] * PITCH_SEMIS,
            );
            v.dco1.set_freq(hz1, sr);
            v.dco2.set_freq(hz2, sr);
            let pw = |x: f32, d: f32| (0.05 + 0.9 * x + d * PW_DEPTH).clamp(0.05, 0.95);
            v.dco1.pw = pw(self.dco_pw[0], m[D_PW1]);
            v.dco2.pw = pw(self.dco_pw[1], m[D_PW2]);
            let mix = (self.mix + m[D_MIX]).clamp(0.0, 1.0);
            let (lvl1, lvl2) = ((1.0 - mix) * MIX, mix * MIX);
            let oct = (self.vcf_env1 * src[S_ENV1] * CUTOFF_OCT
                + self.key_track * (pitch - 60.0) / 12.0
                + m[D_CUTOFF] * CUTOFF_OCT
                + v.cut_drift.next() * self.slop * 0.2)
                .clamp(-12.0, 12.0);
            let fc = self.cutoff * oct.exp2();
            let res = (self.resonance + m[D_RES]).clamp(0.0, 1.0);
            v.filter.set(fc, res, sr);
            let vel = 1.0 - self.vel_sens * (1.0 - v.velocity);
            let amp = e[1] * self.env_amp[1] * vel * (1.0 + m[D_VCA]).clamp(0.0, 2.0) * out;
            let pan = (v.uni_pan + m[D_PAN]).clamp(-1.0, 1.0);
            let (sin, cos) = ((1.0 + pan) * std::f32::consts::FRAC_PI_4).sin_cos();
            let (tl, tr) = (
                amp * cos * std::f32::consts::SQRT_2,
                amp * sin * std::f32::consts::SQRT_2,
            );
            let (dl, dr) = ((tl - v.gain_l) * inv_len, (tr - v.gain_r) * inv_len);

            let fm = self.vcf_fm * 3.0;
            for (l, r) in left.iter_mut().zip(right.iter_mut()) {
                let o2 = v.dco2.next();
                if self.sync {
                    if let Some(f) = o2.wrapped {
                        v.dco1.sync(f);
                    }
                }
                let o1 = v.dco1.next();
                let x1 = (if self.dco_saw[0] { o1.saw } else { 0.0 }
                    + if self.dco_pulse[0] { o1.pulse } else { 0.0 })
                    * norm1;
                let x2 = if self.dco2_noise {
                    xorshift(&mut v.noise)
                } else {
                    (if self.dco_saw[1] { o2.saw } else { 0.0 }
                        + if self.dco_pulse[1] { o2.pulse } else { 0.0 })
                        * norm2
                };
                if fm > 0.0 {
                    v.filter.set(fc * (fm * x1).exp2(), res, sr);
                }
                let y = v.filter.process(x1 * lvl1 + x2 * lvl2);
                v.gain_l += dl;
                v.gain_r += dr;
                *l += y * v.gain_l;
                *r += y * v.gain_r;
            }
            v.gain_l = tl;
            v.gain_r = tr;
        }
    }
}

static PRESETS: &[Preset] = &[
    Preset {
        name: "Matrix Brass",
        tags: &["brass", "80s", "poly", "classic", "bright"],
        params: &[
            ("dco2_detune", 7.0),
            ("cutoff", 420.0),
            ("vcf_env1", 0.6),
            ("e1_attack", 0.09),
            ("e1_decay", 0.8),
            ("e1_sustain", 0.5),
            ("e1_release", 0.3),
            ("e2_attack", 0.04),
            ("e2_sustain", 1.0),
            ("e2_release", 0.3),
            // A little pitch blip on DCO-2 from a fast Env 3, and velocity into the filter.
            ("e3_attack", 0.001),
            ("e3_decay", 0.12),
            ("e3_sustain", 0.0),
            ("m1_amt", 0.25),
            ("m2_src", 2.0),
            ("m2_amt", 0.015),
            ("m2_dst", 1.0),
            ("m3_amt", 0.0),
        ],
    },
    Preset {
        name: "Sync Sweep Lead",
        tags: &["lead", "sync", "80s", "aggressive", "bright"],
        params: &[
            ("sync", 1.0),
            ("mix", 0.15),
            ("dco2_detune", 0.0),
            ("cutoff", 3_000.0),
            ("resonance", 0.2),
            ("vcf_env1", 0.2),
            ("glide", 0.05),
            ("e2_sustain", 1.0),
            ("e3_attack", 0.001),
            ("e3_decay", 0.9),
            ("e3_sustain", 0.2),
            // Env 3 sweeps the synced DCO-1 down an octave and a half; the wheel adds more.
            ("m2_src", 2.0),
            ("m2_amt", 0.75),
            ("m2_dst", 0.0),
            ("m3_amt", 0.008),
            ("m4_src", 7.0),
            ("m4_amt", 0.4),
            ("m4_dst", 0.0),
        ],
    },
    Preset {
        name: "Velvet PWM Pad",
        tags: &["pad", "pwm", "warm", "lush", "soft"],
        params: &[
            ("dco1_saw", 0.0),
            ("dco1_pulse", 1.0),
            ("dco1_pw", 0.35),
            ("dco2_saw", 0.0),
            ("dco2_pulse", 1.0),
            ("dco2_pw", 0.4),
            ("dco2_detune", 9.0),
            ("cutoff", 1_300.0),
            ("vcf_env1", 0.15),
            ("e1_attack", 1.2),
            ("e1_sustain", 0.7),
            ("e2_attack", 0.9),
            ("e2_sustain", 1.0),
            ("e2_release", 2.0),
            ("lfo1_speed", 0.6),
            ("lfo2_speed", 0.43),
            // Two slow LFOs on the widths, and Ramp 1 opening the filter as the chord holds.
            ("m2_src", 3.0),
            ("m2_amt", 0.35),
            ("m2_dst", 2.0),
            ("m3_src", 4.0),
            ("m3_amt", 0.35),
            ("m3_dst", 3.0),
            ("m4_src", 9.0),
            ("m4_amt", 0.15),
            ("m4_dst", 5.0),
            ("ramp1_time", 4.0),
            ("m5_src", 6.0),
            ("m5_amt", 0.5),
            ("m5_dst", 11.0),
            ("slop", 0.5),
        ],
    },
    Preset {
        name: "Ensemble Strings",
        tags: &["strings", "pad", "80s", "vintage", "wide"],
        params: &[
            ("dco2_detune", 12.0),
            ("cutoff", 2_200.0),
            ("vcf_env1", 0.12),
            ("e1_attack", 0.5),
            ("e1_sustain", 0.8),
            ("e2_attack", 0.4),
            ("e2_sustain", 1.0),
            ("e2_release", 1.2),
            ("lfo1_speed", 5.5),
            ("lfo2_speed", 6.3),
            ("lfo2_wave", 4.0),
            ("lfo2_lag", 0.4),
            ("m2_amt", 0.004),
            ("m3_src", 4.0),
            ("m3_amt", 0.005),
            ("m4_src", 5.0),
            ("m4_amt", 0.3),
            ("m4_dst", 7.0),
            ("m5_src", 11.0),
            ("m5_amt", 0.4),
            ("m5_dst", 11.0),
            ("slop", 0.6),
        ],
    },
    Preset {
        name: "Matrix Bass",
        tags: &["bass", "punchy", "analog", "percussive"],
        params: &[
            ("dco1_freq", -12.0),
            ("dco2_freq", -12.0),
            ("dco2_saw", 0.0),
            ("dco2_pulse", 1.0),
            ("dco2_detune", 3.0),
            ("click", 1.0),
            ("cutoff", 260.0),
            ("resonance", 0.3),
            ("vcf_env1", 0.6),
            ("key_track", 0.3),
            ("e1_decay", 0.3),
            ("e1_sustain", 0.1),
            ("e1_release", 0.15),
            ("e2_sustain", 0.8),
            ("e2_release", 0.12),
            ("m1_amt", 0.25),
            ("m2_src", 0.0),
            ("m2_amt", 0.3),
            ("m2_dst", 2.0),
            ("m3_amt", 0.0),
            ("gain", 2.0),
        ],
    },
    Preset {
        name: "Evolving Glass",
        tags: &["texture", "evolving", "ambient", "metallic", "pad"],
        params: &[
            ("dco1_saw", 0.0),
            ("dco1_pulse", 1.0),
            ("dco1_pw", 0.2),
            ("dco2_freq", 7.0),
            ("dco2_detune", 0.0),
            ("vcf_fm", 0.25),
            ("cutoff", 1_200.0),
            ("resonance", 0.5),
            ("vcf_env1", 0.2),
            ("e1_attack", 2.0),
            ("e1_sustain", 0.6),
            ("e2_attack", 1.5),
            ("e2_sustain", 1.0),
            ("e2_release", 2.5),
            ("e3_delay", 1.0),
            ("e3_attack", 3.0),
            ("e3_sustain", 1.0),
            ("lfo1_speed", 0.3),
            ("lfo1_wave", 4.0),
            ("lfo1_lag", 0.8),
            ("lfo2_speed", 0.12),
            // Lagged random LFO on the filter, Ramp 2 crossfading the DCOs, delayed Env 3
            // thinning the pulse.
            ("m2_dst", 5.0),
            ("m2_amt", 0.2),
            ("m3_src", 10.0),
            ("m3_amt", -0.6),
            ("m3_dst", 4.0),
            ("ramp2_time", 6.0),
            ("m4_src", 2.0),
            ("m4_amt", 0.5),
            ("m4_dst", 2.0),
            ("m5_src", 4.0),
            ("m5_amt", 0.6),
            ("m5_dst", 11.0),
        ],
    },
    Preset {
        name: "Tidal Texture",
        tags: &["texture", "evolving", "movement", "wide", "noise"],
        params: &[
            ("dco2_noise", 1.0),
            ("mix", 0.3),
            ("cutoff", 900.0),
            ("resonance", 0.55),
            ("vcf_env1", 0.1),
            ("e2_attack", 1.0),
            ("e2_sustain", 1.0),
            ("e2_release", 2.0),
            ("lfo1_speed", 0.15),
            ("lfo1_wave", 1.0),
            ("lfo2_speed", 0.3),
            ("m1_src", 3.0),
            ("m1_amt", 0.8),
            ("m1_dst", 11.0),
            ("m2_src", 4.0),
            ("m2_amt", 0.25),
            ("m2_dst", 5.0),
            ("m3_src", 7.0),
            ("m3_amt", 0.7),
            ("m3_dst", 8.0),
            ("m4_src", 9.0),
            ("m4_amt", 0.4),
            ("m4_dst", 4.0),
            ("ramp1_time", 5.0),
        ],
    },
    Preset {
        name: "Pluck Keys",
        tags: &["pluck", "keys", "percussive", "bright"],
        params: &[
            ("dco1_pulse", 1.0),
            ("dco1_pw", 0.3),
            ("mix", 0.4),
            ("cutoff", 700.0),
            ("resonance", 0.3),
            ("vcf_env1", 0.55),
            ("e1_decay", 0.3),
            ("e1_sustain", 0.0),
            ("e2_decay", 0.9),
            ("e2_sustain", 0.0),
            ("e2_release", 0.3),
            ("vel_sens", 0.5),
            ("m1_amt", 0.3),
            ("m2_src", 6.0),
            ("m2_amt", 0.15),
            ("m2_dst", 5.0),
            ("m3_src", 0.0),
            ("m3_amt", 0.3),
            ("m3_dst", 3.0),
        ],
    },
    Preset {
        name: "FM Bell",
        tags: &["bell", "metallic", "fm", "glassy"],
        params: &[
            ("dco1_saw", 0.0),
            ("dco1_pulse", 1.0),
            ("dco1_pw", 0.15),
            ("dco1_freq", 12.0),
            ("dco2_saw", 0.0),
            ("dco2_pulse", 1.0),
            ("mix", 0.6),
            ("vcf_fm", 0.6),
            ("cutoff", 1_500.0),
            ("resonance", 0.55),
            ("vcf_env1", 0.3),
            ("e1_decay", 1.5),
            ("e1_sustain", 0.0),
            ("e2_attack", 0.001),
            ("e2_decay", 2.5),
            ("e2_sustain", 0.0),
            ("e2_release", 1.5),
            ("vel_sens", 0.5),
            ("gain", -4.0),
            ("m2_src", 0.0),
            ("m2_amt", 0.4),
            ("m2_dst", 6.0),
            ("m3_src", 5.0),
            ("m3_amt", 0.2),
            ("m3_dst", 1.0),
        ],
    },
    Preset {
        name: "Accelerando Lead",
        tags: &["lead", "vibrato", "expressive", "mono"],
        params: &[
            ("dco1_pulse", 1.0),
            ("dco2_freq", 12.0),
            ("mix", 0.35),
            ("cutoff", 1_800.0),
            ("resonance", 0.3),
            ("vcf_env1", 0.35),
            ("glide", 0.1),
            ("e2_sustain", 1.0),
            ("lfo1_speed", 3.0),
            // Vibrato that speeds up as Ramp 1 rises, plus bend into the filter.
            ("m2_amt", 0.01),
            ("m3_amt", 0.01),
            ("m4_src", 9.0),
            ("m4_amt", 0.6),
            ("m4_dst", 8.0),
            ("m5_src", 8.0),
            ("m5_amt", 0.2),
            ("m5_dst", 5.0),
            ("ramp1_time", 2.5),
        ],
    },
    Preset {
        name: "Random Sparkle Arp",
        tags: &["arp", "sequence", "bright", "random", "pluck"],
        params: &[
            ("arp", 1.0),
            ("arp_range", 1.0),
            ("dco1_pulse", 1.0),
            ("dco1_saw", 0.0),
            ("mix", 0.3),
            ("cutoff", 1_100.0),
            ("resonance", 0.45),
            ("vcf_env1", 0.4),
            ("e1_decay", 0.2),
            ("e1_sustain", 0.0),
            ("e2_decay", 0.4),
            ("e2_sustain", 0.2),
            ("e2_release", 0.2),
            ("m1_src", 11.0),
            ("m1_amt", 0.25),
            ("m1_dst", 5.0),
            ("m2_src", 11.0),
            ("m2_amt", 0.7),
            ("m2_dst", 11.0),
            ("m3_src", 11.0),
            ("m3_amt", 0.3),
            ("m3_dst", 2.0),
        ],
    },
    Preset {
        name: "Unison Hoover",
        tags: &["lead", "unison", "fat", "rave", "mono"],
        params: &[
            ("unison", 1.0),
            ("unison_detune", 0.6),
            ("gain", 3.0),
            ("dco1_pulse", 1.0),
            ("dco2_freq", -12.0),
            ("cutoff", 2_500.0),
            ("resonance", 0.15),
            ("vcf_env1", 0.2),
            ("glide", 0.15),
            ("e2_sustain", 1.0),
            ("e3_attack", 0.001),
            ("e3_decay", 0.25),
            ("e3_sustain", 0.0),
            ("lfo1_speed", 4.5),
            // A downward scoop from Env 3 on both DCOs and LFO 1 on the widths.
            ("m2_src", 2.0),
            ("m2_amt", -0.1),
            ("m2_dst", 0.0),
            ("m3_src", 2.0),
            ("m3_amt", -0.1),
            ("m3_dst", 1.0),
            ("m4_src", 3.0),
            ("m4_amt", 0.3),
            ("m4_dst", 2.0),
        ],
    },
    Preset {
        name: "Delayed Swell",
        tags: &["pad", "swell", "cinematic", "evolving"],
        params: &[
            ("dco2_detune", 8.0),
            ("cutoff", 600.0),
            ("vcf_env1", 0.0),
            ("e2_attack", 0.6),
            ("e2_sustain", 1.0),
            ("e2_release", 1.8),
            ("e3_delay", 0.4),
            ("e3_attack", 1.5),
            ("e3_sustain", 1.0),
            ("lfo2_speed", 5.0),
            ("lfo2_wave", 0.0),
            // Env 3, after its delay, opens the filter; LFO 2 tremolo; slow Ramp 2 widens.
            ("m2_src", 2.0),
            ("m2_amt", 0.4),
            ("m2_dst", 5.0),
            ("m3_src", 4.0),
            ("m3_amt", 0.15),
            ("m3_dst", 7.0),
            ("m4_src", 6.0),
            ("m4_amt", 0.6),
            ("m4_dst", 11.0),
        ],
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wheels::test_util::{peak, pitch};

    const SR: f32 = 48_000.0;

    fn render(s: &mut Matrix, n: usize) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
        s.render(&mut l, &mut r);
        (l, r)
    }

    /// A clean single-DCO patch: no slop, DCO-1 only, no velocity routing.
    fn clean() -> Matrix {
        let mut s = Matrix::new(SR);
        s.set_param("slop", 0.0);
        s.set_param("mix", 0.0);
        s.set_param("m1_src", SRC_OFF as f32);
        s
    }

    #[test]
    fn a_note_sounds_and_releases_to_silence() {
        let mut s = Matrix::new(SR);
        s.note_on(60, 1.0);
        let (l, r) = render(&mut s, 9_600);
        assert!(l.iter().chain(&r).all(|x| x.is_finite()));
        let p = peak(&l);
        assert!(p > 0.05 && p < 1.0, "peak {p}");
        s.note_off(60);
        render(&mut s, 24_000);
        let (l, _) = render(&mut s, 4_800);
        assert!(peak(&l) < 1e-4, "tail {}", peak(&l));
        assert!(s.voices.iter().all(|v| !v.env[1].is_active()));
    }

    #[test]
    fn renders_are_reproducible() {
        let run = || {
            let mut s = Matrix::new(SR);
            s.set_param("lfo1_wave", 5.0);
            s.set_param("m4_src", 3.0);
            s.set_param("m4_amt", 0.3);
            s.set_param("m4_dst", 5.0);
            s.set_param("m5_src", 11.0);
            s.set_param("m5_amt", 0.5);
            s.set_param("m5_dst", 11.0);
            for p in [48, 55, 60] {
                s.note_on(p, 0.7);
            }
            let (mut l, r) = render(&mut s, 6_000);
            l.extend(r);
            l
        };
        assert_eq!(run(), run());
    }

    #[test]
    fn a_slot_routing_lfo_to_pitch_moves_the_pitch_and_amount_zero_does_nothing() {
        let tone = |amount: f32| {
            let mut s = clean();
            // A slow square LFO restarted by the key: up for the first second.
            s.set_param("lfo1_wave", 3.0);
            s.set_param("lfo1_speed", 0.5);
            s.set_param("lfo1_sync", 1.0);
            s.set_param("m4_src", S_LFO1 as f32);
            s.set_param("m4_amt", amount);
            s.set_param("m4_dst", D_PITCH1 as f32);
            s.note_on(48, 1.0);
            render(&mut s, 4_800);
            render(&mut s, 9_600).0
        };
        let base = tone(0.0);
        let f0 = pitch(&base, SR);
        assert!((f0 / midi_to_hz(48.0) - 1.0).abs() < 0.02, "base {f0}");
        // 0.5 of the 24-semitone range: an octave up.
        let f1 = pitch(&tone(0.5), SR);
        let semis = 12.0 * (f1 / f0).log2();
        assert!((semis - 12.0).abs() < 0.3, "{f0} -> {f1} = {semis} st");
        // Zero depth leaves the default patch untouched, bit for bit.
        let mut plain = clean();
        plain.set_param("lfo1_wave", 3.0);
        plain.set_param("lfo1_speed", 0.5);
        plain.set_param("lfo1_sync", 1.0);
        plain.note_on(48, 1.0);
        render(&mut plain, 4_800);
        assert_eq!(render(&mut plain, 9_600).0, base);
    }

    #[test]
    fn off_slots_are_inert() {
        let play = |setup: &dyn Fn(&mut Matrix)| {
            let mut s = Matrix::new(SR);
            setup(&mut s);
            s.mod_wheel(1.0);
            s.note_on(60, 0.9);
            s.note_on(64, 0.5);
            let (mut l, r) = render(&mut s, 6_000);
            l.extend(r);
            l
        };
        let base = play(&|_| {});
        let src_off = play(&|s| {
            s.set_param("m6_src", SRC_OFF as f32);
            s.set_param("m6_amt", 1.0);
            s.set_param("m6_dst", D_CUTOFF as f32);
        });
        let dst_off = play(&|s| {
            s.set_param("m7_src", S_WHEEL as f32);
            s.set_param("m7_amt", -1.0);
            s.set_param("m7_dst", DST_OFF as f32);
        });
        assert_eq!(src_off, base);
        assert_eq!(dst_off, base);
    }

    #[test]
    fn every_source_into_every_destination_stays_finite_and_bounded() {
        for (src, src_name) in SOURCES.iter().enumerate() {
            for (dst, dst_name) in DESTS.iter().enumerate() {
                for amt in [1.0, -1.0] {
                    let mut s = Matrix::new(SR);
                    s.set_param("ramp1_time", 0.05);
                    s.set_param("ramp2_time", 0.05);
                    s.set_param("e3_attack", 0.01);
                    s.set_param("lfo1_wave", 5.0);
                    s.set_param("m10_src", src as f32);
                    s.set_param("m10_amt", amt);
                    s.set_param("m10_dst", dst as f32);
                    s.mod_wheel(1.0);
                    s.pitch_bend(0.7);
                    s.note_on(40, 1.0);
                    s.note_on(76, 0.6);
                    let (l, r) = render(&mut s, 6_000);
                    let label = format!("{src_name} -> {dst_name} x{amt}");
                    assert!(l.iter().chain(&r).all(|x| x.is_finite()), "{label}");
                    let p = peak(&l).max(peak(&r));
                    assert!(p < 3.0, "{label}: peak {p}");
                    s.all_notes_off();
                    render(&mut s, 24_000);
                    let (l, r) = render(&mut s, 2_400);
                    assert!(peak(&l).max(peak(&r)) < 1e-3, "{label}: no release");
                }
            }
        }
    }

    #[test]
    fn envelope_delay_holds_the_note_back() {
        let mut s = clean();
        s.set_param("e2_delay", 0.1);
        s.note_on(60, 1.0);
        let (early, _) = render(&mut s, 2_400);
        assert!(peak(&early) < 1e-4, "sounding during the delay");
        let (late, _) = render(&mut s, 7_200);
        assert!(peak(&late) > 0.05);
    }

    #[test]
    fn wheels_bend_the_pitch_and_stay_in_range() {
        let mut s = clean();
        crate::wheels::test_util::check_wheels(&mut s, 57, 1.0);
    }

    #[test]
    fn presets_are_valid_tagged_and_in_range() {
        assert!((12..=16).contains(&PRESETS.len()));
        for preset in PRESETS {
            assert!(!preset.tags.is_empty(), "{}: no tags", preset.name);
            assert!(
                preset.params.iter().any(|(id, _)| id.ends_with("_src")),
                "{}: does not use the matrix",
                preset.name
            );
            let mut s = Matrix::new(SR);
            for &(id, value) in preset.params {
                let p = INFO.params.iter().find(|p| p.id == id);
                let p = p.unwrap_or_else(|| panic!("{}: unknown param {id}", preset.name));
                assert!(value >= p.min && value <= p.max, "{}: {id}", preset.name);
                s.set_param(id, value);
            }
            for pitch in [48, 55, 60, 64, 67] {
                s.note_on(pitch, 1.0);
            }
            let (l, r) = render(&mut s, 24_000);
            assert!(l.iter().chain(&r).all(|x| x.is_finite()), "{}", preset.name);
            let p = peak(&l).max(peak(&r));
            assert!(p > 0.01 && p < 1.0, "{}: peak {p}", preset.name);
        }
    }

    #[test]
    fn unison_stacks_every_voice() {
        let mut s = Matrix::new(SR);
        s.set_param("unison", 1.0);
        s.note_on(48, 1.0);
        s.note_on(55, 1.0);
        assert!(s.voices.iter().all(|v| v.pitch == 55 && v.held));
        s.note_off(55);
        assert!(s.voices.iter().all(|v| v.pitch == 48 && v.held));
        s.note_off(48);
        assert!(s.voices.iter().all(|v| !v.held));
    }

    #[test]
    fn mono_and_legato_play_one_voice_and_return_to_held_keys() {
        for mode in [1.0, 2.0] {
            let mut s = Matrix::new(SR);
            s.set_param("voice_mode", mode);
            s.note_on(60, 1.0);
            s.note_on(64, 1.0);
            s.note_on(67, 1.0);
            let sounding = |s: &Matrix| s.voices.iter().filter(|v| v.held).count();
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
    fn poly_is_the_default_and_plays_chords() {
        let mut s = Matrix::new(SR);
        s.note_on(60, 1.0);
        s.note_on(64, 1.0);
        assert_eq!(s.voices.iter().filter(|v| v.held).count(), 2);
    }
}
