//! Prophet VS-style vector synth: four single-cycle digital sources (A, B, C, D) mixed by a
//! joystick on a diamond (A left, C right on X; B top, D bottom on Y), a four-point mix envelope
//! per voice that moves the joystick (with an optional loop), an LFO into X/Y, a resonant
//! 4-pole low-pass with its own envelope, an amp envelope and velocity. The waves are
//! band-limited per octave ([`Wavetable`]) and built once per process.

use std::sync::OnceLock;

use studio_device::ParamInfo as P;
use studio_device::{db_to_gain, midi_to_hz, DeviceInfo, DeviceRole, Instrument, Preset, Unit};
use studio_dsp::{math, Adsr, OtaLowpass, Wavetable, TAU};

const WAVE_NAMES: [&str; 16] = [
    "Sine",
    "Triangle",
    "Saw",
    "Square",
    "Pulse 25%",
    "Pulse 12%",
    "Organ",
    "Full Organ",
    "Vox Ah",
    "Vox Oo",
    "Brass",
    "Reed",
    "Bell",
    "Metal",
    "Digital",
    "Glass",
];
const LOOPS: [&str; 4] = ["Off", "1-4", "2-4", "3-4"];
const LFO_SHAPES: [&str; 4] = ["Triangle", "Sine", "Square", "Saw"];

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "synth.vector",
    name: "Vector",
    role: DeviceRole::Instrument,
    category: "Wavetable",
    description: "Prophet VS-style vector synth: four digital single-cycle sources mixed by an \
                  X/Y joystick (A-C, B-D), a looping four-point mix envelope moving the joystick \
                  per voice, LFO to X/Y, resonant 4-pole low-pass, filter and amp envelopes.",
    params: &[
        P::choice("a_wave", "Wave", &WAVE_NAMES, 2).group("Source A"),
        P::new("a_coarse", "Coarse", -24.0, 24.0, 0.0, Unit::Semitones).group("Source A"),
        P::new("a_fine", "Fine", -50.0, 50.0, 0.0, Unit::Cents).group("Source A"),
        P::new("a_level", "Level", 0.0, 1.0, 1.0, Unit::Normal).group("Source A"),
        P::choice("b_wave", "Wave", &WAVE_NAMES, 8).group("Source B"),
        P::new("b_coarse", "Coarse", -24.0, 24.0, 0.0, Unit::Semitones).group("Source B"),
        P::new("b_fine", "Fine", -50.0, 50.0, 5.0, Unit::Cents).group("Source B"),
        P::new("b_level", "Level", 0.0, 1.0, 1.0, Unit::Normal).group("Source B"),
        P::choice("c_wave", "Wave", &WAVE_NAMES, 12).group("Source C"),
        P::new("c_coarse", "Coarse", -24.0, 24.0, 12.0, Unit::Semitones).group("Source C"),
        P::new("c_fine", "Fine", -50.0, 50.0, 0.0, Unit::Cents).group("Source C"),
        P::new("c_level", "Level", 0.0, 1.0, 1.0, Unit::Normal).group("Source C"),
        P::choice("d_wave", "Wave", &WAVE_NAMES, 14).group("Source D"),
        P::new("d_coarse", "Coarse", -24.0, 24.0, 0.0, Unit::Semitones).group("Source D"),
        P::new("d_fine", "Fine", -50.0, 50.0, -5.0, Unit::Cents).group("Source D"),
        P::new("d_level", "Level", 0.0, 1.0, 1.0, Unit::Normal).group("Source D"),
        P::new("joy_x", "Joystick X (A-C)", -1.0, 1.0, -0.5, Unit::Generic).group("Joystick"),
        P::new("joy_y", "Joystick Y (D-B)", -1.0, 1.0, 0.0, Unit::Generic).group("Joystick"),
        P::new("env_depth", "Env Depth", 0.0, 1.0, 0.0, Unit::Normal).group("Mix Env"),
        P::choice("env_loop", "Loop", &LOOPS, 0).group("Mix Env"),
        P::new("env_t1", "Time 1", 0.0, 10.0, 0.5, Unit::Seconds).group("Mix Env"),
        P::new("env_x1", "X 1", -1.0, 1.0, -1.0, Unit::Generic).group("Mix Env"),
        P::new("env_y1", "Y 1", -1.0, 1.0, 0.0, Unit::Generic).group("Mix Env"),
        P::new("env_t2", "Time 2", 0.0, 10.0, 1.0, Unit::Seconds).group("Mix Env"),
        P::new("env_x2", "X 2", -1.0, 1.0, 0.0, Unit::Generic).group("Mix Env"),
        P::new("env_y2", "Y 2", -1.0, 1.0, 1.0, Unit::Generic).group("Mix Env"),
        P::new("env_t3", "Time 3", 0.0, 10.0, 1.0, Unit::Seconds).group("Mix Env"),
        P::new("env_x3", "X 3", -1.0, 1.0, 1.0, Unit::Generic).group("Mix Env"),
        P::new("env_y3", "Y 3", -1.0, 1.0, 0.0, Unit::Generic).group("Mix Env"),
        P::new("env_t4", "Time 4", 0.0, 10.0, 1.5, Unit::Seconds).group("Mix Env"),
        P::new("env_x4", "X 4", -1.0, 1.0, 0.0, Unit::Generic).group("Mix Env"),
        P::new("env_y4", "Y 4", -1.0, 1.0, -1.0, Unit::Generic).group("Mix Env"),
        P::choice("lfo_shape", "LFO Shape", &LFO_SHAPES, 0).group("LFO"),
        P::new("lfo_rate", "LFO Rate", 0.05, 20.0, 0.5, Unit::Hz).group("LFO"),
        P::new("lfo_x", "LFO > X", 0.0, 1.0, 0.0, Unit::Normal).group("LFO"),
        P::new("lfo_y", "LFO > Y", 0.0, 1.0, 0.0, Unit::Normal).group("LFO"),
        P::new("cutoff", "Cutoff", 20.0, 20_000.0, 5_000.0, Unit::Hz).group("Filter"),
        P::new("resonance", "Resonance", 0.0, 1.0, 0.15, Unit::Normal).group("Filter"),
        P::new("env_filter", "Env > Cutoff", -1.0, 1.0, 0.2, Unit::Generic).group("Filter"),
        P::new("key_follow", "Key Follow", 0.0, 1.0, 0.5, Unit::Normal).group("Filter"),
        P::new("f_attack", "Attack", 0.0, 10.0, 0.01, Unit::Seconds).group("Filter Env"),
        P::new("f_decay", "Decay", 0.0, 10.0, 0.8, Unit::Seconds).group("Filter Env"),
        P::new("f_sustain", "Sustain", 0.0, 1.0, 0.3, Unit::Normal).group("Filter Env"),
        P::new("f_release", "Release", 0.0, 10.0, 0.5, Unit::Seconds).group("Filter Env"),
        P::new("attack", "Attack", 0.0, 10.0, 0.005, Unit::Seconds).group("Amp"),
        P::new("decay", "Decay", 0.0, 10.0, 0.6, Unit::Seconds).group("Amp"),
        P::new("sustain", "Sustain", 0.0, 1.0, 0.8, Unit::Normal).group("Amp"),
        P::new("release", "Release", 0.0, 10.0, 0.5, Unit::Seconds).group("Amp"),
        P::new("velocity", "Velocity > Amp", 0.0, 1.0, 0.6, Unit::Normal).group("Amp"),
        P::new(
            "vel_filter",
            "Velocity > Filter",
            0.0,
            1.0,
            0.3,
            Unit::Normal,
        )
        .group("Amp"),
        P::new("spread", "Stereo Spread", 0.0, 1.0, 0.3, Unit::Normal).group("Amp"),
        P::new("gain", "Gain", -48.0, 12.0, -6.0, Unit::Db),
    ],
};

