//! Four-operator FM synth in the spirit of the Yamaha DX100/TX81Z and the YM2612 (Mega Drive):
//! the eight classic 4-op algorithms, per-operator ratio, detune, output level, ADSR and
//! velocity sensitivity, feedback on operator 4, vibrato and envelope rate scaling, plus
//! unison: up to four detuned voices per note, spread across the stereo field. Mono and
//! Legato modes play one note (stacked in unison) that returns to earlier held keys, with
//! constant-time portamento.
//!
//! Operator 4 is the top of every stack (it carries the feedback); operator 1 is always a
//! carrier. Output levels follow the DX curve (about 0.75 dB per 1/99th), so a modulator at
//! 0.6-0.75 gives the gentle bark of an e-piano and 0.9+ the clang of a bell.

use crate::arp::{self, Arp};
use crate::wheels::{self, Wheels};
use studio_device::{
    db_to_gain, midi_to_hz, DeviceInfo, DeviceRole, Instrument, ParamInfo, Preset, Unit,
};
use studio_dsp::fm_op::{level_to_gain, MAX_INDEX};
use studio_dsp::{Adsr, DcBlocker, FmOp, Glide, Lfo, LfoShape, StealFade};

macro_rules! fm4_params {
    ($(($op:literal, $group:literal, $level:expr)),* ; $($global:expr),* $(,)?) => {
        &[
            $(
                ParamInfo::new(concat!($op, "_ratio"), "Ratio", 0.5, 16.0, 1.0, Unit::Ratio)
                    .group($group),
                ParamInfo::new(concat!($op, "_detune"), "Detune", -50.0, 50.0, 0.0, Unit::Cents)
                    .group($group),
                ParamInfo::new(concat!($op, "_level"), "Level", 0.0, 1.0, $level, Unit::Normal)
                    .group($group),
                ParamInfo::new(concat!($op, "_attack"), "Attack", 0.0, 10.0, 0.002, Unit::Seconds)
                    .group($group),
                ParamInfo::new(concat!($op, "_decay"), "Decay", 0.0, 20.0, 1.0, Unit::Seconds)
                    .group($group),
                ParamInfo::new(concat!($op, "_sustain"), "Sustain", 0.0, 1.0, 0.6, Unit::Normal)
                    .group($group),
                ParamInfo::new(concat!($op, "_release"), "Release", 0.0, 20.0, 0.3, Unit::Seconds)
                    .group($group),
                ParamInfo::new(concat!($op, "_vel"), "Velocity", 0.0, 1.0, 0.3, Unit::Normal)
                    .group($group),
            )*
            $($global),*
        ]
    };
}

const ALGO_NAMES: &[&str] = &[
    "1: 4>3>2>1",
    "2: (4+3)>2>1",
    "3: (4 + 3>2)>1",
    "4: (4>3 + 2)>1",
    "5: 4>3 + 2>1",
    "6: 4>(3, 2, 1)",
    "7: 4>3 + 2 + 1",
    "8: 4 + 3 + 2 + 1",
];

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "synth.fm4",
    name: "FM4",
    role: DeviceRole::Instrument,
    category: "FM",
    description: "4-operator FM in the DX100/TX81Z/Mega Drive mould: 8 algorithms, feedback, \
                  per-op ratio/level/ADSR. E-pianos, slap basses, bells, brass, 80s leads.",
    params: fm4_params!(
        ("op1", "Op 1", 1.0),
        ("op2", "Op 2", 0.7),
        ("op3", "Op 3", 0.0),
        ("op4", "Op 4", 0.0);
        ParamInfo::choice("algorithm", "Algorithm", ALGO_NAMES, 0).group("Global"),
        ParamInfo::new("feedback", "Feedback", 0.0, 1.0, 0.0, Unit::Normal).group("Global"),
        ParamInfo::new("rate_scale", "Rate Scaling", 0.0, 1.0, 0.3, Unit::Normal).group("Global"),
        ParamInfo::new("transpose", "Transpose", -24.0, 24.0, 0.0, Unit::Semitones)
            .group("Global"),
        ParamInfo::new("vib_rate", "Vibrato Rate", 0.1, 12.0, 5.5, Unit::Hz).group("Global"),
        ParamInfo::new("vib_depth", "Vibrato Depth", 0.0, 1.0, 0.0, Unit::Normal)
            .group("Global"),
        ParamInfo::new("unison", "Unison", 1.0, MAX_UNISON as f32, 1.0, Unit::Generic)
            .group("Unison"),
        ParamInfo::new("detune", "Detune", 0.0, 50.0, 12.0, Unit::Cents).group("Unison"),
        ParamInfo::new("spread", "Spread", 0.0, 1.0, 0.7, Unit::Normal).group("Unison"),
        ParamInfo::choice("voice_mode", "Mode", &["Poly", "Mono", "Legato"], 0).group("Voice"),
        ParamInfo::new("portamento", "Portamento", 0.0, 2.0, 0.0, Unit::Seconds).group("Voice"),
        ParamInfo::new("gain", "Gain", -48.0, 12.0, 0.0, Unit::Db),
        wheels::BEND_RANGE,
        wheels::WHEEL_VIB,
        arp::MODE,
        arp::RANGE,
        arp::RATE,
        arp::GATE,
        arp::HOLD,
    ),
};

/// One algorithm: for each operator (index 0 = op 1), a bit mask of the operators that
/// modulate it (bit j = op j+1), and the mask of carriers. Every modulator has a higher number
/// than what it modulates, so running op 4 down to op 1 resolves each sample in one pass.
#[derive(Debug, Clone, Copy)]
struct Algo {
    mods: [u8; 4],
    carriers: u8,
}

const ALGOS: [Algo; 8] = [
    Algo {
        mods: [0b0010, 0b0100, 0b1000, 0],
        carriers: 0b0001,
    },
    Algo {
        mods: [0b0010, 0b1100, 0, 0],
        carriers: 0b0001,
    },
    Algo {
        mods: [0b1010, 0b0100, 0, 0],
        carriers: 0b0001,
    },
    Algo {
        mods: [0b0110, 0, 0b1000, 0],
        carriers: 0b0001,
    },
    Algo {
        mods: [0b0010, 0, 0b1000, 0],
        carriers: 0b0101,
    },
    Algo {
        mods: [0b1000, 0b1000, 0b1000, 0],
        carriers: 0b0111,
    },
    Algo {
        mods: [0, 0, 0b1000, 0],
        carriers: 0b0111,
    },
    Algo {
        mods: [0, 0, 0, 0],
        carriers: 0b1111,
    },
];

