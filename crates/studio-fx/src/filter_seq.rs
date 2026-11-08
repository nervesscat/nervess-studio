//! Filter sequencer and trance gate: a 16-step pattern locked to the song position, each step
//! offsetting a resonant filter's cutoff and switching a gate on or off. Swing, gate length and
//! depth, glided cutoff and smoothed gate edges (no clicks), with a free or synced LFO and an
//! envelope follower moving the cutoff on top of the steps.

use studio_device::{db_to_gain, DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::follower::{time_coeff, Detect, EnvelopeFollower};
use studio_dsp::saturate::tanh_fast;
use studio_dsp::{Svf, TAU};

const STEPS: usize = 16;
const MODES: &[&str] = &["Low Pass", "High Pass", "Band Pass"];
const SLOPES: &[&str] = &["12 dB", "24 dB"];
const RATES: &[&str] = &[
    "1/4", "1/8", "1/16", "1/32", "1/4 T", "1/8 T", "1/16 T", "1/4 D", "1/8 D", "1/16 D",
];
/// Beats per step for each rate.
const RATE_BEATS: [f64; 10] = [
    1.0,
    0.5,
    0.25,
    0.125,
    2.0 / 3.0,
    1.0 / 3.0,
    1.0 / 6.0,
    1.5,
    0.75,
    0.375,
];
const SHAPES: &[&str] = &["Sine", "Triangle", "Square", "Saw", "S&H"];
const DIVISIONS: &[&str] = &[
    "1/1", "1/2", "1/4", "1/8", "1/16", "1/32", "1/2 T", "1/4 T", "1/8 T", "1/16 T", "1/4 D",
    "1/8 D",
];
/// Beats per LFO cycle for each division.
const DIVISION_BEATS: [f32; 12] = [
    4.0,
    2.0,
    1.0,
    0.5,
    0.25,
    0.125,
    4.0 / 3.0,
    2.0 / 3.0,
    1.0 / 3.0,
    1.0 / 6.0,
    1.5,
    0.75,
];
/// Cutoff modulation is recomputed every this many samples.
const SUB_BLOCK: usize = 16;

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.filter_seq",
    name: "Filter Sequencer",
    role: DeviceRole::Effect,
    category: "Filter",
    description: "Tempo-synced 16-step filter sequencer and trance gate: per-step cutoff and gate, swing, gate length and depth, glide, plus LFO and envelope follower on the cutoff.",
    params: &[
        ParamInfo::new("steps", "Steps", 1.0, 16.0, 16.0, Unit::Generic).group("Sequence"),
        ParamInfo::choice("rate", "Rate", RATES, 2).group("Sequence"),
        ParamInfo::new("swing", "Swing", 0.0, 1.0, 0.0, Unit::Normal).group("Sequence"),
        ParamInfo::new("glide", "Glide", 0.5, 500.0, 5.0, Unit::Ms).group("Sequence"),
        ParamInfo::choice("mode", "Mode", MODES, 0).group("Filter"),
        ParamInfo::choice("slope", "Slope", SLOPES, 0).group("Filter"),
        ParamInfo::new("cutoff", "Cutoff", 20.0, 20_000.0, 2000.0, Unit::Hz).group("Filter"),
        ParamInfo::new("resonance", "Resonance", 0.0, 1.0, 0.3, Unit::Normal).group("Filter"),
        ParamInfo::new("step_1", "Step 1", -4.0, 4.0, 0.0, Unit::Generic).group("Steps"),
        ParamInfo::new("step_2", "Step 2", -4.0, 4.0, 0.0, Unit::Generic).group("Steps"),
        ParamInfo::new("step_3", "Step 3", -4.0, 4.0, 0.0, Unit::Generic).group("Steps"),
        ParamInfo::new("step_4", "Step 4", -4.0, 4.0, 0.0, Unit::Generic).group("Steps"),
        ParamInfo::new("step_5", "Step 5", -4.0, 4.0, 0.0, Unit::Generic).group("Steps"),
        ParamInfo::new("step_6", "Step 6", -4.0, 4.0, 0.0, Unit::Generic).group("Steps"),
        ParamInfo::new("step_7", "Step 7", -4.0, 4.0, 0.0, Unit::Generic).group("Steps"),
        ParamInfo::new("step_8", "Step 8", -4.0, 4.0, 0.0, Unit::Generic).group("Steps"),
        ParamInfo::new("step_9", "Step 9", -4.0, 4.0, 0.0, Unit::Generic).group("Steps"),
        ParamInfo::new("step_10", "Step 10", -4.0, 4.0, 0.0, Unit::Generic).group("Steps"),
        ParamInfo::new("step_11", "Step 11", -4.0, 4.0, 0.0, Unit::Generic).group("Steps"),
        ParamInfo::new("step_12", "Step 12", -4.0, 4.0, 0.0, Unit::Generic).group("Steps"),
        ParamInfo::new("step_13", "Step 13", -4.0, 4.0, 0.0, Unit::Generic).group("Steps"),
        ParamInfo::new("step_14", "Step 14", -4.0, 4.0, 0.0, Unit::Generic).group("Steps"),
        ParamInfo::new("step_15", "Step 15", -4.0, 4.0, 0.0, Unit::Generic).group("Steps"),
        ParamInfo::new("step_16", "Step 16", -4.0, 4.0, 0.0, Unit::Generic).group("Steps"),
        ParamInfo::new("gate_1", "Gate 1", 0.0, 1.0, 1.0, Unit::Toggle).group("Gate"),
        ParamInfo::new("gate_2", "Gate 2", 0.0, 1.0, 1.0, Unit::Toggle).group("Gate"),
        ParamInfo::new("gate_3", "Gate 3", 0.0, 1.0, 1.0, Unit::Toggle).group("Gate"),
        ParamInfo::new("gate_4", "Gate 4", 0.0, 1.0, 1.0, Unit::Toggle).group("Gate"),
        ParamInfo::new("gate_5", "Gate 5", 0.0, 1.0, 1.0, Unit::Toggle).group("Gate"),
        ParamInfo::new("gate_6", "Gate 6", 0.0, 1.0, 1.0, Unit::Toggle).group("Gate"),
        ParamInfo::new("gate_7", "Gate 7", 0.0, 1.0, 1.0, Unit::Toggle).group("Gate"),
        ParamInfo::new("gate_8", "Gate 8", 0.0, 1.0, 1.0, Unit::Toggle).group("Gate"),
        ParamInfo::new("gate_9", "Gate 9", 0.0, 1.0, 1.0, Unit::Toggle).group("Gate"),
        ParamInfo::new("gate_10", "Gate 10", 0.0, 1.0, 1.0, Unit::Toggle).group("Gate"),
        ParamInfo::new("gate_11", "Gate 11", 0.0, 1.0, 1.0, Unit::Toggle).group("Gate"),
        ParamInfo::new("gate_12", "Gate 12", 0.0, 1.0, 1.0, Unit::Toggle).group("Gate"),
        ParamInfo::new("gate_13", "Gate 13", 0.0, 1.0, 1.0, Unit::Toggle).group("Gate"),
        ParamInfo::new("gate_14", "Gate 14", 0.0, 1.0, 1.0, Unit::Toggle).group("Gate"),
        ParamInfo::new("gate_15", "Gate 15", 0.0, 1.0, 1.0, Unit::Toggle).group("Gate"),
        ParamInfo::new("gate_16", "Gate 16", 0.0, 1.0, 1.0, Unit::Toggle).group("Gate"),
        ParamInfo::new("gate_depth", "Depth", 0.0, 1.0, 0.0, Unit::Normal).group("Gate"),
        ParamInfo::new("gate_length", "Length", 0.05, 1.0, 0.5, Unit::Normal).group("Gate"),
        ParamInfo::new("gate_attack", "Attack", 0.1, 50.0, 1.0, Unit::Ms).group("Gate"),
        ParamInfo::new("gate_release", "Release", 0.5, 200.0, 5.0, Unit::Ms).group("Gate"),
        ParamInfo::choice("lfo_shape", "Shape", SHAPES, 0).group("LFO"),
        ParamInfo::new("lfo_rate", "Rate", 0.01, 20.0, 1.0, Unit::Hz).group("LFO"),
        ParamInfo::new("lfo_sync", "Sync", 0.0, 1.0, 0.0, Unit::Toggle).group("LFO"),
        ParamInfo::choice("lfo_div", "Division", DIVISIONS, 2).group("LFO"),
        ParamInfo::new("lfo_depth", "Depth (oct)", -4.0, 4.0, 0.0, Unit::Generic).group("LFO"),
        ParamInfo::new("env_amount", "Amount (oct)", -4.0, 4.0, 0.0, Unit::Generic)
            .group("Envelope"),
        ParamInfo::new("env_attack", "Attack", 0.1, 500.0, 5.0, Unit::Ms).group("Envelope"),
        ParamInfo::new("env_release", "Release", 5.0, 2000.0, 150.0, Unit::Ms).group("Envelope"),
        ParamInfo::new("env_sens", "Sensitivity", -24.0, 24.0, 0.0, Unit::Db).group("Envelope"),
        ParamInfo::new("mix", "Mix", 0.0, 1.0, 1.0, Unit::Normal).group("Output"),
    ],
};