/// All sixteen waves in one band-limited table: wave `i` sits in slot `i`, the rest are silent.
fn table() -> &'static Wavetable {
    static T: OnceLock<Wavetable> = OnceLock::new();
    T.get_or_init(|| {
        Wavetable::from_fn(|p, x| {
            let i = math::round(p * (studio_dsp::wavetable::WAVES - 1) as f32) as usize;
            if i < WAVE_NAMES.len() {
                shape(i, x)
            } else {
                0.0
            }
        })
    })
}

/// One cycle of wave `i` at phase `x` (0..1). Band-limiting happens in the table.
fn shape(i: usize, x: f32) -> f32 {
    let s = |k: f32| (TAU * k * x).sin();
    let additive = |n: usize, amp: &dyn Fn(f32) -> f32| -> f32 {
        (1..=n).map(|k| amp(k as f32) * s(k as f32)).sum()
    };
    let pulse = |w: f32| if x < w { 1.0 } else { -1.0 };
    let formant = |f1: f32, f2: f32| {
        additive(48, &|k| {
            (-((k - f1) / 1.5).powi(2)).exp() + 0.6 * (-((k - f2) / 2.5).powi(2)).exp() + 0.2 / k
        })
    };
    match i {
        0 => s(1.0),
        1 => 1.0 - 4.0 * ((x + 0.25).fract() - 0.5).abs(),
        2 => 1.0 - 2.0 * x,
        3 => pulse(0.5),
        4 => pulse(0.25),
        5 => pulse(0.125),
        6 => s(1.0) + 0.7 * s(2.0) + 0.5 * s(3.0) + 0.3 * s(4.0),
        7 => [1.0, 2.0, 3.0, 4.0, 6.0, 8.0].iter().map(|k| s(*k)).sum(),
        8 => formant(3.0, 7.0),
        9 => formant(1.0, 3.0),
        10 => additive(40, &|k| {
            (1.0 + 2.0 * (-((k - 5.0) / 3.0).powi(2)).exp()) / k
        }),
        11 => additive(31, &|k| {
            if k as usize % 2 == 1 {
                1.0 / k.sqrt()
            } else {
                0.1 / k
            }
        }),
        12 => (TAU * x + 2.5 * s(3.5).abs() * s(7.0)).sin(),
        13 => (TAU * x + 3.0 * s(5.0) + 1.5 * s(11.0)).sin(),
        14 => (TAU * x + 4.0 * s(2.0)).sin(),
        _ => s(1.0) + 0.6 * s(7.0) + 0.5 * s(13.0) + 0.4 * s(19.0),
    }
}

