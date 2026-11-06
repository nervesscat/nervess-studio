//! Six-operator FM after the Yamaha DX7: all 32 algorithms with their feedback loops, the
//! DX rate/level envelopes, ratio or fixed frequencies (coarse/fine/detune), output levels on
//! the DX curve, velocity and keyboard rate scaling, and the LFO with pitch and amplitude
//! modulation. Values are in DX units (0..99, 0..7) so DX programmers feel at home.

pub mod sysex;

use studio_device::{
    db_to_gain, midi_to_hz, DeviceInfo, DeviceRole, Instrument, ParamInfo, Preset, Unit,
};
use studio_dsp::dx_env::level_db;
use studio_dsp::fm_op::MAX_INDEX;
use studio_dsp::{DxEnv, FmOp};

macro_rules! dx_op_params {
    ($(($n:literal, $group:literal, $level:expr)),* ; $($global:expr),* $(,)?) => {
        &[
            $(
                ParamInfo::choice(concat!("op", $n, "_mode"), "Mode", &["Ratio", "Fixed"], 0)
                    .group($group),
                ParamInfo::new(concat!("op", $n, "_coarse"), "Coarse", 0.0, 31.0, 1.0, Unit::Generic)
                    .group($group),
                ParamInfo::new(concat!("op", $n, "_fine"), "Fine", 0.0, 99.0, 0.0, Unit::Generic)
                    .group($group),
                ParamInfo::new(concat!("op", $n, "_detune"), "Detune", -7.0, 7.0, 0.0, Unit::Generic)
                    .group($group),
                ParamInfo::new(concat!("op", $n, "_r1"), "R1", 0.0, 99.0, 99.0, Unit::Generic)
                    .group($group),
                ParamInfo::new(concat!("op", $n, "_r2"), "R2", 0.0, 99.0, 99.0, Unit::Generic)
                    .group($group),
                ParamInfo::new(concat!("op", $n, "_r3"), "R3", 0.0, 99.0, 99.0, Unit::Generic)
                    .group($group),
                ParamInfo::new(concat!("op", $n, "_r4"), "R4", 0.0, 99.0, 99.0, Unit::Generic)
                    .group($group),
                ParamInfo::new(concat!("op", $n, "_l1"), "L1", 0.0, 99.0, 99.0, Unit::Generic)
                    .group($group),
                ParamInfo::new(concat!("op", $n, "_l2"), "L2", 0.0, 99.0, 99.0, Unit::Generic)
                    .group($group),
                ParamInfo::new(concat!("op", $n, "_l3"), "L3", 0.0, 99.0, 99.0, Unit::Generic)
                    .group($group),
                ParamInfo::new(concat!("op", $n, "_l4"), "L4", 0.0, 99.0, 0.0, Unit::Generic)
                    .group($group),
                ParamInfo::new(concat!("op", $n, "_level"), "Output Level", 0.0, 99.0, $level, Unit::Generic)
                    .group($group),
                ParamInfo::new(concat!("op", $n, "_vel"), "Velocity", 0.0, 7.0, 0.0, Unit::Generic)
                    .group($group),
                ParamInfo::new(concat!("op", $n, "_rate_scale"), "Rate Scaling", 0.0, 7.0, 0.0, Unit::Generic)
                    .group($group),
                ParamInfo::new(concat!("op", $n, "_ams"), "AM Sens", 0.0, 3.0, 0.0, Unit::Generic)
                    .group($group),
            )*
            $($global),*
        ]
    };
}

const ALGO_NAMES: &[&str] = &[
    "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16", "17",
    "18", "19", "20", "21", "22", "23", "24", "25", "26", "27", "28", "29", "30", "31", "32",
];
const LFO_WAVES: &[&str] = &["Triangle", "Saw Down", "Saw Up", "Square", "Sine", "S/Hold"];

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "synth.dx",
    name: "DX",
    role: DeviceRole::Instrument,
    category: "FM",
    description: "DX7-style 6-operator FM: 32 algorithms, rate/level envelopes, ratio/fixed \
                  operators, LFO. Tine pianos, rubber basses, brass, bells, glassy 80s pads.",
    params: dx_op_params!(
        (1, "Op 1", 99.0),
        (2, "Op 2", 0.0),
        (3, "Op 3", 0.0),
        (4, "Op 4", 0.0),
        (5, "Op 5", 0.0),
        (6, "Op 6", 0.0);
        ParamInfo::choice("algorithm", "Algorithm", ALGO_NAMES, 0).group("Global"),
        ParamInfo::new("feedback", "Feedback", 0.0, 7.0, 0.0, Unit::Generic).group("Global"),
        ParamInfo::new("transpose", "Transpose", -24.0, 24.0, 0.0, Unit::Semitones)
            .group("Global"),
        ParamInfo::choice("lfo_wave", "Wave", LFO_WAVES, 0).group("LFO"),
        ParamInfo::new("lfo_speed", "Speed", 0.0, 99.0, 35.0, Unit::Generic).group("LFO"),
        ParamInfo::new("lfo_delay", "Delay", 0.0, 99.0, 0.0, Unit::Generic).group("LFO"),
        ParamInfo::new("lfo_pmd", "Pitch Mod Depth", 0.0, 99.0, 0.0, Unit::Generic).group("LFO"),
        ParamInfo::new("lfo_amd", "Amp Mod Depth", 0.0, 99.0, 0.0, Unit::Generic).group("LFO"),
        ParamInfo::new("pms", "Pitch Mod Sens", 0.0, 7.0, 3.0, Unit::Generic).group("LFO"),
        ParamInfo::new("gain", "Gain", -48.0, 12.0, 0.0, Unit::Db),
    ),
};