static PRESETS: &[Preset] = &[
    Preset {
        name: "Trance Gate 1/16",
        tags: &["trance", "gate", "rhythmic", "pad"],
        params: &[
            ("cutoff", 20_000.0),
            ("resonance", 0.0),
            ("rate", 2.0),
            ("gate_depth", 1.0),
            ("gate_length", 0.7),
            ("gate_3", 0.0),
            ("gate_6", 0.0),
            ("gate_8", 0.0),
            ("gate_11", 0.0),
            ("gate_14", 0.0),
            ("gate_16", 0.0),
        ],
    },
    Preset {
        name: "Half Gate",
        tags: &["gate", "subtle", "pulse", "pad"],
        params: &[
            ("cutoff", 20_000.0),
            ("resonance", 0.0),
            ("rate", 2.0),
            ("gate_depth", 0.5),
            ("gate_length", 0.5),
            ("gate_attack", 3.0),
            ("gate_release", 20.0),
        ],
    },
    Preset {
        name: "Stutter",
        tags: &["stutter", "glitch", "gate", "edm"],
        params: &[
            ("cutoff", 20_000.0),
            ("resonance", 0.0),
            ("rate", 3.0),
            ("gate_depth", 1.0),
            ("gate_length", 0.35),
            ("gate_attack", 0.3),
            ("gate_release", 1.5),
        ],
    },
    Preset {
        name: "Acid Step Filter",
        tags: &["acid", "303", "bass", "step filter"],
        params: &[
            ("mode", 0.0),
            ("slope", 1.0),
            ("cutoff", 300.0),
            ("resonance", 0.75),
            ("glide", 25.0),
            ("step_1", 2.5),
            ("step_2", 0.0),
            ("step_3", 1.5),
            ("step_4", 3.0),
            ("step_5", 0.5),
            ("step_6", 2.0),
            ("step_7", 0.0),
            ("step_8", 3.5),
            ("step_9", 1.0),
            ("step_10", 2.5),
            ("step_11", 0.0),
            ("step_12", 1.5),
            ("step_13", 3.0),
            ("step_14", 0.5),
            ("step_15", 2.0),
            ("step_16", 1.0),
            ("env_amount", 1.0),
            ("env_sens", 6.0),
        ],
    },
    Preset {
        name: "Rising Sweep",
        tags: &["sweep", "riser", "build", "step filter"],
        params: &[
            ("mode", 0.0),
            ("slope", 1.0),
            ("cutoff", 1000.0),
            ("resonance", 0.5),
            ("glide", 60.0),
            ("step_1", -3.75),
            ("step_2", -3.25),
            ("step_3", -2.75),
            ("step_4", -2.25),
            ("step_5", -1.75),
            ("step_6", -1.25),
            ("step_7", -0.75),
            ("step_8", -0.25),
            ("step_9", 0.25),
            ("step_10", 0.75),
            ("step_11", 1.25),
            ("step_12", 1.75),
            ("step_13", 2.25),
            ("step_14", 2.75),
            ("step_15", 3.25),
            ("step_16", 3.75),
        ],
    },
    Preset {
        name: "Dotted Bounce",
        tags: &["dotted", "gate", "bounce", "house"],
        params: &[
            ("cutoff", 6000.0),
            ("resonance", 0.2),
            ("rate", 8.0),
            ("gate_depth", 0.9),
            ("gate_length", 0.6),
            ("gate_release", 15.0),
            ("lfo_sync", 1.0),
            ("lfo_div", 0.0),
            ("lfo_depth", 1.0),
        ],
    },
    Preset {
        name: "Triplet Chop",
        tags: &["triplet", "chop", "gate", "rhythmic"],
        params: &[
            ("cutoff", 20_000.0),
            ("resonance", 0.0),
            ("rate", 5.0),
            ("steps", 12.0),
            ("gate_depth", 1.0),
            ("gate_length", 0.5),
            ("gate_3", 0.0),
            ("gate_6", 0.0),
            ("gate_9", 0.0),
        ],
    },
    Preset {
        name: "Swung Band Steps",
        tags: &["swing", "band pass", "groove", "step filter"],
        params: &[
            ("mode", 2.0),
            ("cutoff", 900.0),
            ("resonance", 0.55),
            ("swing", 0.5),
            ("steps", 8.0),
            ("step_1", 0.0),
            ("step_2", 1.5),
            ("step_3", -1.0),
            ("step_4", 2.5),
            ("step_5", 0.5),
            ("step_6", -1.5),
            ("step_7", 2.0),
            ("step_8", 1.0),
            ("gate_depth", 0.6),
            ("gate_length", 0.8),
        ],
    },
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Low,
    High,
    Band,
}