/// Joystick to source weights on the VS diamond: A at (-1, 0), B at (0, 1), C at (1, 0), D at
/// (0, -1), all four equal in the middle. The weights always sum to one.
pub fn mix_weights(x: f32, y: f32) -> [f32; 4] {
    let p = ((x + y + 1.0) * 0.5).clamp(0.0, 1.0);
    let q = ((y - x + 1.0) * 0.5).clamp(0.0, 1.0);
    [(1.0 - p) * q, p * q, p * (1.0 - q), (1.0 - p) * (1.0 - q)]
}

const VOICES: usize = 8;
const CHUNK: usize = 32;
const VOICE_LEVEL: f32 = 0.5;

struct Voice {
    pitch: u8,
    vel: f32,
    age: u64,
    held: bool,
    pan: (f32, f32),
    phase: [f32; 4],
    /// Weights at the end of the last chunk, ramped from each chunk.
    weights: [f32; 4],
    /// Mix envelope: segment (0..3 travels to point seg + 1, 4 holds), samples into it, start.
    seg: usize,
    elapsed: f32,
    from: (f32, f32),
    pos: (f32, f32),
    amp: Adsr,
    fenv: Adsr,
    fenv_value: f32,
    filter: OtaLowpass,
}

pub struct Vector {
    sr: f32,
    table: &'static Wavetable,
    voices: Vec<Voice>,
    clock: u64,
    wave: [usize; 4],
    tune: [(f32, f32); 4],
    level: [f32; 4],
    joy: (f32, f32),
    env_depth: f32,
    env_loop: usize,
    points: [(f32, f32, f32); 4],
    lfo_shape: usize,
    lfo_rate: f32,
    lfo_depth: (f32, f32),
    lfo_phase: f32,
    cutoff: f32,
    resonance: f32,
    env_filter: f32,
    key_follow: f32,
    f_adsr: [f32; 4],
    amp_adsr: [f32; 4],
    vel_amp: f32,
    vel_filter: f32,
    spread: f32,
    gain: f32,
}