const VOICES: usize = 12;
/// Spare slots where stolen voices fade out (see [`StealFade`]): enough for a unison stack.
const TAILS: usize = MAX_UNISON;
/// Most voices one note can stack.
const MAX_UNISON: usize = 4;
const CONTROL: usize = 16;
/// Keys the Mono and Legato modes remember, for returning to an earlier held key.
const MAX_KEYS: usize = 16;
/// One carrier at full level peaks at this.
const OUT: f32 = 0.24;

#[derive(Debug, Clone, Copy)]
struct OpParams {
    ratio: f32,
    detune: f32,
    /// Ratio times the detune factor.
    factor: f32,
    gain: f32,
    adsr: [f32; 4],
    vel: f32,
}

impl Default for OpParams {
    fn default() -> Self {
        Self {
            ratio: 1.0,
            detune: 0.0,
            factor: 1.0,
            gain: 0.0,
            adsr: [0.002, 1.0, 0.6, 0.3],
            vel: 0.3,
        }
    }
}

struct Voice {
    pitch: u8,
    velocity: f32,
    age: u64,
    held: bool,
    /// Envelope time multiplier from rate scaling, fixed at note-on.
    time_scale: f32,
    /// Pitch multiplier from the unison detune, fixed at note-on (1 without unison).
    detune: f32,
    /// Left/right output gain: the unison pan and 1/sqrt(n) (both 1 without unison).
    out: [f32; 2],
    ops: [FmOp; 4],
    envs: [Adsr; 4],
    /// The pitch it sounds at (semitones), gliding to `pitch` with portamento.
    glide: Glide,
    /// Fading out after being stolen (only in a tail slot).
    fade: StealFade,
}

impl Voice {
    /// Silent, envelopes from zero.
    fn reset(&mut self) {
        for e in &mut self.envs {
            e.reset();
        }
        self.fade.clear();
    }
}

pub struct Fm4 {
    sr: f32,
    /// Output coupling: feedback and some algorithms leave an offset.
    dc: [DcBlocker; 2],
    voices: Vec<Voice>,
    clock: u64,
    ops: [OpParams; 4],
    algo: usize,
    feedback: f32,
    rate_scale: f32,
    transpose: f32,
    vib_depth: f32,
    vib: Lfo,
    gain: f32,
    unison: usize,
    /// Total unison detune, lowest to highest voice, in cents.
    uni_detune: f32,
    uni_spread: f32,
    /// Bend, and the mod wheel, which deepens the vibrato by up to `wheel_vib` semitones.
    wheels: Wheels,
    wheel_vib: f32,
    arp: Arp,
    /// 0 Poly, 1 Mono (every key retriggers), 2 Legato (overlapping keys glide, no retrigger).
    voice_mode: u8,
    portamento: f32,
    /// The last note played, where portamento glides from.
    last_pitch: Option<u8>,
    /// Keys held down in Mono and Legato, oldest first, with their velocities.
    keys: [(u8, f32); MAX_KEYS],
    nkeys: usize,
}

impl Fm4 {
    pub fn new(sample_rate: f32) -> Self {
        let voices = (0..VOICES + TAILS)
            .map(|_| Voice {
                pitch: 0,
                velocity: 0.0,
                age: 0,
                held: false,
                time_scale: 1.0,
                detune: 1.0,
                out: [1.0; 2],
                ops: Default::default(),
                envs: Default::default(),
                glide: Glide::new(60.0),
                fade: StealFade::default(),
            })
            .collect();
        let mut s = Self {
            sr: sample_rate,
            dc: [DcBlocker::new(5.0, sample_rate); 2],
            voices,
            clock: 0,
            ops: [OpParams::default(); 4],
            algo: 0,
            feedback: 0.0,
            rate_scale: 0.3,
            transpose: 0.0,
            vib_depth: 0.0,
            vib: Lfo::new(LfoShape::Sine),
            gain: 1.0,
            unison: 1,
            uni_detune: 12.0,
            uni_spread: 0.7,
            wheels: Wheels::new(sample_rate / CONTROL as f32),
            wheel_vib: 0.0,
            arp: Arp::new(),
            voice_mode: 0,
            portamento: 0.0,
            last_pitch: None,
            keys: [(0, 0.0); MAX_KEYS],
            nkeys: 0,
        };
        for p in INFO.params {
            s.set_param(p.id, p.default);
        }
        s
    }

    fn set_env(&mut self, op: usize, voice: usize) {
        let [a, d, s, r] = self.ops[op].adsr;
        let v = &mut self.voices[voice];
        let k = v.time_scale;
        v.envs[op].set(a * k, d * k, s, r * k, self.sr);
    }

    fn voice_active(&self, v: &Voice) -> bool {
        let carriers = ALGOS[self.algo].carriers;
        (0..4).any(|k| carriers & (1 << k) != 0 && v.envs[k].is_active())
    }