#[derive(Default)]
struct Channel {
    a: Svf,
    b: Svf,
}

pub struct FilterSeq {
    sr: f32,
    mode: Mode,
    steep: bool,
    cutoff: f32,
    resonance: f32,
    count: usize,
    rate: usize,
    swing: f32,
    offsets: [f32; STEPS],
    gates: [bool; STEPS],
    gate_depth: f32,
    gate_length: f32,
    attack_ms: f32,
    release_ms: f32,
    /// Gate smoothing coefficients, from the times above.
    gate_attack: f32,
    gate_release: f32,
    glide: f32,
    shape: usize,
    lfo_rate: f32,
    sync: bool,
    division: usize,
    depth: f32,
    env_amount: f32,
    sens: f32,
    mix: f32,
    bpm: f32,
    follower: EnvelopeFollower,
    env_attack: f32,
    env_release: f32,
    ch: [Channel; 2],
    /// Song position in beats.
    beat: f64,
    /// The step playing now.
    step: usize,
    /// Smoothed gate gain, 0..1.
    gain: f32,
    /// Smoothed cutoff modulation, in octaves.
    oct: f32,
    phase: f32,
    held: f32,
    rng: u32,
    countdown: usize,
}

impl FilterSeq {
    pub fn new(sample_rate: f32) -> Self {
        let mut f = Self {
            sr: sample_rate,
            mode: Mode::Low,
            steep: false,
            cutoff: 2000.0,
            resonance: 0.3,
            count: STEPS,
            rate: 2,
            swing: 0.0,
            offsets: [0.0; STEPS],
            gates: [true; STEPS],
            gate_depth: 0.0,
            gate_length: 0.5,
            attack_ms: 1.0,
            release_ms: 5.0,
            gate_attack: 0.0,
            gate_release: 0.0,
            glide: 0.0,
            shape: 0,
            lfo_rate: 1.0,
            sync: false,
            division: 2,
            depth: 0.0,
            env_amount: 0.0,
            sens: 1.0,
            mix: 1.0,
            bpm: 120.0,
            follower: EnvelopeFollower::new(5.0, 150.0, Detect::Peak, sample_rate),
            env_attack: 5.0,
            env_release: 150.0,
            ch: [Channel::default(), Channel::default()],
            beat: 0.0,
            step: 0,
            gain: 1.0,
            oct: 0.0,
            phase: 0.0,
            held: 0.0,
            rng: 0x1234_5678,
            countdown: 0,
        };
        f.set_gate_times();
        f.set_glide(5.0);
        f.retune();
        f
    }