/// One DX7 algorithm. `mods[k]`: bit mask of the operators modulating op k+1 (bit j = op j+1).
/// `fb`: (source, destination) operator indices of the feedback path: the same op for
/// self-feedback, or a loop (algorithms 4 and 6).
#[derive(Debug, Clone, Copy)]
struct Algo {
    mods: [u8; 6],
    carriers: u8,
    fb: (usize, usize),
}

const fn op(n: u8) -> u8 {
    1 << (n - 1)
}

const fn algo(mods: [u8; 6], carriers: u8, fb_src: usize, fb_dst: usize) -> Algo {
    Algo {
        mods,
        carriers,
        fb: (fb_src - 1, fb_dst - 1),
    }
}

const O1: u8 = op(1);
const O2: u8 = op(2);
const O3: u8 = op(3);
const O4: u8 = op(4);
const O5: u8 = op(5);
const O6: u8 = op(6);

/// The DX7 chart. Every modulator has a higher number than its target, so ops run 6 → 1.
const ALGOS: [Algo; 32] = [
    algo([O2, 0, O4, O5, O6, 0], O1 | O3, 6, 6),
    algo([O2, 0, O4, O5, O6, 0], O1 | O3, 2, 2),
    algo([O2, O3, 0, O5, O6, 0], O1 | O4, 6, 6),
    algo([O2, O3, 0, O5, O6, 0], O1 | O4, 4, 6),
    algo([O2, 0, O4, 0, O6, 0], O1 | O3 | O5, 6, 6),
    algo([O2, 0, O4, 0, O6, 0], O1 | O3 | O5, 5, 6),
    algo([O2, 0, O4 | O5, 0, O6, 0], O1 | O3, 6, 6),
    algo([O2, 0, O4 | O5, 0, O6, 0], O1 | O3, 4, 4),
    algo([O2, 0, O4 | O5, 0, O6, 0], O1 | O3, 2, 2),
    algo([O2, O3, 0, O5 | O6, 0, 0], O1 | O4, 3, 3),
    algo([O2, O3, 0, O5 | O6, 0, 0], O1 | O4, 6, 6),
    algo([O2, 0, O4 | O5 | O6, 0, 0, 0], O1 | O3, 2, 2),
    algo([O2, 0, O4 | O5 | O6, 0, 0, 0], O1 | O3, 6, 6),
    algo([O2, 0, O4, O5 | O6, 0, 0], O1 | O3, 6, 6),
    algo([O2, 0, O4, O5 | O6, 0, 0], O1 | O3, 2, 2),
    algo([O2 | O3 | O5, 0, O4, 0, O6, 0], O1, 6, 6),
    algo([O2 | O3 | O5, 0, O4, 0, O6, 0], O1, 2, 2),
    algo([O2 | O3 | O4, 0, 0, O5, O6, 0], O1, 3, 3),
    algo([O2, O3, 0, O6, O6, 0], O1 | O4 | O5, 6, 6),
    algo([O3, O3, 0, O5 | O6, 0, 0], O1 | O2 | O4, 3, 3),
    algo([O3, O3, 0, O6, O6, 0], O1 | O2 | O4 | O5, 3, 3),
    algo([O2, 0, O6, O6, O6, 0], O1 | O3 | O4 | O5, 6, 6),
    algo([0, O3, 0, O6, O6, 0], O1 | O2 | O4 | O5, 6, 6),
    algo([0, 0, O6, O6, O6, 0], O1 | O2 | O3 | O4 | O5, 6, 6),
    algo([0, 0, 0, O6, O6, 0], O1 | O2 | O3 | O4 | O5, 6, 6),
    algo([0, O3, 0, O5 | O6, 0, 0], O1 | O2 | O4, 6, 6),
    algo([0, O3, 0, O5 | O6, 0, 0], O1 | O2 | O4, 3, 3),
    algo([O2, 0, O4, O5, 0, 0], O1 | O3 | O6, 5, 5),
    algo([0, 0, O4, 0, O6, 0], O1 | O2 | O3 | O5, 6, 6),
    algo([0, 0, O4, O5, 0, 0], O1 | O2 | O3 | O6, 5, 5),
    algo([0, 0, 0, 0, O6, 0], O1 | O2 | O3 | O4 | O5, 6, 6),
    algo([0, 0, 0, 0, 0, 0], O1 | O2 | O3 | O4 | O5 | O6, 6, 6),
];

const VOICES: usize = 16;
const CONTROL: usize = 16;
const OUT: f32 = 0.2;
/// Pitch modulation sensitivity 0..7 as semitones of swing at full depth.
const PMS: [f32; 8] = [0.0, 0.08, 0.16, 0.27, 0.5, 0.9, 2.0, 4.0];
/// Amplitude modulation sensitivity 0..3 as dB of dip at full depth.
const AMS: [f32; 4] = [0.0, 8.0, 20.0, 40.0];

#[derive(Debug, Clone, Copy)]
struct OpParams {
    fixed: bool,
    coarse: f32,
    fine: f32,
    detune: f32,
    rates: [f32; 4],
    levels: [f32; 4],
    level_gain: f32,
    vel: f32,
    rate_scale: f32,
    ams: usize,
}

impl Default for OpParams {
    fn default() -> Self {
        Self {
            fixed: false,
            coarse: 1.0,
            fine: 0.0,
            detune: 0.0,
            rates: [99.0; 4],
            levels: [99.0, 99.0, 99.0, 0.0],
            level_gain: 0.0,
            vel: 0.0,
            rate_scale: 0.0,
            ams: 0,
        }
    }
}