    fn voice_on(&mut self, pitch: u8, velocity: f32) {
        self.clock += 1;
        let n = self.unison.clamp(1, MAX_UNISON);
        // Pick n voices: those already sounding this pitch (a retrigger), then free ones, then
        // the oldest others.
        let mut slots = [usize::MAX; MAX_UNISON];
        let mut count = 0;
        for i in 0..VOICES {
            if count < n && self.voices[i].pitch == pitch && self.voice_active(&self.voices[i]) {
                slots[count] = i;
                count += 1;
            }
        }
        for i in 0..VOICES {
            if count < n && !slots.contains(&i) && !self.voice_active(&self.voices[i]) {
                slots[count] = i;
                count += 1;
            }
        }
        while count < n {
            let oldest = (0..VOICES)
                .filter(|i| !slots.contains(i))
                .min_by_key(|&i| self.voices[i].age)
                .unwrap_or(0);
            if self.voice_active(&self.voices[oldest]) {
                // Stealing: the old note fades out in a tail slot (a free one, else the one
                // furthest along) and this note starts afresh where it was.
                let rank = |s: &Self, t: usize| {
                    if s.voice_active(&s.voices[t]) {
                        s.voices[t].fade.progress()
                    } else {
                        2.0
                    }
                };
                let t = (VOICES..VOICES + TAILS)
                    .max_by(|&a, &b| rank(self, a).total_cmp(&rank(self, b)))
                    .unwrap_or(VOICES);
                self.voices.swap(oldest, t);
                self.voices[t].fade.start(self.sr);
                self.voices[t].held = false;
                self.voices[oldest].reset();
            }
            slots[count] = oldest;
            count += 1;
        }
        let time_scale = (-self.rate_scale * (pitch as f32 - 60.0) / 24.0).exp2();
        let unison_gain = 1.0 / (n as f32).sqrt();
        let from = self.last_pitch.filter(|_| self.portamento > 0.0);
        for (j, &i) in slots.iter().take(n).enumerate() {
            let restart = !self.voice_active(&self.voices[i]);
            // Position in the stack, -1 (lowest, left) ..= 1 (highest, right).
            let t = if n > 1 {
                2.0 * j as f32 / (n - 1) as f32 - 1.0
            } else {
                0.0
            };
            let pan = t * self.uni_spread;
            {
                let v = &mut self.voices[i];
                v.pitch = pitch;
                match from {
                    Some(from) => {
                        v.glide.jump(from as f32);
                        v.glide.set_target(pitch as f32);
                    }
                    None => v.glide.jump(pitch as f32),
                }
                v.velocity = velocity.clamp(0.0, 1.0);
                v.age = self.clock;
                v.held = true;
                v.time_scale = time_scale;
                v.detune = if n > 1 {
                    (t * 0.5 * self.uni_detune / 1200.0).exp2()
                } else {
                    1.0
                };
                v.out = [
                    (1.0 - pan.max(0.0)) * unison_gain,
                    (1.0 + pan.min(0.0)) * unison_gain,
                ];
            }
            for op in 0..4 {
                self.set_env(op, i);
            }
            let v = &mut self.voices[i];
            for k in 0..4 {
                // Key sync for a fresh voice so attacks are consistent; a retriggered voice
                // keeps running to avoid clicks.
                if restart {
                    v.ops[k].reset();
                    if j > 0 {
                        // Each stacked voice starts at its own phase so the stack does not
                        // begin as one loud in-phase spike.
                        let phase = (j as f32 * 0.618_034 + k as f32 * 0.271_828).fract();
                        advance_phase(&mut v.ops[k], phase, self.sr);
                    }
                }
                v.envs[k].gate_on();
            }
        }
        self.last_pitch = Some(pitch);
    }

    /// Moves the held voices to `pitch` (gliding with portamento), retriggering their
    /// envelopes in Mono; plays it afresh when nothing is held.
    fn retune(&mut self, pitch: u8, velocity: f32, retrigger: bool) {
        if !self.voices.iter().any(|v| v.held) {
            self.voice_on(pitch, velocity);
            return;
        }
        self.clock += 1;
        let time_scale = (-self.rate_scale * (pitch as f32 - 60.0) / 24.0).exp2();
        for i in 0..VOICES {
            if !self.voices[i].held {
                continue;
            }
            let v = &mut self.voices[i];
            v.pitch = pitch;
            v.glide.set_target(pitch as f32);
            v.age = self.clock;
            if retrigger {
                // A retriggered note takes its own key's rate scaling, as a fresh one would.
                v.velocity = velocity.clamp(0.0, 1.0);
                v.time_scale = time_scale;
                for op in 0..4 {
                    self.set_env(op, i);
                }
                for e in &mut self.voices[i].envs {
                    e.gate_on();
                }
            }
        }
        self.last_pitch = Some(pitch);
    }

    /// A key (or an arpeggio step) goes down: Poly plays it on its own voices; Mono and
    /// Legato move the one sounding note to it.
    fn key_on(&mut self, pitch: u8, velocity: f32) {
        if self.voice_mode == 0 {
            self.voice_on(pitch, velocity);
            return;
        }
        let legato = self.voice_mode == 2 && self.nkeys > 0;
        self.forget_key(pitch);
        if self.nkeys == MAX_KEYS {
            self.keys.copy_within(1.., 0);
            self.nkeys -= 1;
        }
        self.keys[self.nkeys] = (pitch, velocity);
        self.nkeys += 1;
        self.retune(pitch, velocity, !legato);
    }

    /// A key comes up: in Mono and Legato the note returns to the latest key still held.
    fn key_off(&mut self, pitch: u8) {
        if self.voice_mode == 0 {
            self.voice_off(pitch);
            return;
        }
        let was_top = self.nkeys > 0 && self.keys[self.nkeys - 1].0 == pitch;
        self.forget_key(pitch);
        if !was_top {
            return;
        }
        match self.nkeys {
            0 => self.voice_off(pitch),
            n => {
                let (p, vel) = self.keys[n - 1];
                self.retune(p, vel, self.voice_mode == 1);
            }
        }
    }

    fn forget_key(&mut self, pitch: u8) {
        if let Some(i) = self.keys[..self.nkeys].iter().position(|k| k.0 == pitch) {
            self.keys.copy_within(i + 1..self.nkeys, i);
            self.nkeys -= 1;
        }
    }

    fn release_voices(&mut self) {
        for v in &mut self.voices {
            v.held = false;
            for e in &mut v.envs {
                e.gate_off();
            }
        }
    }

    fn voice_off(&mut self, pitch: u8) {
        for v in self
            .voices
            .iter_mut()
            .filter(|v| v.pitch == pitch && v.held)
        {
            v.held = false;
            for e in &mut v.envs {
                e.gate_off();
            }
        }
    }
}