impl Vector {
    pub fn new(sample_rate: f32) -> Self {
        let voices = (0..VOICES)
            .map(|_| Voice {
                pitch: 0,
                vel: 0.0,
                age: 0,
                held: false,
                pan: (1.0, 1.0),
                phase: [0.0; 4],
                weights: [0.0; 4],
                seg: 4,
                elapsed: 0.0,
                from: (0.0, 0.0),
                pos: (0.0, 0.0),
                amp: Adsr::default(),
                fenv: Adsr::default(),
                fenv_value: 0.0,
                filter: OtaLowpass::default(),
            })
            .collect();
        let mut s = Self {
            sr: sample_rate,
            table: table(),
            voices,
            clock: 0,
            wave: [2, 8, 12, 14],
            tune: [(0.0, 0.0), (0.0, 5.0), (12.0, 0.0), (0.0, -5.0)],
            level: [1.0; 4],
            joy: (-0.5, 0.0),
            env_depth: 0.0,
            env_loop: 0,
            points: [
                (0.5, -1.0, 0.0),
                (1.0, 0.0, 1.0),
                (1.0, 1.0, 0.0),
                (1.5, 0.0, -1.0),
            ],
            lfo_shape: 0,
            lfo_rate: 0.5,
            lfo_depth: (0.0, 0.0),
            lfo_phase: 0.0,
            cutoff: 5_000.0,
            resonance: 0.15,
            env_filter: 0.2,
            key_follow: 0.5,
            f_adsr: [0.01, 0.8, 0.3, 0.5],
            amp_adsr: [0.005, 0.6, 0.8, 0.5],
            vel_amp: 0.6,
            vel_filter: 0.3,
            spread: 0.3,
            gain: db_to_gain(-6.0),
        };
        s.update_envs();
        s
    }

    fn update_envs(&mut self) {
        let [a, d, s, r] = self.amp_adsr;
        let [fa, fd, fs, fr] = self.f_adsr;
        for v in &mut self.voices {
            v.amp.set(a, d, s, r, self.sr);
            v.fenv.set(fa, fd, fs, fr, self.sr);
        }
    }