impl OpParams {
    /// Frequency for a note at `note_hz`.
    fn freq(&self, note_hz: f32) -> f32 {
        let detune = (self.detune * 1.2 / 1200.0).exp2();
        if self.fixed {
            10f32.powf((self.coarse as i32 % 4) as f32 + self.fine / 100.0) * detune
        } else {
            let c = if self.coarse < 0.5 { 0.5 } else { self.coarse };
            note_hz * c * (1.0 + self.fine / 100.0) * detune
        }
    }
}

struct Voice {
    pitch: u8,
    velocity: f32,
    age: u64,
    held: bool,
    ops: [FmOp; 6],
    envs: [DxEnv; 6],
    /// Each op's gain at the end of the last block, for interpolation.
    gains: [f32; 6],
    /// Last two outputs of each op, for the feedback path.
    hist: [[f32; 2]; 6],
}

pub struct Dx {
    sr: f32,
    voices: Vec<Voice>,
    clock: u64,
    ops: [OpParams; 6],
    algo: usize,
    feedback: f32,
    transpose: f32,
    lfo_wave: u8,
    lfo_inc: f32,
    lfo_phase: f32,
    lfo_value: f32,
    lfo_sh: f32,
    lfo_delay: f32,
    lfo_time: f32,
    pmd: f32,
    amd: f32,
    pms: usize,
    rng: u32,
    gain: f32,
}

impl Dx {
    pub fn new(sample_rate: f32) -> Self {
        let voices = (0..VOICES)
            .map(|_| Voice {
                pitch: 0,
                velocity: 0.0,
                age: 0,
                held: false,
                ops: Default::default(),
                envs: Default::default(),
                gains: [0.0; 6],
                hist: [[0.0; 2]; 6],
            })
            .collect();
        let mut s = Self {
            sr: sample_rate,
            voices,
            clock: 0,
            ops: [OpParams::default(); 6],
            algo: 0,
            feedback: 0.0,
            transpose: 0.0,
            lfo_wave: 0,
            lfo_inc: 0.0,
            lfo_phase: 0.0,
            lfo_value: 0.0,
            lfo_sh: 0.0,
            lfo_delay: 0.0,
            lfo_time: 0.0,
            pmd: 0.0,
            amd: 0.0,
            pms: 3,
            rng: 0x2F6B_1D3A,
            gain: 1.0,
        };
        for p in INFO.params {
            s.set_param(p.id, p.default);
        }
        s
    }

    fn set_env(&mut self, op: usize, voice: usize) {
        let p = &self.ops[op];
        let v = &mut self.voices[voice];
        // DX keyboard rate scaling: higher keys run faster.
        let offset = p.rate_scale * (v.pitch as f32 / 3.0 - 7.0) / 8.0 * (64.0 / 41.0);
        v.envs[op].set(p.rates, p.levels, offset.max(0.0));
    }

    fn voice_active(&self, v: &Voice) -> bool {
        let carriers = ALGOS[self.algo].carriers;
        (0..6).any(|k| carriers & (1 << k) != 0 && v.envs[k].is_active())
    }