impl Instrument for Fm4 {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }

    fn set_param(&mut self, id: &str, value: f32) {
        if let Some((op, field)) = id
            .strip_prefix("op")
            .and_then(|rest| rest.split_once('_'))
            .and_then(|(n, field)| Some((n.parse::<usize>().ok()?.checked_sub(1)?, field)))
        {
            if op >= 4 {
                return;
            }
            let p = &mut self.ops[op];
            let mut env = false;
            match field {
                "ratio" => p.ratio = value,
                "detune" => p.detune = value,
                "level" => p.gain = level_to_gain(value * 99.0),
                "attack" => (p.adsr[0], env) = (value, true),
                "decay" => (p.adsr[1], env) = (value, true),
                "sustain" => (p.adsr[2], env) = (value, true),
                "release" => (p.adsr[3], env) = (value, true),
                "vel" => p.vel = value,
                _ => return,
            }
            p.factor = p.ratio * (p.detune / 1200.0).exp2();
            if env {
                for v in 0..self.voices.len() {
                    self.set_env(op, v);
                }
            }
            return;
        }
        match id {
            "algorithm" => self.algo = (value.round() as usize).min(ALGOS.len() - 1),
            "feedback" => self.feedback = value * std::f32::consts::PI,
            "rate_scale" => self.rate_scale = value,
            "transpose" => self.transpose = value.round(),
            "vib_rate" => self.vib.set_rate(value * CONTROL as f32, self.sr),
            "vib_depth" => self.vib_depth = value,
            "gain" => self.gain = db_to_gain(value),
            "unison" => self.unison = (value.round().max(1.0) as usize).min(MAX_UNISON),
            "detune" => self.uni_detune = value.clamp(0.0, 50.0),
            "spread" => self.uni_spread = value.clamp(0.0, 1.0),
            // The wheel deepens this synth's own vibrato, so `Wheels` keeps no vibrato.
            "wheel_vib" => self.wheel_vib = value,
            "voice_mode" => {
                let mode = value.round().clamp(0.0, 2.0) as u8;
                if mode != self.voice_mode {
                    self.voice_mode = mode;
                    self.nkeys = 0;
                    self.release_voices();
                }
            }
            "portamento" => {
                self.portamento = value.max(0.0);
                let rate = self.sr / CONTROL as f32;
                for v in &mut self.voices {
                    v.glide.set_time(self.portamento, rate);
                }
            }
            _ => {
                if !self.wheels.set_param(id, value) {
                    let was = self.arp.enabled();
                    if self.arp.set_param(id, value) && !was && self.arp.enabled() {
                        // Notes played straight on the voices give way to the arpeggio.
                        self.release_voices();
                    }
                }
            }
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
        self.nkeys = 0;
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
        let n = left.len().min(right.len());
        let algo = ALGOS[self.algo];
        let carrier_count = algo.carriers.count_ones() as f32;
        let carrier_scale = OUT / carrier_count.sqrt();
        let mut start = 0;
        while start < n {
            let len = (n - start).min(CONTROL);
            let step = self.arp.step(len, self.sr);
            if let Some(pitch) = step.off {
                self.key_off(pitch);
            }
            if let Some((pitch, velocity)) = step.on {
                self.key_on(pitch, velocity);
            }
            let bend = self.wheels.tick();
            let depth = self.vib_depth + self.wheels.wheel() * self.wheel_vib;
            let vib = self.vib.next() * depth + bend;
            let mut buf_l = [0.0f32; CONTROL];
            let mut buf_r = [0.0f32; CONTROL];
            for v in self.voices.iter_mut() {
                if !(0..4).any(|k| algo.carriers & (1 << k) != 0 && v.envs[k].is_active()) {
                    continue;
                }
                // Control-rate glide; unison detune, bend, vibrato and transpose ride on it.
                let pitch = v.glide.next();
                let base = midi_to_hz(pitch + self.transpose + vib) * v.detune;
                let mut gains = [0.0f32; 4];
                for k in 0..4 {
                    let p = &self.ops[k];
                    v.ops[k].set_freq(base * p.factor, self.sr);
                    let vel = 1.0 - p.vel * (1.0 - v.velocity);
                    let scale = if algo.carriers & (1 << k) != 0 {
                        carrier_scale
                    } else {
                        MAX_INDEX
                    };
                    gains[k] = p.gain * vel * scale;
                }
                v.ops[3].feedback = self.feedback;
                let [gl, gr] = v.out;
                for (out_l, out_r) in buf_l.iter_mut().zip(buf_r.iter_mut()).take(len) {
                    let mut o = [0.0f32; 4];
                    let mut sum = 0.0;
                    for k in (0..4).rev() {
                        let mask = algo.mods[k];
                        let mut pm = 0.0;
                        for (j, &oj) in o.iter().enumerate() {
                            if mask & (1 << j) != 0 {
                                pm += oj;
                            }
                        }
                        let e = v.envs[k].next();
                        o[k] = v.ops[k].next(pm, e * gains[k]);
                        if algo.carriers & (1 << k) != 0 {
                            sum += o[k];
                        }
                    }
                    let f = v.fade.next();
                    *out_l += sum * gl * f;
                    *out_r += sum * gr * f;
                }
                if v.fade.is_done() {
                    v.reset();
                }
            }
            for i in 0..len {
                left[start + i] += self.dc[0].process(buf_l[i]) * self.gain;
                right[start + i] += self.dc[1].process(buf_r[i]) * self.gain;
            }
            start += len;
        }
    }
}

/// Move a freshly reset operator's phase forward by `phase` cycles (0..1) by running it
/// silently; its frequency is set again at the next block.
fn advance_phase(op: &mut FmOp, phase: f32, sample_rate: f32) {
    let mut left = phase;
    while left > 0.0 {
        let step = left.min(0.5);
        op.set_freq(step * sample_rate, sample_rate);
        op.next(0.0, 0.0);
        left -= step;
    }
}