    fn set_gate_times(&mut self) {
        self.gate_attack = time_coeff(self.attack_ms, self.sr);
        self.gate_release = time_coeff(self.release_ms, self.sr);
    }

    fn set_glide(&mut self, ms: f32) {
        self.glide = (-(SUB_BLOCK as f32) / (ms.max(0.5) * 0.001 * self.sr)).exp();
    }

    fn lfo_hz(&self) -> f32 {
        if self.sync {
            self.bpm / 60.0 / DIVISION_BEATS[self.division]
        } else {
            self.lfo_rate
        }
    }

    fn rand(&mut self) -> f32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        (x >> 8) as f32 / 8_388_608.0 - 1.0
    }

    /// LFO value (-1..1) at `phase` (0..1).
    fn lfo_at(&self, phase: f32) -> f32 {
        match self.shape {
            0 => (phase * TAU).sin(),
            1 => 1.0 - 4.0 * (phase - 0.5).abs(),
            2 => {
                if phase < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
            3 => 2.0 * phase - 1.0,
            _ => self.held,
        }
    }

    /// Which step plays at `beat` and how far through it (0..1), with swing pushing every
    /// second step later (up to three quarters of the way through the pair at full swing).
    fn step_at(&self, beat: f64) -> (usize, f32) {
        let len = RATE_BEATS[self.rate];
        let pair = (beat / (2.0 * len)).floor();
        let pos = (beat / len - 2.0 * pair).clamp(0.0, 2.0);
        let split = 1.0 + 0.5 * self.swing as f64;
        let (odd, frac) = if pos < split {
            (0, pos / split)
        } else {
            (1, (pos - split) / (2.0 - split))
        };
        let n = (pair as i64) * 2 + odd;
        (n.rem_euclid(self.count as i64) as usize, frac as f32)
    }

    /// Sets both channels' filters for the current modulation.
    fn retune(&mut self) {
        let (sr, res) = (self.sr, self.resonance);
        let hz = (self.cutoff * self.oct.exp2()).clamp(20.0, 20_000.0);
        for c in &mut self.ch {
            if self.steep && self.mode != Mode::Band {
                // Cascade: a plain first stage, the resonance on the second.
                c.a.set(hz, 0.0, sr);
                c.b.set(hz, res, sr);
            } else {
                c.a.set(hz, res, sr);
            }
        }
    }

    /// Advances the LFO and envelope by one sub-block and glides the cutoff to the step's.
    fn modulate(&mut self, env: f32) {
        let inc = self.lfo_hz() / self.sr * SUB_BLOCK as f32;
        let before = self.phase;
        self.phase = (self.phase + inc).fract();
        if self.phase < before || inc >= 1.0 {
            self.held = self.rand();
        }
        let lfo = if self.depth != 0.0 {
            self.lfo_at(self.phase) * self.depth
        } else {
            0.0
        };
        let env_oct = (env * self.sens).min(1.0) * self.env_amount;
        let target = self.offsets[self.step] + lfo + env_oct;
        self.oct = target + (self.oct - target) * self.glide;
        self.retune();
    }

    #[inline]
    fn run(&mut self, i: usize, x: f32) -> f32 {
        let (mode, steep, res) = (self.mode, self.steep, self.resonance);
        let c = &mut self.ch[i];
        let o = c.a.process(x);
        match mode {
            Mode::Low if steep => c.b.process(o.low).low,
            Mode::High if steep => c.b.process(o.high).high,
            Mode::Low => o.low,
            Mode::High => o.high,
            // Normalised so the peak sits at unity whatever the resonance.
            Mode::Band => o.band * (2.0 - 1.98 * res),
        }
    }
}