    /// Advances the LFO by one control block; returns (bipolar value, delay fade).
    fn lfo_tick(&mut self, len: usize) -> (f32, f32) {
        self.lfo_phase += self.lfo_inc * len as f32;
        if self.lfo_phase >= 1.0 {
            self.lfo_phase -= self.lfo_phase.floor();
            let mut x = self.rng;
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            self.rng = x;
            self.lfo_sh = (x >> 8) as f32 * (2.0 / 16_777_216.0) - 1.0;
        }
        let p = self.lfo_phase;
        self.lfo_value = match self.lfo_wave {
            1 => 1.0 - 2.0 * p,
            2 => 2.0 * p - 1.0,
            3 => {
                if p < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
            4 => (p * studio_dsp::TAU).sin(),
            5 => self.lfo_sh,
            _ => 1.0 - 4.0 * (p - 0.5).abs(),
        };
        self.lfo_time += len as f32 / self.sr;
        let fade = if self.lfo_delay <= 0.0 {
            1.0
        } else {
            ((self.lfo_time / self.lfo_delay) * 2.0 - 1.0).clamp(0.0, 1.0)
        };
        (self.lfo_value, fade)
    }
}

impl Instrument for Dx {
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
            if op >= 6 {
                return;
            }
            let p = &mut self.ops[op];
            let mut env = false;
            match field {
                "mode" => p.fixed = value >= 0.5,
                "coarse" => p.coarse = value.round(),
                "fine" => p.fine = value.round(),
                "detune" => p.detune = value.round(),
                "r1" | "r2" | "r3" | "r4" => {
                    p.rates[(field.as_bytes()[1] - b'1') as usize] = value;
                    env = true;
                }
                "l1" | "l2" | "l3" | "l4" => {
                    p.levels[(field.as_bytes()[1] - b'1') as usize] = value;
                    env = true;
                }
                "level" => {
                    p.level_gain = if value <= 0.0 {
                        0.0
                    } else {
                        db_to_gain(level_db(value))
                    }
                }
                "vel" => p.vel = value,
                "rate_scale" => {
                    p.rate_scale = value;
                    env = true;
                }
                "ams" => p.ams = value.round().clamp(0.0, 3.0) as usize,
                _ => return,
            }
            if env {
                for v in 0..VOICES {
                    self.set_env(op, v);
                }
            }
            return;
        }
        match id {
            "algorithm" => self.algo = (value.round().max(0.0) as usize).min(31),
            "feedback" => {
                let fb = value.round().clamp(0.0, 7.0);
                self.feedback = if fb == 0.0 {
                    0.0
                } else {
                    std::f32::consts::PI * (fb - 7.0).exp2()
                };
            }
            "transpose" => self.transpose = value.round(),
            "lfo_wave" => self.lfo_wave = value.round().clamp(0.0, 5.0) as u8,
            "lfo_speed" => {
                let hz = 0.062 * (value.clamp(0.0, 99.0) * 0.1).exp2();
                self.lfo_inc = hz / self.sr;
            }
            "lfo_delay" => self.lfo_delay = (value.clamp(0.0, 99.0) / 99.0).powi(2) * 6.0,
            "lfo_pmd" => self.pmd = value / 99.0,
            "lfo_amd" => self.amd = value / 99.0,
            "pms" => self.pms = value.round().clamp(0.0, 7.0) as usize,
            "gain" => self.gain = db_to_gain(value),
            _ => {}
        }
    }

    fn note_on(&mut self, pitch: u8, velocity: f32) {
        self.clock += 1;
        if !self.voices.iter().any(|v| v.held) {
            self.lfo_time = 0.0;
        }
        let i = self
            .voices
            .iter()
            .position(|v| v.pitch == pitch && self.voice_active(v))
            .or_else(|| self.voices.iter().position(|v| !self.voice_active(v)))
            .unwrap_or_else(|| (0..VOICES).min_by_key(|&i| self.voices[i].age).unwrap_or(0));
        let restart = !self.voice_active(&self.voices[i]);
        {
            let v = &mut self.voices[i];
            v.pitch = pitch;
            v.velocity = velocity.clamp(0.0, 1.0);
            v.age = self.clock;
            v.held = true;
        }
        for k in 0..6 {
            self.set_env(k, i);
        }
        let v = &mut self.voices[i];
        for k in 0..6 {
            if restart {
                v.ops[k].reset();
                v.hist[k] = [0.0; 2];
                v.gains[k] = 0.0;
            }
            v.envs[k].key_on();
        }
    }

    fn note_off(&mut self, pitch: u8) {
        for v in self
            .voices
            .iter_mut()
            .filter(|v| v.pitch == pitch && v.held)
        {
            v.held = false;
            for e in &mut v.envs {
                e.key_off();
            }
        }
    }

    fn all_notes_off(&mut self) {
        for v in &mut self.voices {
            v.held = false;
            for e in &mut v.envs {
                e.key_off();
            }
        }
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let n = left.len().min(right.len());
        let algo = ALGOS[self.algo];
        let carrier_scale = OUT / (algo.carriers.count_ones() as f32).sqrt();
        let (fb_src, fb_dst) = algo.fb;
        let mut start = 0;
        while start < n {
            let len = (n - start).min(CONTROL);
            let (lfo, fade) = self.lfo_tick(len);
            let pitch_mod = lfo * fade * self.pmd * PMS[self.pms];
            let am = (0.5 + 0.5 * lfo) * fade * self.amd;
            let dt = len as f32 / self.sr;
            let inv_len = 1.0 / len as f32;
            let mut buf = [0.0f32; CONTROL];

            for v in self.voices.iter_mut() {
                if !(0..6).any(|k| algo.carriers & (1 << k) != 0 && v.envs[k].is_active()) {
                    continue;
                }
                let note_hz = midi_to_hz(v.pitch as f32 + self.transpose + pitch_mod);
                let mut from = [0.0f32; 6];
                let mut step = [0.0f32; 6];
                let mut inv_scale = [0.0f32; 6];
                for k in 0..6 {
                    let p = &self.ops[k];
                    v.ops[k].set_freq(p.freq(note_hz), self.sr);
                    let env = v.envs[k].advance(dt);
                    let vel_db = -p.vel / 7.0 * 30.0 * (1.0 - v.velocity);
                    let am_db = -AMS[p.ams] * am;
                    let scale = if algo.carriers & (1 << k) != 0 {
                        carrier_scale
                    } else {
                        MAX_INDEX
                    };
                    inv_scale[k] = 1.0 / scale;
                    let target = env * p.level_gain * db_to_gain(vel_db + am_db) * scale;
                    from[k] = v.gains[k];
                    step[k] = (target - from[k]) * inv_len;
                    v.gains[k] = target;
                }
                for (i, out) in buf.iter_mut().take(len).enumerate() {
                    let t = (i + 1) as f32;
                    let mut o = [0.0f32; 6];
                    let mut sum = 0.0;
                    for k in (0..6).rev() {
                        let mask = algo.mods[k];
                        let mut pm = 0.0;
                        for (j, &oj) in o.iter().enumerate() {
                            if mask & (1 << j) != 0 {
                                pm += oj;
                            }
                        }
                        let g = from[k] + step[k] * t;
                        if k == fb_dst && self.feedback > 0.0 {
                            let h = v.hist[fb_src];
                            pm += self.feedback * 0.5 * (h[0] + h[1]);
                        }
                        let unit = v.ops[k].next(pm, 1.0);
                        o[k] = unit * g;
                        // Feedback sees the op at its own output level, not the routing scale.
                        let h = &mut v.hist[k];
                        h[1] = h[0];
                        h[0] = o[k] * inv_scale[k];
                        if algo.carriers & (1 << k) != 0 {
                            sum += o[k];
                        }
                    }
                    *out += sum;
                }
            }
            for (i, &x) in buf.iter().take(len).enumerate() {
                left[start + i] += x * self.gain;
                right[start + i] += x * self.gain;
            }
            start += len;
        }
    }
}