    fn lfo(&self) -> f32 {
        let ph = self.lfo_phase;
        match self.lfo_shape {
            0 => 1.0 - 4.0 * (ph - 0.5).abs(),
            1 => (TAU * ph).sin(),
            2 => {
                if ph < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
            _ => 1.0 - 2.0 * ph,
        }
    }

    /// Moves a voice's mix envelope on by `n` samples; returns its joystick position.
    fn step_env(&self, v: &mut Voice, n: f32) -> (f32, f32) {
        if v.seg < 4 {
            let (t, x, y) = self.points[v.seg];
            let len = (t * self.sr).max(1.0);
            v.elapsed += n;
            let f = (v.elapsed / len).min(1.0);
            v.pos = (v.from.0 + (x - v.from.0) * f, v.from.1 + (y - v.from.1) * f);
            if f >= 1.0 {
                v.from = (x, y);
                v.elapsed = 0.0;
                v.seg += 1;
                if v.seg == 4 && v.held && self.env_loop > 0 {
                    v.seg = self.env_loop - 1;
                }
            }
        }
        let d = self.env_depth;
        (
            self.joy.0 + (v.pos.0 - self.joy.0) * d,
            self.joy.1 + (v.pos.1 - self.joy.1) * d,
        )
    }
}

impl Instrument for Vector {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        let src = match id.as_bytes() {
            [c @ b'a'..=b'd', b'_', ..] => Some((c - b'a') as usize),
            _ => None,
        };
        let point = id.as_bytes().last().map(|c| c.wrapping_sub(b'1') as usize);
        match (id.get(2..), src, id.get(..5), point) {
            (Some("wave"), Some(i), ..) => {
                self.wave[i] = (value.round().max(0.0) as usize).min(WAVE_NAMES.len() - 1)
            }
            (Some("coarse"), Some(i), ..) => self.tune[i].0 = value.round(),
            (Some("fine"), Some(i), ..) => self.tune[i].1 = value,
            (Some("level"), Some(i), ..) => self.level[i] = value.clamp(0.0, 1.0),
            (_, _, Some("env_t"), Some(i @ 0..=3)) => self.points[i].0 = value.max(0.0),
            (_, _, Some("env_x"), Some(i @ 0..=3)) => self.points[i].1 = value.clamp(-1.0, 1.0),
            (_, _, Some("env_y"), Some(i @ 0..=3)) => self.points[i].2 = value.clamp(-1.0, 1.0),
            _ => match id {
                "joy_x" => self.joy.0 = value.clamp(-1.0, 1.0),
                "joy_y" => self.joy.1 = value.clamp(-1.0, 1.0),
                "env_depth" => self.env_depth = value.clamp(0.0, 1.0),
                "env_loop" => self.env_loop = (value.round().max(0.0) as usize).min(3),
                "lfo_shape" => self.lfo_shape = (value.round().max(0.0) as usize).min(3),
                "lfo_rate" => self.lfo_rate = value.max(0.0),
                "lfo_x" => self.lfo_depth.0 = value,
                "lfo_y" => self.lfo_depth.1 = value,
                "cutoff" => self.cutoff = value,
                "resonance" => self.resonance = value,
                "env_filter" => self.env_filter = value,
                "key_follow" => self.key_follow = value,
                "f_attack" => self.f_adsr[0] = value,
                "f_decay" => self.f_adsr[1] = value,
                "f_sustain" => self.f_adsr[2] = value,
                "f_release" => self.f_adsr[3] = value,
                "attack" => self.amp_adsr[0] = value,
                "decay" => self.amp_adsr[1] = value,
                "sustain" => self.amp_adsr[2] = value,
                "release" => self.amp_adsr[3] = value,
                "velocity" => self.vel_amp = value.clamp(0.0, 1.0),
                "vel_filter" => self.vel_filter = value.clamp(0.0, 1.0),
                "spread" => self.spread = value.clamp(0.0, 1.0),
                "gain" => self.gain = db_to_gain(value),
                _ => return,
            },
        }
        self.update_envs();
    }

    fn note_on(&mut self, pitch: u8, velocity: f32) {
        self.clock += 1;
        let i = self
            .voices
            .iter()
            .position(|v| !v.amp.is_active())
            .unwrap_or_else(|| (0..VOICES).min_by_key(|&i| self.voices[i].age).unwrap_or(0));
        let joy = self.joy;
        let side = if self.clock.is_multiple_of(2) {
            1.0
        } else {
            -1.0
        };
        let pan = 0.5 + 0.5 * side * self.spread;
        let v = &mut self.voices[i];
        let fresh = !v.amp.is_active();
        v.pitch = pitch;
        v.vel = velocity.clamp(0.0, 1.0);
        v.age = self.clock;
        v.held = true;
        v.pan = ((2.0 * (1.0 - pan)).sqrt(), (2.0 * pan).sqrt());
        v.from = if fresh { joy } else { v.pos };
        v.pos = v.from;
        v.seg = 0;
        v.elapsed = 0.0;
        if fresh {
            v.phase = [0.0, 0.25, 0.5, 0.75];
            v.weights = [0.0; 4];
            v.filter.reset();
        }
        v.amp.gate_on();
        v.fenv.gate_on();
    }

    fn note_off(&mut self, pitch: u8) {
        for v in self
            .voices
            .iter_mut()
            .filter(|v| v.pitch == pitch && v.held)
        {
            v.held = false;
            v.amp.gate_off();
            v.fenv.gate_off();
        }
    }