/// Transparent below 1, then a soft shoulder that never exceeds 2.
#[inline]
fn safety(y: f32) -> f32 {
    let a = y.abs();
    if a <= 1.0 {
        y
    } else {
        y.signum() * (1.0 + tanh_fast(a - 1.0))
    }
}

/// The step index (0-based) a `step_N` / `gate_N` id names.
fn step_index(id: &str, prefix: &str) -> Option<usize> {
    let n: usize = id.strip_prefix(prefix)?.parse().ok()?;
    (1..=STEPS).contains(&n).then(|| n - 1)
}

impl Effect for FilterSeq {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        let idx = |n: usize| (value.round().max(0.0) as usize).min(n - 1);
        if let Some(i) = step_index(id, "step_") {
            self.offsets[i] = value.clamp(-4.0, 4.0);
            return;
        }
        if let Some(i) = step_index(id, "gate_") {
            self.gates[i] = value >= 0.5;
            return;
        }
        match id {
            "steps" => self.count = (value.round() as usize).clamp(1, STEPS),
            "rate" => self.rate = idx(RATES.len()),
            "swing" => self.swing = value.clamp(0.0, 1.0),
            "glide" => self.set_glide(value.clamp(0.5, 500.0)),
            "mode" => self.mode = [Mode::Low, Mode::High, Mode::Band][idx(MODES.len())],
            "slope" => self.steep = value >= 0.5,
            "cutoff" => self.cutoff = value.clamp(20.0, 20_000.0),
            "resonance" => self.resonance = value.clamp(0.0, 1.0),
            "gate_depth" => self.gate_depth = value.clamp(0.0, 1.0),
            "gate_length" => self.gate_length = value.clamp(0.05, 1.0),
            "gate_attack" => {
                self.attack_ms = value.clamp(0.1, 50.0);
                self.set_gate_times();
            }
            "gate_release" => {
                self.release_ms = value.clamp(0.5, 200.0);
                self.set_gate_times();
            }
            "lfo_shape" => self.shape = idx(SHAPES.len()),
            "lfo_rate" => self.lfo_rate = value.clamp(0.01, 20.0),
            "lfo_sync" => self.sync = value >= 0.5,
            "lfo_div" => self.division = idx(DIVISIONS.len()),
            "lfo_depth" => self.depth = value.clamp(-4.0, 4.0),
            "env_amount" => self.env_amount = value.clamp(-4.0, 4.0),
            "env_attack" => self.env_attack = value.clamp(0.1, 500.0),
            "env_release" => self.env_release = value.clamp(5.0, 2000.0),
            "env_sens" => self.sens = db_to_gain(value.clamp(-24.0, 24.0)),
            "mix" => self.mix = value.clamp(0.0, 1.0),
            _ => return,
        }
        self.follower
            .set_times(self.env_attack, self.env_release, self.sr);
        self.retune();
    }

    fn set_tempo(&mut self, bpm: f32) {
        self.bpm = bpm.clamp(20.0, 999.0);
    }

    /// The pattern is locked to the song: step 1 falls on every bar line of the pattern from
    /// the top, wherever playback starts or loops. A synced LFO follows too.
    fn set_position(&mut self, beats: f64) {
        self.beat = beats;
        if self.sync {
            self.phase = (beats / DIVISION_BEATS[self.division] as f64).rem_euclid(1.0) as f32;
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.run_block(left, right, None);
    }

    /// With a sidechain, the envelope follower listens to the key instead of the input: a kick
    /// can open (or, with a negative amount, close) the filter on a pad.
    fn accepts_sidechain(&self) -> bool {
        true
    }

    fn process_sidechain(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        key_left: &[f32],
        key_right: &[f32],
    ) {
        self.run_block(left, right, Some((key_left, key_right)));
    }

    fn reset(&mut self) {
        for c in &mut self.ch {
            c.a.reset();
            c.b.reset();
        }
        self.follower.reset();
        self.beat = 0.0;
        self.step = 0;
        self.oct = self.offsets[0];
        self.gain = if self.gates[0] {
            1.0
        } else {
            1.0 - self.gate_depth
        };
        self.phase = 0.0;
        self.held = 0.0;
        self.rng = 0x1234_5678;
        self.countdown = 0;
        self.retune();
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}

impl FilterSeq {
    /// The block, with the envelope follower listening to `key` (a sidechain) when given,
    /// else to the input.
    fn run_block(&mut self, left: &mut [f32], right: &mut [f32], key: Option<(&[f32], &[f32])>) {
        // Pull the input down as resonance rises so the peak does not explode.
        let pad = 1.0 - 0.5 * self.resonance;
        let mix = self.mix;
        let inc = self.bpm as f64 / 60.0 / self.sr as f64;
        let closed = 1.0 - self.gate_depth;
        for (i, (l, r)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
            let detect = match key {
                Some((kl, kr)) => kl[i].abs().max(kr[i].abs()),
                None => l.abs().max(r.abs()),
            };
            let env = self.follower.process(detect);
            let (step, frac) = self.step_at(self.beat);
            self.beat += inc;
            if step != self.step {
                self.step = step;
                // A new step glides from the next sub-block on, without waiting for it.
                self.countdown = 0;
            }
            if self.countdown == 0 {
                self.countdown = SUB_BLOCK;
                self.modulate(env);
            }
            self.countdown -= 1;
            let open = self.gates[step] && frac < self.gate_length;
            let target = if open { 1.0 } else { closed };
            let k = if target > self.gain {
                self.gate_attack
            } else {
                self.gate_release
            };
            self.gain = target + (self.gain - target) * k;
            let (dl, dr) = (*l, *r);
            let ya = safety(self.run(0, dl * pad)) * self.gain;
            let yb = safety(self.run(1, dr * pad)) * self.gain;
            *l = dl + (ya - dl) * mix;
            *r = dr + (yb - dr) * mix;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;
    /// One sixteenth at 120 BPM.
    const STEP: usize = 6000;

    fn sine(n: usize, freq: f32, amp: f32) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (TAU * freq * i as f32 / SR).sin())
            .collect()
    }

    fn render(f: &mut FilterSeq, x: &[f32]) -> Vec<f32> {
        let (mut l, mut r) = (x.to_vec(), x.to_vec());
        for (cl, cr) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
            f.process(cl, cr);
        }
        assert!(l
            .iter()
            .chain(r.iter())
            .all(|v| v.is_finite() && v.abs() <= 2.0));
        l
    }

    fn rms(v: &[f32]) -> f32 {
        (v.iter().map(|s| s * s).sum::<f32>() / v.len() as f32).sqrt()
    }

    #[test]
    fn gate_silences_off_steps_on_the_beat_grid() {
        let mut f = FilterSeq::new(SR);
        f.set_tempo(120.0);
        f.set_param("cutoff", 20_000.0);
        f.set_param("resonance", 0.0);
        f.set_param("gate_depth", 1.0);
        f.set_param("gate_length", 1.0);
        f.set_param("gate_attack", 0.5);
        f.set_param("gate_release", 0.5);
        for i in (2..=16).step_by(2) {
            f.set_param(&format!("gate_{i}"), 0.0);
        }
        f.reset();
        let y = render(&mut f, &sine(48_000, 1000.0, 0.5));
        // Eight sixteenths in a second: odd ones (1, 3, ...) on, even ones shut.
        let margin = 300;
        for s in 0..8 {
            let level = rms(&y[s * STEP + margin..(s + 1) * STEP - margin]);
            if s % 2 == 0 {
                assert!(level > 0.25, "step {s} on: {level}");
            } else {
                assert!(level < 1e-3, "step {s} off: {level}");
            }
        }
        // Half depth leaves the off steps at half level.
        f.set_param("gate_depth", 0.5);
        f.reset();
        let y = render(&mut f, &sine(24_000, 1000.0, 0.5));
        let ratio = rms(&y[STEP + margin..2 * STEP - margin]) / rms(&y[margin..STEP - margin]);
        assert!((ratio - 0.5).abs() < 0.05, "{ratio}");
        // Length 0.5: the second half of an on step is shut.
        f.set_param("gate_depth", 1.0);
        f.set_param("gate_length", 0.5);
        f.reset();
        let y = render(&mut f, &sine(STEP, 1000.0, 0.5));
        assert!(rms(&y[margin..STEP / 2 - margin]) > 0.25);
        assert!(rms(&y[STEP / 2 + margin..STEP - margin]) < 1e-3);
    }

    #[test]
    fn steps_move_the_cutoff_over_time() {
        let mut f = FilterSeq::new(SR);
        f.set_tempo(120.0);
        f.set_param("slope", 1.0);
        f.set_param("cutoff", 300.0);
        f.set_param("resonance", 0.0);
        f.set_param("steps", 2.0);
        f.set_param("step_2", 4.0);
        f.reset();
        let y = render(&mut f, &sine(24_000, 3000.0, 0.5));
        let margin = 1000;
        let shut = rms(&y[margin..STEP - margin]);
        let open = rms(&y[STEP + margin..2 * STEP - margin]);
        let shut_again = rms(&y[2 * STEP + margin..3 * STEP - margin]);
        assert!(open > 10.0 * shut, "open {open} shut {shut}");
        assert!(open > 10.0 * shut_again, "pattern of two repeats");
    }

    #[test]
    fn set_position_locks_the_pattern_to_the_song() {
        let make = || {
            let mut f = FilterSeq::new(SR);
            f.set_tempo(120.0);
            f.set_param("gate_depth", 1.0);
            f.set_param("swing", 0.3);
            f.set_param("step_2", 2.0);
            f.set_param("gate_3", 0.0);
            f.set_param("lfo_sync", 1.0);
            f.set_param("lfo_depth", 1.0);
            f.reset();
            f
        };
        let block = 256;
        let play = |f: &mut FilterSeq, from: usize, to: usize| {
            let x = sine(to * block, 220.0, 0.4);
            let mut out = Vec::new();
            for n in from..to {
                let (mut l, mut r) = (
                    x[n * block..(n + 1) * block].to_vec(),
                    x[n * block..(n + 1) * block].to_vec(),
                );
                f.set_position((n * block) as f64 / 24_000.0);
                f.process(&mut l, &mut r);
                out.extend(l);
            }
            out
        };
        let mut through = make();
        let all = play(&mut through, 0, 180);
        let mut joined = make();
        play(&mut joined, 40, 77);
        joined.reset();
        let part = play(&mut joined, 77, 180);
        let settle = 6000;
        let diff = all[77 * block + settle..]
            .iter()
            .zip(&part[settle..])
            .fold(0f32, |m, (a, b)| m.max((a - b).abs()));
        assert!(diff < 2e-3, "{diff}");
    }

    #[test]
    fn bounded_and_finite_at_extremes() {
        let mut f = FilterSeq::new(SR);
        f.set_tempo(999.0);
        for (id, v) in [
            ("resonance", 1.0),
            ("rate", 3.0),
            ("swing", 1.0),
            ("glide", 0.5),
            ("gate_depth", 1.0),
            ("gate_length", 0.05),
            ("gate_attack", 0.1),
            ("gate_release", 0.5),
            ("lfo_shape", 4.0),
            ("lfo_rate", 20.0),
            ("lfo_depth", 4.0),
            ("env_amount", 4.0),
            ("env_sens", 24.0),
        ] {
            f.set_param(id, v);
        }
        for i in 1..=16 {
            let v = if i % 2 == 0 { 4.0 } else { -4.0 };
            f.set_param(&format!("step_{i}"), v);
        }
        for mode in 0..3 {
            for slope in 0..2 {
                f.set_param("mode", mode as f32);
                f.set_param("slope", slope as f32);
                f.reset();
                render(&mut f, &sine(12_000, 300.0, 1.0));
            }
        }
    }

    #[test]
    fn presets_use_real_params_in_range() {
        assert_eq!(PRESETS.len(), 8);
        for p in PRESETS {
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|i| i.id == *id).expect(id);
                assert!((info.min..=info.max).contains(v), "{} {id}", p.name);
            }
        }
    }
}