/// A preset from per-operator rows: `(op, coarse, fine, detune, level, [R1..R4], [L1..L4],
/// velocity)`, plus global `(id, value)` pairs.
macro_rules! dx_preset {
    (
        $name:literal, $tags:expr,
        [$(($gid:literal, $gv:expr)),* $(,)?],
        [$(($n:literal, $c:expr, $f:expr, $d:expr, $lv:expr,
            [$r1:expr, $r2:expr, $r3:expr, $r4:expr],
            [$l1:expr, $l2:expr, $l3:expr, $l4:expr], $vel:expr)),* $(,)?]
    ) => {
        Preset {
            name: $name,
            tags: $tags,
            params: &[
                $(($gid, $gv),)*
                $(
                    (concat!("op", $n, "_coarse"), $c),
                    (concat!("op", $n, "_fine"), $f),
                    (concat!("op", $n, "_detune"), $d),
                    (concat!("op", $n, "_level"), $lv),
                    (concat!("op", $n, "_r1"), $r1),
                    (concat!("op", $n, "_r2"), $r2),
                    (concat!("op", $n, "_r3"), $r3),
                    (concat!("op", $n, "_r4"), $r4),
                    (concat!("op", $n, "_l1"), $l1),
                    (concat!("op", $n, "_l2"), $l2),
                    (concat!("op", $n, "_l3"), $l3),
                    (concat!("op", $n, "_l4"), $l4),
                    (concat!("op", $n, "_vel"), $vel),
                )*
            ],
        }
    };
}