    fn all_notes_off(&mut self) {
        for v in &mut self.voices {
            v.held = false;
            v.amp.gate_off();
            v.fenv.gate_off();
        }
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let sr = self.sr;
        let t = self.table;
        let mut voices = std::mem::take(&mut self.voices);
        for (l, r) in left.chunks_mut(CHUNK).zip(right.chunks_mut(CHUNK)) {
            let n = l.len();
            self.lfo_phase = math::fract(self.lfo_phase + self.lfo_rate * n as f32 / sr);
            let lfo = self.lfo();
            for v in voices.iter_mut().filter(|v| v.amp.is_active()) {
                // Control rate: joystick, weights, pitch and filter once per chunk.
                let (x, y) = self.step_env(v, n as f32);
                let (x, y) = (x + lfo * self.lfo_depth.0, y + lfo * self.lfo_depth.1);
                let mut target = mix_weights(x, y);
                let mut inc = [0f32; 4];
                let mut mip = [0usize; 4];
                for k in 0..4 {
                    target[k] *= self.level[k];
                    let hz = midi_to_hz(v.pitch as f32 + self.tune[k].0 + self.tune[k].1 / 100.0);
                    inc[k] = hz / sr;
                    mip[k] = Wavetable::mip_for(hz, sr);
                }
                let step =
                    std::array::from_fn::<f32, 4, _>(|k| (target[k] - v.weights[k]) / n as f32);
                let follow = 2f32.powf(self.key_follow * (v.pitch as f32 - 60.0) / 12.0);
                let vf = 1.0 - self.vel_filter + self.vel_filter * v.vel;
                let octaves = 8.0 * self.env_filter * v.fenv_value * vf;
                let cutoff = self.cutoff * follow * 2f32.powf(octaves);
                v.filter.set(cutoff.min(sr * 0.45), self.resonance, sr);
                let level = (1.0 - self.vel_amp + self.vel_amp * v.vel) * self.gain * VOICE_LEVEL;
                for (l, r) in l.iter_mut().zip(r.iter_mut()) {
                    let mut x = 0.0;
                    for k in 0..4 {
                        v.weights[k] += step[k];
                        if v.weights[k] > 1e-4 {
                            x += v.weights[k] * t.read(self.wave[k], mip[k], v.phase[k]);
                        }
                        v.phase[k] = math::fract(v.phase[k] + inc[k]);
                    }
                    v.fenv_value = v.fenv.next();
                    let s = v.filter.process(x) * v.amp.next() * level;
                    *l += s * v.pan.0;
                    *r += s * v.pan.1;
                }
                v.weights = target;
            }
        }
        self.voices = voices;
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}

static PRESETS: &[Preset] = &[
    Preset {
        name: "Vector Pad",
        tags: &["pad", "vector", "80s", "evolving", "digital"],
        params: &[
            ("c_wave", 15.0),
            ("env_depth", 1.0),
            ("env_loop", 2.0),
            ("env_t1", 1.5),
            ("env_t2", 2.5),
            ("env_t3", 2.5),
            ("env_t4", 3.0),
            ("attack", 0.9),
            ("release", 2.0),
            ("cutoff", 3_500.0),
        ],
    },
    Preset {
        name: "Glass Choir",
        tags: &["pad", "choir", "vox", "vector", "airy"],
        params: &[
            ("a_wave", 9.0),
            ("c_wave", 15.0),
            ("d_wave", 0.0),
            ("joy_x", -0.3),
            ("joy_y", 0.3),
            ("lfo_x", 0.3),
            ("lfo_y", 0.2),
            ("lfo_rate", 0.25),
            ("lfo_shape", 1.0),
            ("attack", 0.7),
            ("release", 1.8),
            ("cutoff", 7_000.0),
        ],
    },
    Preset {
        name: "Digital Bells",
        tags: &["bell", "vector", "80s", "digital", "bright"],
        params: &[
            ("a_wave", 12.0),
            ("b_wave", 13.0),
            ("b_coarse", 7.0),
            ("c_wave", 15.0),
            ("d_wave", 0.0),
            ("joy_x", 0.0),
            ("env_depth", 1.0),
            ("env_t1", 0.0),
            ("env_t2", 0.3),
            ("env_t3", 0.8),
            ("decay", 2.5),
            ("sustain", 0.0),
            ("release", 1.5),
            ("cutoff", 12_000.0),
            ("env_filter", 0.0),
        ],
    },
    Preset {
        name: "Wave Sequence Loop",
        tags: &["sequence", "rhythmic", "vector", "loop", "digital"],
        params: &[
            ("a_wave", 3.0),
            ("b_wave", 12.0),
            ("c_wave", 8.0),
            ("d_wave", 5.0),
            ("env_depth", 1.0),
            ("env_loop", 1.0),
            ("env_t1", 0.15),
            ("env_t2", 0.15),
            ("env_t3", 0.15),
            ("env_t4", 0.15),
            ("sustain", 0.9),
            ("cutoff", 4_000.0),
            ("resonance", 0.35),
        ],
    },
    Preset {
        name: "VS Brass",
        tags: &["brass", "vector", "80s", "punchy"],
        params: &[
            ("a_wave", 10.0),
            ("b_wave", 2.0),
            ("b_fine", 8.0),
            ("c_wave", 10.0),
            ("c_coarse", 0.0),
            ("c_fine", -8.0),
            ("d_wave", 2.0),
            ("joy_x", 0.0),
            ("cutoff", 1_200.0),
            ("env_filter", 0.5),
            ("f_attack", 0.08),
            ("f_decay", 0.6),
            ("f_sustain", 0.5),
            ("attack", 0.04),
            ("release", 0.3),
        ],
    },
    Preset {
        name: "Morph Bass",
        tags: &["bass", "vector", "digital", "punchy"],
        params: &[
            ("a_coarse", -12.0),
            ("b_wave", 4.0),
            ("c_wave", 14.0),
            ("c_coarse", 0.0),
            ("d_wave", 3.0),
            ("d_coarse", -12.0),
            ("joy_x", -1.0),
            ("env_depth", 0.8),
            ("env_t1", 0.25),
            ("env_x1", 1.0),
            ("cutoff", 700.0),
            ("resonance", 0.4),
            ("env_filter", 0.5),
            ("f_decay", 0.3),
            ("f_sustain", 0.1),
            ("decay", 0.4),
            ("sustain", 0.7),
            ("release", 0.1),
            ("spread", 0.0),
        ],
    },
    Preset {
        name: "Spinning Lead",
        tags: &["lead", "vector", "motion", "bright"],
        params: &[
            ("b_wave", 4.0),
            ("c_wave", 14.0),
            ("c_coarse", 7.0),
            ("d_wave", 13.0),
            ("joy_x", 0.0),
            ("lfo_x", 1.0),
            ("lfo_y", 1.0),
            ("lfo_rate", 3.0),
            ("lfo_shape", 1.0),
            ("cutoff", 6_000.0),
            ("resonance", 0.3),
            ("spread", 0.0),
        ],
    },
    Preset {
        name: "Metal Drone",
        tags: &["drone", "atmosphere", "vector", "dark", "metallic"],
        params: &[
            ("a_wave", 13.0),
            ("a_coarse", -12.0),
            ("b_wave", 12.0),
            ("c_wave", 15.0),
            ("c_coarse", -5.0),
            ("d_coarse", -24.0),
            ("env_depth", 1.0),
            ("env_loop", 1.0),
            ("env_t1", 3.0),
            ("env_t2", 4.0),
            ("env_t3", 3.5),
            ("env_t4", 5.0),
            ("attack", 2.0),
            ("release", 3.0),
            ("cutoff", 2_000.0),
            ("resonance", 0.5),
            ("spread", 0.8),
        ],
    },
    Preset {
        name: "Breathing Strings",
        tags: &["strings", "pad", "vector", "warm", "80s"],
        params: &[
            ("a_fine", -7.0),
            ("b_wave", 4.0),
            ("c_wave", 2.0),
            ("c_coarse", 0.0),
            ("c_fine", 7.0),
            ("d_wave", 1.0),
            ("d_coarse", 12.0),
            ("joy_x", 0.0),
            ("lfo_x", 0.6),
            ("lfo_rate", 0.2),
            ("attack", 0.5),
            ("release", 1.2),
            ("cutoff", 3_000.0),
            ("spread", 0.7),
        ],
    },
    Preset {
        name: "Vector Pluck",
        tags: &["pluck", "keys", "vector", "short"],
        params: &[
            ("a_wave", 14.0),
            ("b_wave", 12.0),
            ("c_wave", 2.0),
            ("c_coarse", 0.0),
            ("d_wave", 5.0),
            ("env_depth", 1.0),
            ("env_t1", 0.0),
            ("env_t2", 0.2),
            ("env_x2", 1.0),
            ("env_y2", 0.0),
            ("cutoff", 1_500.0),
            ("env_filter", 0.6),
            ("f_decay", 0.25),
            ("f_sustain", 0.0),
            ("decay", 0.5),
            ("sustain", 0.0),
            ("release", 0.3),
        ],
    },
    Preset {
        name: "Vowel Morph",
        tags: &["vox", "lead", "vector", "evolving"],
        params: &[
            ("a_wave", 8.0),
            ("b_wave", 9.0),
            ("c_wave", 8.0),
            ("c_coarse", 0.0),
            ("c_fine", 10.0),
            ("d_wave", 11.0),
            ("env_depth", 1.0),
            ("env_loop", 3.0),
            ("env_t1", 0.4),
            ("env_t2", 0.6),
            ("env_t3", 0.6),
            ("env_t4", 0.6),
            ("attack", 0.08),
            ("cutoff", 8_000.0),
        ],
    },
    Preset {
        name: "Crystal Keys",
        tags: &["keys", "bell", "vector", "bright", "80s"],
        params: &[
            ("a_wave", 0.0),
            ("b_wave", 15.0),
            ("d_wave", 1.0),
            ("joy_x", 0.2),
            ("joy_y", 0.3),
            ("decay", 1.2),
            ("sustain", 0.25),
            ("release", 0.6),
            ("velocity", 0.8),
            ("cutoff", 9_000.0),
        ],
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    fn peak(s: &mut Vector, frames: usize) -> f32 {
        let (mut l, mut r) = (vec![0.0; frames], vec![0.0; frames]);
        s.render(&mut l, &mut r);
        assert!(l.iter().chain(&r).all(|x| x.is_finite()));
        l.iter().chain(&r).fold(0f32, |m, x| m.max(x.abs()))
    }

    #[test]
    fn joystick_mixes_on_the_diamond_and_every_preset_sounds_in_range() {
        let close = |a: [f32; 4], b: [f32; 4]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-6);
        assert!(close(mix_weights(-1.0, 0.0), [1.0, 0.0, 0.0, 0.0]));
        assert!(close(mix_weights(0.0, 1.0), [0.0, 1.0, 0.0, 0.0]));
        assert!(close(mix_weights(1.0, 0.0), [0.0, 0.0, 1.0, 0.0]));
        assert!(close(mix_weights(0.0, -1.0), [0.0, 0.0, 0.0, 1.0]));
        assert!(close(mix_weights(0.0, 0.0), [0.25; 4]));

        // The mix envelope moves each voice's joystick: point 1 (pure C) is reached.
        let mut s = Vector::new(48_000.0);
        for (id, v) in [
            ("env_depth", 1.0),
            ("env_t1", 0.05),
            ("env_x1", 1.0),
            ("env_y1", 0.0),
            ("env_t2", 10.0),
        ] {
            s.set_param(id, v);
        }
        s.note_on(60, 1.0);
        assert!(peak(&mut s, 4_800) > 0.01);
        let w = s.voices.iter().find(|v| v.amp.is_active()).unwrap().weights;
        assert!(w[2] > 0.99, "weights {w:?}");

        assert!((12..=16).contains(&PRESETS.len()));
        for preset in PRESETS {
            let mut s = Vector::new(48_000.0);
            for (id, v) in preset.params {
                let info = INFO.params.iter().find(|i| i.id == *id);
                let info = info.unwrap_or_else(|| panic!("{}: unknown param {id}", preset.name));
                assert!(
                    (info.min..=info.max).contains(v),
                    "{}: {id}={v}",
                    preset.name
                );
                s.set_param(id, *v);
            }
            for n in [48, 60, 64, 67] {
                s.note_on(n, 0.9);
            }
            let p = peak(&mut s, 2_400);
            assert!(p > 0.005 && p < 2.0, "{} peak {p}", preset.name);
        }
    }
}