static PRESETS: &[Preset] = &[
    Preset {
        name: "Tine Piano",
        tags: &["keys", "epiano", "80s", "dx", "soft"],
        params: &[
            ("algorithm", 4.0),
            ("op1_level", 1.0),
            ("op1_decay", 3.5),
            ("op1_sustain", 0.0),
            ("op1_release", 0.5),
            ("op1_vel", 0.3),
            ("op2_level", 0.72),
            ("op2_decay", 2.0),
            ("op2_sustain", 0.0),
            ("op2_release", 0.5),
            ("op2_vel", 0.8),
            ("op3_level", 0.75),
            ("op3_detune", 3.0),
            ("op3_decay", 1.2),
            ("op3_sustain", 0.0),
            ("op3_release", 0.3),
            ("op3_vel", 0.4),
            ("op4_ratio", 14.0),
            ("op4_level", 0.62),
            ("op4_decay", 0.25),
            ("op4_sustain", 0.0),
            ("op4_release", 0.2),
            ("op4_vel", 0.9),
            ("rate_scale", 0.5),
        ],
    },
    Preset {
        name: "Slap Bass",
        tags: &["bass", "slap", "80s", "funk", "bright"],
        params: &[
            ("algorithm", 0.0),
            ("op1_level", 1.0),
            ("op1_decay", 1.2),
            ("op1_sustain", 0.3),
            ("op1_release", 0.1),
            ("op2_level", 0.78),
            ("op2_decay", 0.4),
            ("op2_sustain", 0.2),
            ("op2_release", 0.1),
            ("op2_vel", 0.7),
            ("op3_ratio", 3.0),
            ("op3_level", 0.65),
            ("op3_decay", 0.15),
            ("op3_sustain", 0.0),
            ("op3_vel", 0.8),
            ("op4_level", 0.6),
            ("op4_decay", 0.2),
            ("op4_sustain", 0.0),
            ("feedback", 0.4),
            ("gain", -1.5),
        ],
    },
    Preset {
        name: "Tubular Bells",
        tags: &["bell", "chime", "bright", "long"],
        params: &[
            ("algorithm", 4.0),
            ("op1_level", 1.0),
            ("op1_decay", 6.0),
            ("op1_sustain", 0.0),
            ("op1_release", 3.0),
            ("op2_ratio", 3.5),
            ("op2_level", 0.78),
            ("op2_decay", 4.0),
            ("op2_sustain", 0.0),
            ("op2_release", 3.0),
            ("op3_ratio", 2.0),
            ("op3_detune", 4.0),
            ("op3_level", 0.75),
            ("op3_decay", 5.0),
            ("op3_sustain", 0.0),
            ("op3_release", 3.0),
            ("op4_ratio", 7.0),
            ("op4_level", 0.7),
            ("op4_decay", 3.0),
            ("op4_sustain", 0.0),
            ("op4_release", 3.0),
            ("rate_scale", 0.4),
        ],
    },
    Preset {
        name: "Marimba",
        tags: &["mallet", "percussive", "wood", "pluck"],
        params: &[
            ("algorithm", 4.0),
            ("op1_level", 1.0),
            ("op1_decay", 0.6),
            ("op1_sustain", 0.0),
            ("op1_release", 0.3),
            ("op2_ratio", 4.0),
            ("op2_level", 0.75),
            ("op2_decay", 0.08),
            ("op2_sustain", 0.0),
            ("op2_vel", 0.7),
            ("op3_ratio", 4.0),
            ("op3_level", 0.6),
            ("op3_decay", 0.12),
            ("op3_sustain", 0.0),
            ("op3_release", 0.1),
            ("rate_scale", 0.6),
        ],
    },
    Preset {
        name: "FM Brass",
        tags: &["brass", "80s", "stab", "bright"],
        params: &[
            ("algorithm", 0.0),
            ("op1_level", 1.0),
            ("op1_attack", 0.05),
            ("op1_decay", 0.8),
            ("op1_sustain", 0.8),
            ("op1_release", 0.2),
            ("op2_level", 0.82),
            ("op2_attack", 0.08),
            ("op2_decay", 0.6),
            ("op2_sustain", 0.7),
            ("op2_release", 0.2),
            ("op2_vel", 0.5),
            ("op3_level", 0.5),
            ("op3_sustain", 0.8),
            ("op4_level", 0.5),
            ("op4_sustain", 0.8),
            ("feedback", 0.5),
        ],
    },
    Preset {
        name: "Drawbar Organ",
        tags: &["organ", "keys", "sustained"],
        params: &[
            ("algorithm", 7.0),
            ("op1_ratio", 0.5),
            ("op1_level", 0.85),
            ("op2_ratio", 1.0),
            ("op2_level", 1.0),
            ("op3_ratio", 2.0),
            ("op3_level", 0.85),
            ("op4_ratio", 3.0),
            ("op4_level", 0.75),
            ("feedback", 0.15),
            ("op1_attack", 0.005),
            ("op2_attack", 0.005),
            ("op3_attack", 0.005),
            ("op4_attack", 0.005),
            ("op1_sustain", 1.0),
            ("op2_sustain", 1.0),
            ("op3_sustain", 1.0),
            ("op4_sustain", 1.0),
            ("op1_release", 0.05),
            ("op2_release", 0.05),
            ("op3_release", 0.05),
            ("op4_release", 0.05),
            ("op1_vel", 0.0),
            ("op2_vel", 0.0),
            ("op3_vel", 0.0),
            ("op4_vel", 0.0),
        ],
    },
    Preset {
        name: "Funky Clav",
        tags: &["keys", "clav", "funk", "percussive"],
        params: &[
            ("algorithm", 3.0),
            ("op1_level", 1.0),
            ("op1_decay", 0.6),
            ("op1_sustain", 0.0),
            ("op1_release", 0.05),
            ("op2_ratio", 3.0),
            ("op2_level", 0.78),
            ("op2_decay", 0.3),
            ("op2_sustain", 0.0),
            ("op2_vel", 0.7),
            ("op3_level", 0.8),
            ("op3_decay", 0.4),
            ("op3_sustain", 0.1),
            ("op4_level", 0.7),
            ("op4_decay", 0.2),
            ("op4_sustain", 0.0),
            ("feedback", 0.6),
            ("gain", -1.5),
        ],
    },
    Preset {
        name: "Digital Pluck",
        tags: &["pluck", "80s", "bright", "short"],
        params: &[
            ("algorithm", 4.0),
            ("op1_level", 1.0),
            ("op1_decay", 0.5),
            ("op1_sustain", 0.0),
            ("op1_release", 0.3),
            ("op2_ratio", 2.0),
            ("op2_level", 0.75),
            ("op2_decay", 0.15),
            ("op2_sustain", 0.0),
            ("op3_ratio", 2.0),
            ("op3_level", 0.7),
            ("op3_decay", 0.3),
            ("op3_sustain", 0.0),
            ("op3_release", 0.2),
            ("op4_ratio", 6.0),
            ("op4_level", 0.5),
            ("op4_decay", 0.05),
            ("op4_sustain", 0.0),
        ],
    },
    Preset {
        name: "80s Lead",
        tags: &["lead", "80s", "bright", "vibrato"],
        params: &[
            ("algorithm", 0.0),
            ("op1_level", 1.0),
            ("op1_attack", 0.01),
            ("op1_sustain", 0.9),
            ("op1_release", 0.2),
            ("op2_level", 0.8),
            ("op2_sustain", 0.8),
            ("op3_ratio", 2.0),
            ("op3_level", 0.6),
            ("op3_sustain", 0.8),
            ("op4_level", 0.6),
            ("op4_sustain", 0.8),
            ("feedback", 0.6),
            ("vib_depth", 0.25),
            ("vib_rate", 5.5),
            ("gain", -3.0),
        ],
    },
    Preset {
        name: "Glass Pad",
        tags: &["pad", "glassy", "bell", "airy"],
        params: &[
            ("algorithm", 4.0),
            ("op1_level", 1.0),
            ("op1_attack", 0.8),
            ("op1_decay", 3.0),
            ("op1_sustain", 0.7),
            ("op1_release", 2.0),
            ("op2_ratio", 3.0),
            ("op2_level", 0.6),
            ("op2_attack", 1.2),
            ("op2_sustain", 0.6),
            ("op2_release", 2.0),
            ("op3_ratio", 2.0),
            ("op3_detune", 7.0),
            ("op3_level", 0.85),
            ("op3_attack", 1.0),
            ("op3_decay", 3.0),
            ("op3_sustain", 0.7),
            ("op3_release", 2.0),
            ("op4_ratio", 7.0),
            ("op4_level", 0.55),
            ("op4_attack", 1.5),
            ("op4_sustain", 0.5),
            ("op4_release", 2.0),
            ("vib_depth", 0.05),
            ("unison", 2.0),
            ("detune", 8.0),
            ("spread", 0.6),
        ],
    },
    Preset {
        name: "Mega Bass",
        tags: &["bass", "genesis", "16bit", "game", "punchy"],
        params: &[
            ("algorithm", 3.0),
            ("op1_level", 1.0),
            ("op1_decay", 0.8),
            ("op1_sustain", 0.5),
            ("op1_release", 0.08),
            ("op2_ratio", 2.0),
            ("op2_level", 0.72),
            ("op2_decay", 0.25),
            ("op2_sustain", 0.3),
            ("op3_level", 0.68),
            ("op3_decay", 0.3),
            ("op3_sustain", 0.2),
            ("op4_level", 0.62),
            ("op4_decay", 0.4),
            ("op4_sustain", 0.3),
            ("feedback", 0.55),
            ("rate_scale", 0.0),
            ("gain", -1.5),
        ],
    },
    Preset {
        name: "Breathy Flute",
        tags: &["flute", "woodwind", "soft", "lead"],
        params: &[
            ("algorithm", 6.0),
            ("op1_level", 1.0),
            ("op1_attack", 0.06),
            ("op1_sustain", 0.9),
            ("op1_release", 0.15),
            ("op2_ratio", 2.0),
            ("op2_level", 0.55),
            ("op2_attack", 0.08),
            ("op2_sustain", 0.8),
            ("op2_release", 0.15),
            ("op3_level", 0.6),
            ("op3_attack", 0.03),
            ("op3_decay", 0.2),
            ("op3_sustain", 0.4),
            ("op3_release", 0.1),
            ("op4_level", 0.55),
            ("op4_sustain", 0.6),
            ("feedback", 0.95),
            ("vib_depth", 0.12),
            ("vib_rate", 5.0),
        ],
    },
    Preset {
        name: "Super FM Pad",
        tags: &["pad", "wide", "80s", "detuned", "lush"],
        params: &[
            ("algorithm", 4.0),
            ("op1_level", 1.0),
            ("op1_attack", 0.6),
            ("op1_decay", 2.0),
            ("op1_sustain", 0.85),
            ("op1_release", 1.5),
            ("op1_vel", 0.2),
            ("op2_level", 0.74),
            ("op2_attack", 0.4),
            ("op2_decay", 2.5),
            ("op2_sustain", 0.7),
            ("op2_release", 1.5),
            ("op3_level", 0.9),
            ("op3_attack", 0.6),
            ("op3_decay", 2.0),
            ("op3_sustain", 0.85),
            ("op3_release", 1.5),
            ("op3_vel", 0.2),
            ("op4_level", 0.7),
            ("op4_attack", 0.3),
            ("op4_sustain", 0.8),
            ("op4_release", 1.5),
            ("feedback", 0.75),
            ("unison", 4.0),
            ("detune", 28.0),
            ("spread", 0.9),
            ("vib_depth", 0.04),
            ("gain", -1.0),
        ],
    },
    Preset {
        name: "Unison Lead",
        tags: &["lead", "wide", "80s", "detuned", "bright"],
        params: &[
            ("algorithm", 0.0),
            ("op1_level", 1.0),
            ("op1_attack", 0.008),
            ("op1_sustain", 0.9),
            ("op1_release", 0.25),
            ("op2_level", 0.78),
            ("op2_sustain", 0.75),
            ("op3_ratio", 2.0),
            ("op3_level", 0.55),
            ("op3_sustain", 0.7),
            ("op4_level", 0.6),
            ("op4_sustain", 0.8),
            ("feedback", 0.65),
            ("unison", 3.0),
            ("detune", 14.0),
            ("spread", 0.5),
            ("vib_depth", 0.15),
            ("vib_rate", 5.5),
            ("gain", -3.0),
        ],
    },
    Preset {
        name: "Kalimba",
        tags: &["pluck", "bell", "soft", "clean"],
        params: &[
            ("gain", 3.0),
            ("algorithm", 4.0),
            ("op1_level", 1.0),
            ("op1_decay", 0.9),
            ("op1_sustain", 0.0),
            ("op1_release", 0.6),
            ("op1_vel", 0.5),
            ("op2_ratio", 6.0),
            ("op2_level", 0.45),
            ("op2_decay", 0.12),
            ("op2_sustain", 0.0),
            ("op2_vel", 0.8),
            ("op3_ratio", 3.0),
            ("op3_level", 0.35),
            ("op3_decay", 0.4),
            ("op3_sustain", 0.0),
            ("op3_release", 0.3),
            ("op4_ratio", 1.0),
            ("op4_level", 0.3),
            ("op4_decay", 0.2),
            ("op4_sustain", 0.0),
            ("rate_scale", 0.6),
        ],
    },
    Preset {
        name: "Mega Drive Lead",
        tags: &["lead", "chiptune", "bright", "mono"],
        params: &[
            ("gain", -4.5),
            ("algorithm", 4.0),
            ("op1_level", 1.0),
            ("op1_attack", 0.005),
            ("op1_sustain", 0.85),
            ("op1_release", 0.15),
            ("op2_ratio", 2.0),
            ("op2_level", 0.7),
            ("op2_decay", 0.6),
            ("op2_sustain", 0.55),
            ("op3_ratio", 1.0),
            ("op3_level", 0.6),
            ("op3_sustain", 0.85),
            ("op3_release", 0.15),
            ("op4_ratio", 3.0),
            ("op4_level", 0.55),
            ("op4_sustain", 0.6),
            ("feedback", 0.5),
            ("vib_depth", 0.12),
            ("vib_rate", 6.0),
        ],
    },
    Preset {
        name: "Dark Pad",
        tags: &["pad", "dark", "warm", "ambient"],
        params: &[
            ("gain", 5.0),
            ("algorithm", 4.0),
            ("op1_level", 1.0),
            ("op1_attack", 1.2),
            ("op1_decay", 3.0),
            ("op1_sustain", 0.9),
            ("op1_release", 2.5),
            ("op1_vel", 0.1),
            ("op2_ratio", 1.0),
            ("op2_level", 0.4),
            ("op2_attack", 1.5),
            ("op2_sustain", 0.6),
            ("op2_release", 2.5),
            ("op3_ratio", 0.5),
            ("op3_level", 0.8),
            ("op3_detune", 7.0),
            ("op3_attack", 1.5),
            ("op3_sustain", 0.9),
            ("op3_release", 2.5),
            ("op4_ratio", 2.0),
            ("op4_level", 0.3),
            ("op4_attack", 2.0),
            ("op4_sustain", 0.5),
            ("op4_release", 2.5),
            ("unison", 2.0),
            ("detune", 10.0),
            ("vib_depth", 0.05),
            ("vib_rate", 4.5),
        ],
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stolen_unison_stack_fades_out_while_the_new_note_starts_afresh() {
        let mut s = Fm4::new(48_000.0);
        s.set_param("unison", 2.0);
        for p in 0..(VOICES / 2) as u8 {
            s.note_on(40 + p, 0.8);
        }
        let (mut l, mut r) = (vec![0.0; 4_800], vec![0.0; 4_800]);
        s.render(&mut l, &mut r);
        s.note_on(70, 0.8);
        let fading: Vec<u8> = s.voices[VOICES..]
            .iter()
            .filter(|v| v.fade.is_fading())
            .map(|v| v.pitch)
            .collect();
        assert_eq!(fading, [40, 40]);
        let (mut l, mut r) = (vec![0.0; 480], vec![0.0; 480]);
        s.render(&mut l, &mut r);
        assert!(s.voices[VOICES..].iter().all(|v| !s.voice_active(v)));
        assert_eq!(
            s.voices[..VOICES].iter().filter(|v| v.pitch == 70).count(),
            2
        );
    }

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0f32, |m, v| m.max(v.abs()))
    }

    #[test]
    fn a_note_makes_sound_and_release_ends_it() {
        let mut s = Fm4::new(48_000.0);
        s.note_on(60, 1.0);
        let (mut l, mut r) = (vec![0.0; 9_600], vec![0.0; 9_600]);
        s.render(&mut l, &mut r);
        let p = peak(&l);
        assert!(l.iter().all(|x| x.is_finite()));
        assert!(p > 0.1 && p < 0.8, "peak {p}");
        s.note_off(60);
        for _ in 0..10 {
            l.fill(0.0);
            r.fill(0.0);
            s.render(&mut l, &mut r);
        }
        assert!(peak(&l) < 1e-3);
    }

    #[test]
    fn wheels_bend_the_pitch_and_stay_in_range() {
        let mut s = Fm4::new(48_000.0);
        crate::wheels::test_util::check_wheels(&mut s, 57, 0.8);
    }

    #[test]
    fn presets_are_valid_and_a_chord_stays_in_range() {
        assert!((10..=32).contains(&PRESETS.len()));
        for preset in PRESETS {
            let mut s = Fm4::new(48_000.0);
            for &(id, value) in preset.params {
                let p = INFO.params.iter().find(|p| p.id == id);
                let p = p.unwrap_or_else(|| panic!("{}: unknown param {id}", preset.name));
                assert!(value >= p.min && value <= p.max, "{}: {id}", preset.name);
                s.set_param(id, value);
            }
            for pitch in [48, 55, 60, 64, 67] {
                s.note_on(pitch, 1.0);
            }
            let (mut l, mut r) = (vec![0.0; 12_000], vec![0.0; 12_000]);
            s.render(&mut l, &mut r);
            let p = peak(&l).max(peak(&r));
            assert!(l.iter().chain(&r).all(|x| x.is_finite()), "{}", preset.name);
            assert!(p > 0.01 && p < 1.0, "{}: peak {p}", preset.name);
        }
    }

    #[test]
    fn unison_one_stays_mono() {
        let mut s = Fm4::new(48_000.0);
        s.note_on(60, 1.0);
        let (mut l, mut r) = (vec![0.0; 4_800], vec![0.0; 4_800]);
        s.render(&mut l, &mut r);
        assert_eq!(l, r);
        assert_eq!(s.voices.iter().filter(|v| s.voice_active(v)).count(), 1);
    }

    #[test]
    fn unison_is_wide_in_range_and_releases() {
        let mut s = Fm4::new(48_000.0);
        s.set_param("unison", 3.0);
        s.set_param("spread", 1.0);
        s.set_param("detune", 20.0);
        for pitch in [48, 55, 60, 64] {
            s.note_on(pitch, 1.0);
        }
        let (mut l, mut r) = (vec![0.0; 12_000], vec![0.0; 12_000]);
        s.render(&mut l, &mut r);
        assert!(l.iter().chain(&r).all(|x| x.is_finite()));
        let p = peak(&l).max(peak(&r));
        assert!(p > 0.05 && p < 1.0, "peak {p}");
        let diff = l
            .iter()
            .zip(&r)
            .fold(0f32, |m, (a, b)| m.max((a - b).abs()));
        assert!(diff > 0.01, "L and R should differ, max diff {diff}");
        for pitch in [48, 55, 60, 64] {
            s.note_off(pitch);
        }
        for _ in 0..4 {
            l.fill(0.0);
            r.fill(0.0);
            s.render(&mut l, &mut r);
        }
        assert!(peak(&l).max(peak(&r)) < 1e-3);
    }

    #[test]
    fn unison_uses_n_voices_per_note_and_steals_whole_stacks() {
        let mut s = Fm4::new(48_000.0);
        s.set_param("unison", 3.0);
        let active = |s: &Fm4, pitch: u8| {
            s.voices
                .iter()
                .filter(|v| v.pitch == pitch && s.voice_active(v))
                .count()
        };
        for pitch in [48, 55, 60, 64] {
            s.note_on(pitch, 1.0);
        }
        let (mut l, mut r) = (vec![0.0; 480], vec![0.0; 480]);
        s.render(&mut l, &mut r);
        for pitch in [48, 55, 60, 64] {
            assert_eq!(active(&s, pitch), 3, "pitch {pitch}");
        }
        // Retriggering a sounding note reuses its own stack.
        s.note_on(55, 1.0);
        s.render(&mut l, &mut r);
        for pitch in [48, 55, 60, 64] {
            assert_eq!(active(&s, pitch), 3, "pitch {pitch} after retrigger");
        }
        // A fifth note takes the oldest stack (pitch 48) whole.
        s.note_on(67, 1.0);
        s.render(&mut l, &mut r);
        assert_eq!(active(&s, 67), 3);
        assert_eq!(active(&s, 48), 0);
        assert_eq!(active(&s, 55), 3);
    }

    #[test]
    fn every_algorithm_has_a_carrier_and_only_feeds_downwards() {
        for a in ALGOS {
            assert!(a.carriers & 1 != 0, "op 1 is always a carrier");
            for (k, &m) in a.mods.iter().enumerate() {
                assert_eq!(m & ((1 << (k + 1)) - 1), 0, "op {} fed from below", k + 1);
                assert_eq!(m & a.carriers, 0, "carriers do not modulate here");
            }
        }
    }

    #[test]
    fn the_arpeggiator_plays_held_keys_one_at_a_time_and_stops_on_release() {
        let mut s = Fm4::new(48_000.0);
        s.set_param("arp", 1.0);
        s.set_param("op1_release", 0.01);
        s.set_param("op2_release", 0.01);
        s.set_tempo(120.0);
        for p in [60, 64, 67] {
            s.note_on(p, 1.0);
        }
        let render = |s: &mut Fm4, frames: usize| {
            let (mut l, mut r) = (vec![0.0; frames], vec![0.0; frames]);
            s.render(&mut l, &mut r);
            l
        };
        // 1/16 at 120 bpm = 6000 samples: within each step only that step's key is held.
        let mut held = Vec::new();
        for _ in 0..6 {
            let l = render(&mut s, 6_000);
            assert!(peak(&l) > 0.01 && peak(&l) < 1.0);
            let keys: Vec<u8> = s
                .voices
                .iter()
                .filter(|v| v.held)
                .map(|v| v.pitch)
                .collect();
            assert!(keys.len() <= 1, "{keys:?}");
            held.extend(keys);
        }
        assert!(held.is_empty() || held.iter().all(|p| [60, 64, 67].contains(p)));
        for p in [60, 64, 67] {
            s.note_off(p);
        }
        render(&mut s, 4_800);
        assert_eq!(s.voices.iter().filter(|v| s.voice_active(v)).count(), 0);
        // Switched off, notes play straight on the voices again.
        s.set_param("arp", 0.0);
        s.note_on(60, 1.0);
        s.note_on(64, 1.0);
        render(&mut s, 480);
        assert_eq!(s.voices.iter().filter(|v| v.held).count(), 2);
    }

    fn render_secs(s: &mut Fm4, frames: usize) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = (vec![0.0; frames], vec![0.0; frames]);
        s.render(&mut l, &mut r);
        (l, r)
    }

    fn held(s: &Fm4) -> Vec<u8> {
        s.voices
            .iter()
            .filter(|v| v.held)
            .map(|v| v.pitch)
            .collect()
    }

    fn sounding(s: &Fm4) -> usize {
        s.voices.iter().filter(|v| s.voice_active(v)).count()
    }

    #[test]
    fn mono_and_legato_play_one_note_and_return_to_held_keys() {
        for mode in [1.0, 2.0] {
            let mut s = Fm4::new(48_000.0);
            s.set_param("voice_mode", mode);
            s.set_param("op1_release", 0.01);
            s.set_param("op2_release", 0.01);
            s.note_on(60, 1.0);
            s.note_on(64, 1.0);
            s.note_on(67, 1.0);
            let (l, _) = render_secs(&mut s, 4_800);
            assert!(peak(&l) > 0.01 && peak(&l) < 1.0);
            assert_eq!(held(&s), [67]);
            assert_eq!(sounding(&s), 1, "mode {mode}");
            // Releasing the top key goes back to the latest key still held.
            s.note_off(67);
            assert_eq!(held(&s), [64]);
            s.note_off(60);
            assert_eq!(held(&s), [64]);
            s.note_off(64);
            assert!(held(&s).is_empty());
            render_secs(&mut s, 4_800);
            assert_eq!(sounding(&s), 0);
        }
    }

    #[test]
    fn mono_with_unison_moves_the_whole_stack() {
        let mut s = Fm4::new(48_000.0);
        s.set_param("voice_mode", 1.0);
        s.set_param("unison", 3.0);
        s.note_on(60, 1.0);
        s.note_on(64, 1.0);
        render_secs(&mut s, 480);
        assert_eq!(held(&s), [64, 64, 64]);
        assert_eq!(sounding(&s), 3);
    }

    #[test]
    fn portamento_glides_from_the_last_note() {
        let mut s = Fm4::new(48_000.0);
        s.set_param("voice_mode", 2.0);
        s.set_param("portamento", 0.1);
        s.note_on(48, 1.0);
        render_secs(&mut s, 480);
        s.note_on(60, 1.0);
        // Half way through the glide the voice sits between the two notes; at its end, on the
        // new one.
        render_secs(&mut s, 2_400);
        let v = s.voices.iter().find(|v| v.held).unwrap();
        let mid = v.glide.value();
        assert!(mid > 50.0 && mid < 58.0, "{mid}");
        render_secs(&mut s, 4_800);
        let v = s.voices.iter().find(|v| v.held).unwrap();
        assert_eq!(v.glide.value(), 60.0);
        // Without portamento a new note jumps.
        s.set_param("portamento", 0.0);
        s.note_on(72, 1.0);
        render_secs(&mut s, 16);
        assert_eq!(
            s.voices.iter().find(|v| v.held).unwrap().glide.value(),
            72.0
        );
    }

    #[test]
    fn mono_retrigger_takes_the_new_keys_rate_scaling() {
        let mut s = Fm4::new(48_000.0);
        s.set_param("voice_mode", 1.0);
        s.set_param("rate_scale", 1.0);
        s.note_on(36, 1.0);
        let low = s.voices.iter().find(|v| v.held).unwrap().time_scale;
        s.note_on(84, 1.0);
        let high = s.voices.iter().find(|v| v.held).unwrap().time_scale;
        // Two octaves above middle C runs the envelopes twice as fast, two below half as fast.
        assert!(
            (low - 2.0).abs() < 1e-4 && (high - 0.5).abs() < 1e-4,
            "{low} {high}"
        );
        // Legato keeps the first key's envelope timing.
        s.set_param("voice_mode", 2.0);
        s.note_on(36, 1.0);
        s.note_on(84, 1.0);
        assert!((s.voices.iter().find(|v| v.held).unwrap().time_scale - 2.0).abs() < 1e-4);
    }
}