static PRESETS: &[Preset] = &[
    dx_preset!(
        "Tine Piano",
        &["keys", "epiano", "80s", "dx", "classic"],
        [("algorithm", 4.0), ("feedback", 6.0), ("gain", -1.5)],
        [
            (
                1,
                1.0,
                0.0,
                0.0,
                99.0,
                [96.0, 25.0, 25.0, 67.0],
                [99.0, 75.0, 0.0, 0.0],
                2.0
            ),
            (
                2,
                1.0,
                0.0,
                0.0,
                70.0,
                [95.0, 50.0, 35.0, 78.0],
                [99.0, 75.0, 0.0, 0.0],
                6.0
            ),
            (
                3,
                1.0,
                0.0,
                3.0,
                93.0,
                [95.0, 29.0, 20.0, 50.0],
                [99.0, 95.0, 0.0, 0.0],
                2.0
            ),
            (
                4,
                14.0,
                0.0,
                0.0,
                58.0,
                [95.0, 20.0, 20.0, 50.0],
                [99.0, 95.0, 0.0, 0.0],
                7.0
            ),
            (
                5,
                1.0,
                0.0,
                -3.0,
                85.0,
                [95.0, 29.0, 20.0, 50.0],
                [99.0, 95.0, 0.0, 0.0],
                0.0
            ),
            (
                6,
                1.0,
                0.0,
                0.0,
                66.0,
                [95.0, 29.0, 20.0, 50.0],
                [99.0, 95.0, 0.0, 0.0],
                5.0
            ),
        ]
    ),
    dx_preset!(
        "Rubber Bass",
        &["bass", "80s", "dx", "punchy"],
        [("algorithm", 0.0), ("feedback", 5.0), ("gain", 0.0)],
        [
            (
                1,
                0.0,
                0.0,
                0.0,
                99.0,
                [95.0, 60.0, 40.0, 60.0],
                [99.0, 85.0, 70.0, 0.0],
                1.0
            ),
            (
                2,
                0.0,
                0.0,
                0.0,
                82.0,
                [95.0, 70.0, 40.0, 60.0],
                [99.0, 70.0, 50.0, 0.0],
                4.0
            ),
            (
                3,
                0.0,
                0.0,
                0.0,
                90.0,
                [95.0, 40.0, 30.0, 60.0],
                [99.0, 80.0, 0.0, 0.0],
                0.0
            ),
            (
                4,
                1.0,
                0.0,
                0.0,
                75.0,
                [95.0, 75.0, 40.0, 60.0],
                [99.0, 60.0, 0.0, 0.0],
                3.0
            ),
            (
                5,
                3.0,
                0.0,
                0.0,
                60.0,
                [95.0, 80.0, 40.0, 60.0],
                [99.0, 50.0, 0.0, 0.0],
                0.0
            ),
            (
                6,
                1.0,
                0.0,
                0.0,
                70.0,
                [95.0, 70.0, 40.0, 60.0],
                [99.0, 60.0, 0.0, 0.0],
                0.0
            ),
        ]
    ),
    dx_preset!(
        "Bright Brass",
        &["brass", "80s", "dx", "bright", "stab"],
        [("algorithm", 21.0), ("feedback", 7.0), ("gain", -5.0)],
        [
            (
                1,
                1.0,
                0.0,
                0.0,
                99.0,
                [72.0, 76.0, 99.0, 71.0],
                [99.0, 88.0, 96.0, 0.0],
                0.0
            ),
            (
                2,
                1.0,
                0.0,
                0.0,
                86.0,
                [62.0, 51.0, 29.0, 71.0],
                [82.0, 95.0, 96.0, 0.0],
                2.0
            ),
            (
                3,
                1.0,
                0.0,
                2.0,
                98.0,
                [72.0, 76.0, 99.0, 71.0],
                [99.0, 88.0, 96.0, 0.0],
                0.0
            ),
            (
                4,
                1.0,
                0.0,
                -2.0,
                97.0,
                [72.0, 76.0, 99.0, 71.0],
                [99.0, 88.0, 96.0, 0.0],
                0.0
            ),
            (
                5,
                1.0,
                0.0,
                0.0,
                96.0,
                [72.0, 76.0, 99.0, 71.0],
                [99.0, 88.0, 96.0, 0.0],
                0.0
            ),
            (
                6,
                1.0,
                0.0,
                0.0,
                80.0,
                [62.0, 51.0, 29.0, 71.0],
                [82.0, 95.0, 96.0, 0.0],
                2.0
            ),
        ]
    ),
    dx_preset!(
        "String Section",
        &["strings", "pad", "dx", "warm"],
        [
            ("algorithm", 1.0),
            ("feedback", 4.0),
            ("lfo_speed", 30.0),
            ("lfo_pmd", 6.0),
            ("gain", -2.5)
        ],
        [
            (
                1,
                1.0,
                0.0,
                0.0,
                99.0,
                [45.0, 24.0, 20.0, 41.0],
                [99.0, 85.0, 70.0, 0.0],
                0.0
            ),
            (
                2,
                1.0,
                0.0,
                0.0,
                75.0,
                [75.0, 85.0, 54.0, 41.0],
                [99.0, 90.0, 80.0, 0.0],
                1.0
            ),
            (
                3,
                1.0,
                0.0,
                3.0,
                95.0,
                [45.0, 24.0, 20.0, 41.0],
                [99.0, 85.0, 70.0, 0.0],
                0.0
            ),
            (
                4,
                3.0,
                0.0,
                0.0,
                60.0,
                [50.0, 30.0, 25.0, 41.0],
                [99.0, 85.0, 75.0, 0.0],
                0.0
            ),
            (
                5,
                1.0,
                0.0,
                -3.0,
                70.0,
                [50.0, 30.0, 25.0, 41.0],
                [99.0, 85.0, 75.0, 0.0],
                0.0
            ),
            (
                6,
                1.0,
                0.0,
                0.0,
                65.0,
                [50.0, 30.0, 25.0, 41.0],
                [99.0, 85.0, 75.0, 0.0],
                0.0
            ),
        ]
    ),
    dx_preset!(
        "Tubular Bells",
        &["bell", "chime", "dx", "long"],
        [("algorithm", 4.0), ("gain", -2.0)],
        [
            (
                1,
                1.0,
                0.0,
                0.0,
                99.0,
                [95.0, 22.0, 25.0, 30.0],
                [99.0, 0.0, 0.0, 0.0],
                0.0
            ),
            (
                2,
                3.0,
                50.0,
                0.0,
                78.0,
                [95.0, 24.0, 25.0, 30.0],
                [99.0, 0.0, 0.0, 0.0],
                3.0
            ),
            (
                3,
                1.0,
                0.0,
                4.0,
                92.0,
                [95.0, 22.0, 25.0, 30.0],
                [99.0, 0.0, 0.0, 0.0],
                0.0
            ),
            (
                4,
                3.0,
                50.0,
                -2.0,
                74.0,
                [95.0, 24.0, 25.0, 30.0],
                [99.0, 0.0, 0.0, 0.0],
                3.0
            ),
            (
                5,
                2.0,
                0.0,
                0.0,
                85.0,
                [95.0, 30.0, 25.0, 30.0],
                [99.0, 0.0, 0.0, 0.0],
                0.0
            ),
            (
                6,
                5.0,
                0.0,
                0.0,
                70.0,
                [95.0, 35.0, 25.0, 30.0],
                [99.0, 0.0, 0.0, 0.0],
                2.0
            ),
        ]
    ),
    dx_preset!(
        "Marimba",
        &["mallet", "percussive", "dx", "wood"],
        [("algorithm", 4.0), ("gain", 3.0)],
        [
            (
                1,
                1.0,
                0.0,
                0.0,
                99.0,
                [99.0, 45.0, 30.0, 50.0],
                [99.0, 0.0, 0.0, 0.0],
                1.0
            ),
            (
                2,
                4.0,
                0.0,
                0.0,
                80.0,
                [99.0, 70.0, 30.0, 50.0],
                [99.0, 0.0, 0.0, 0.0],
                5.0
            ),
            (
                3,
                4.0,
                0.0,
                0.0,
                70.0,
                [99.0, 62.0, 30.0, 50.0],
                [99.0, 0.0, 0.0, 0.0],
                2.0
            ),
            (
                4,
                1.0,
                0.0,
                0.0,
                60.0,
                [99.0, 80.0, 30.0, 50.0],
                [99.0, 0.0, 0.0, 0.0],
                3.0
            ),
        ]
    ),
    dx_preset!(
        "Harpsichord",
        &["keys", "baroque", "dx", "bright", "pluck"],
        [("algorithm", 4.0), ("feedback", 4.0)],
        [
            (
                1,
                1.0,
                0.0,
                0.0,
                99.0,
                [95.0, 40.0, 30.0, 60.0],
                [99.0, 60.0, 0.0, 0.0],
                1.0
            ),
            (
                2,
                3.0,
                0.0,
                0.0,
                82.0,
                [95.0, 50.0, 30.0, 60.0],
                [99.0, 60.0, 0.0, 0.0],
                2.0
            ),
            (
                3,
                2.0,
                0.0,
                2.0,
                92.0,
                [95.0, 45.0, 30.0, 60.0],
                [99.0, 60.0, 0.0, 0.0],
                1.0
            ),
            (
                4,
                5.0,
                0.0,
                0.0,
                78.0,
                [95.0, 55.0, 30.0, 60.0],
                [99.0, 60.0, 0.0, 0.0],
                2.0
            ),
            (
                5,
                4.0,
                0.0,
                -2.0,
                80.0,
                [95.0, 45.0, 30.0, 60.0],
                [99.0, 60.0, 0.0, 0.0],
                1.0
            ),
            (
                6,
                7.0,
                0.0,
                0.0,
                70.0,
                [95.0, 55.0, 30.0, 60.0],
                [99.0, 60.0, 0.0, 0.0],
                2.0
            ),
        ]
    ),
    dx_preset!(
        "Funk Clav",
        &["keys", "clav", "funk", "dx"],
        [("algorithm", 2.0), ("feedback", 6.0)],
        [
            (
                1,
                1.0,
                0.0,
                0.0,
                99.0,
                [95.0, 40.0, 30.0, 90.0],
                [99.0, 60.0, 0.0, 0.0],
                2.0
            ),
            (
                2,
                3.0,
                0.0,
                0.0,
                85.0,
                [95.0, 55.0, 30.0, 90.0],
                [99.0, 50.0, 0.0, 0.0],
                4.0
            ),
            (
                3,
                1.0,
                0.0,
                0.0,
                80.0,
                [95.0, 60.0, 30.0, 90.0],
                [99.0, 40.0, 0.0, 0.0],
                3.0
            ),
            (
                4,
                1.0,
                0.0,
                0.0,
                99.0,
                [95.0, 45.0, 30.0, 90.0],
                [99.0, 60.0, 0.0, 0.0],
                2.0
            ),
            (
                5,
                3.0,
                0.0,
                0.0,
                80.0,
                [95.0, 60.0, 30.0, 90.0],
                [99.0, 50.0, 0.0, 0.0],
                4.0
            ),
            (
                6,
                1.0,
                0.0,
                0.0,
                75.0,
                [95.0, 60.0, 30.0, 90.0],
                [99.0, 40.0, 0.0, 0.0],
                3.0
            ),
        ]
    ),
    dx_preset!(
        "Breathy Flute",
        &["flute", "woodwind", "dx", "soft"],
        [
            ("algorithm", 4.0),
            ("gain", 4.0),
            ("feedback", 7.0),
            ("lfo_speed", 35.0),
            ("lfo_delay", 40.0),
            ("lfo_pmd", 12.0),
            ("lfo_wave", 4.0),
        ],
        [
            (
                1,
                1.0,
                0.0,
                0.0,
                99.0,
                [60.0, 40.0, 40.0, 60.0],
                [99.0, 95.0, 90.0, 0.0],
                1.0
            ),
            (
                2,
                1.0,
                0.0,
                0.0,
                62.0,
                [60.0, 40.0, 40.0, 60.0],
                [99.0, 90.0, 85.0, 0.0],
                2.0
            ),
            (
                3,
                2.0,
                0.0,
                0.0,
                70.0,
                [55.0, 40.0, 40.0, 60.0],
                [99.0, 90.0, 80.0, 0.0],
                1.0
            ),
            (
                4,
                1.0,
                0.0,
                0.0,
                50.0,
                [55.0, 40.0, 40.0, 60.0],
                [99.0, 90.0, 80.0, 0.0],
                0.0
            ),
            (
                5,
                1.0,
                0.0,
                0.0,
                60.0,
                [70.0, 40.0, 40.0, 60.0],
                [99.0, 80.0, 70.0, 0.0],
                0.0
            ),
            (
                6,
                1.0,
                0.0,
                0.0,
                72.0,
                [70.0, 40.0, 40.0, 60.0],
                [99.0, 80.0, 70.0, 0.0],
                0.0
            ),
        ]
    ),
    dx_preset!(
        "Sync Lead",
        &["lead", "80s", "dx", "bright", "vibrato"],
        [
            ("algorithm", 0.0),
            ("feedback", 7.0),
            ("lfo_speed", 38.0),
            ("lfo_delay", 50.0),
            ("lfo_pmd", 15.0),
            ("lfo_wave", 4.0),
        ],
        [
            (
                1,
                1.0,
                0.0,
                0.0,
                99.0,
                [99.0, 60.0, 99.0, 70.0],
                [99.0, 95.0, 95.0, 0.0],
                0.0
            ),
            (
                2,
                1.0,
                0.0,
                0.0,
                85.0,
                [99.0, 60.0, 99.0, 70.0],
                [99.0, 90.0, 90.0, 0.0],
                2.0
            ),
            (
                3,
                1.0,
                0.0,
                7.0,
                90.0,
                [99.0, 60.0, 99.0, 70.0],
                [99.0, 95.0, 95.0, 0.0],
                0.0
            ),
            (
                4,
                1.0,
                0.0,
                0.0,
                85.0,
                [99.0, 60.0, 99.0, 70.0],
                [99.0, 90.0, 90.0, 0.0],
                2.0
            ),
            (
                5,
                2.0,
                0.0,
                0.0,
                70.0,
                [99.0, 60.0, 99.0, 70.0],
                [99.0, 90.0, 90.0, 0.0],
                0.0
            ),
            (
                6,
                1.0,
                0.0,
                0.0,
                80.0,
                [99.0, 60.0, 99.0, 70.0],
                [99.0, 90.0, 90.0, 0.0],
                0.0
            ),
        ]
    ),
    dx_preset!(
        "Choir Pad",
        &["pad", "choir", "dx", "airy"],
        [
            ("algorithm", 30.0),
            ("gain", 5.0),
            ("feedback", 3.0),
            ("lfo_speed", 25.0),
            ("lfo_amd", 15.0),
            ("lfo_pmd", 5.0),
        ],
        [
            (
                1,
                1.0,
                0.0,
                0.0,
                90.0,
                [40.0, 30.0, 20.0, 35.0],
                [99.0, 90.0, 85.0, 0.0],
                0.0
            ),
            (
                2,
                2.0,
                0.0,
                3.0,
                80.0,
                [38.0, 30.0, 20.0, 35.0],
                [99.0, 90.0, 85.0, 0.0],
                0.0
            ),
            (
                3,
                1.0,
                0.0,
                -4.0,
                88.0,
                [42.0, 30.0, 20.0, 35.0],
                [99.0, 90.0, 85.0, 0.0],
                0.0
            ),
            (
                4,
                3.0,
                0.0,
                0.0,
                70.0,
                [36.0, 30.0, 20.0, 35.0],
                [99.0, 90.0, 85.0, 0.0],
                0.0
            ),
            (
                5,
                1.0,
                0.0,
                2.0,
                85.0,
                [40.0, 30.0, 20.0, 35.0],
                [99.0, 90.0, 85.0, 0.0],
                0.0
            ),
            (
                6,
                4.0,
                0.0,
                0.0,
                60.0,
                [40.0, 30.0, 20.0, 35.0],
                [99.0, 90.0, 85.0, 0.0],
                0.0
            ),
        ]
    ),
    dx_preset!(
        "Glass Bell Pad",
        &["pad", "bell", "glassy", "dx", "80s"],
        [("algorithm", 4.0), ("feedback", 2.0)],
        [
            (
                1,
                1.0,
                0.0,
                0.0,
                99.0,
                [50.0, 25.0, 20.0, 30.0],
                [99.0, 90.0, 80.0, 0.0],
                0.0
            ),
            (
                2,
                7.0,
                0.0,
                0.0,
                68.0,
                [60.0, 30.0, 20.0, 30.0],
                [99.0, 80.0, 70.0, 0.0],
                2.0
            ),
            (
                3,
                2.0,
                0.0,
                5.0,
                92.0,
                [50.0, 25.0, 20.0, 30.0],
                [99.0, 90.0, 80.0, 0.0],
                0.0
            ),
            (
                4,
                9.0,
                0.0,
                0.0,
                64.0,
                [60.0, 30.0, 20.0, 30.0],
                [99.0, 80.0, 70.0, 0.0],
                2.0
            ),
            (
                5,
                4.0,
                0.0,
                -5.0,
                75.0,
                [50.0, 25.0, 20.0, 30.0],
                [99.0, 90.0, 80.0, 0.0],
                0.0
            ),
            (
                6,
                11.0,
                0.0,
                0.0,
                60.0,
                [60.0, 30.0, 20.0, 30.0],
                [99.0, 80.0, 70.0, 0.0],
                2.0
            ),
        ]
    ),
    dx_preset!(
        "Pipe Organ",
        &["organ", "dx", "sustained"],
        [("algorithm", 31.0), ("gain", 4.0)],
        [
            (
                1,
                0.0,
                0.0,
                0.0,
                85.0,
                [99.0, 99.0, 99.0, 90.0],
                [99.0, 99.0, 99.0, 0.0],
                0.0
            ),
            (
                2,
                1.0,
                0.0,
                0.0,
                99.0,
                [99.0, 99.0, 99.0, 90.0],
                [99.0, 99.0, 99.0, 0.0],
                0.0
            ),
            (
                3,
                2.0,
                0.0,
                0.0,
                85.0,
                [99.0, 99.0, 99.0, 90.0],
                [99.0, 99.0, 99.0, 0.0],
                0.0
            ),
            (
                4,
                3.0,
                0.0,
                0.0,
                80.0,
                [99.0, 99.0, 99.0, 90.0],
                [99.0, 99.0, 99.0, 0.0],
                0.0
            ),
            (
                5,
                4.0,
                0.0,
                0.0,
                75.0,
                [99.0, 99.0, 99.0, 90.0],
                [99.0, 99.0, 99.0, 0.0],
                0.0
            ),
            (
                6,
                8.0,
                0.0,
                0.0,
                70.0,
                [99.0, 99.0, 99.0, 90.0],
                [99.0, 99.0, 99.0, 0.0],
                0.0
            ),
        ]
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0f32, |m, v| m.max(v.abs()))
    }

    #[test]
    fn a_note_makes_sound_and_release_ends_it() {
        let mut s = Dx::new(48_000.0);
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
    fn presets_are_valid_and_a_chord_stays_in_range() {
        assert!((12..=16).contains(&PRESETS.len()));
        for preset in PRESETS {
            let mut s = Dx::new(48_000.0);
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
            let p = peak(&l);
            assert!(l.iter().all(|x| x.is_finite()), "{}", preset.name);
            assert!(p > 0.05 && p < 1.0, "{}: peak {p}", preset.name);
        }
    }

    #[test]
    fn algorithm_table_matches_the_dx7_chart() {
        for (i, a) in ALGOS.iter().enumerate() {
            assert!(a.carriers != 0, "alg {} has a carrier", i + 1);
            for (k, &m) in a.mods.iter().enumerate() {
                assert_eq!(
                    m & ((1 << (k + 1)) - 1),
                    0,
                    "alg {}: op {} fed from below",
                    i + 1,
                    k + 1
                );
                assert_eq!(m & a.carriers, 0, "alg {}: a carrier modulates", i + 1);
            }
            assert!(a.fb.0 < 6 && a.fb.1 < 6);
            // Every op is either a carrier or modulates something.
            let used = a.mods.iter().fold(a.carriers, |acc, &m| acc | m);
            assert_eq!(used, 0b11_1111, "alg {} uses all six ops", i + 1);
        }
        // Spot checks against the chart.
        assert_eq!(ALGOS[0].carriers, O1 | O3);
        assert_eq!(ALGOS[0].fb, (5, 5));
        assert_eq!(ALGOS[1].fb, (1, 1));
        assert_eq!(ALGOS[4].carriers, O1 | O3 | O5);
        assert_eq!(ALGOS[31].carriers, 0b11_1111);
        assert_eq!(ALGOS[3].fb, (3, 5), "alg 4 loops op 4 back into op 6");
    }
}
