//! Tuned comb filter: a short fractional delay, fed back (resonant peaks at every harmonic of the
//! set frequency) or fed forward (notches between them), with positive or negative polarity,
//! damping in the loop, stereo detune, a free or tempo-synced LFO and an envelope follower on the
//! pitch. Jet flanges, metallic resonators, plucked Karplus-style rings, robot voices.

use studio_device::{db_to_gain, DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::follower::{Detect, EnvelopeFollower};
use studio_dsp::saturate::tanh_fast;
use studio_dsp::{DelayLine, TAU};

const TYPES: &[&str] = &["Feedback", "Feedforward"];
const POLARITIES: &[&str] = &["+", "-"];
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
/// Pitch modulation is recomputed every this many samples; the delay glides per sample.
const SUB_BLOCK: usize = 16;
/// Lowest comb frequency reachable with modulation: sets the delay buffer's size.
const MIN_HZ: f32 = 10.0;

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.comb_filter",
    name: "Comb Filter",
    role: DeviceRole::Effect,
    category: "Filter",
    description: "Tuned comb filter: feedback or feedforward, positive or negative polarity, damping, stereo detune, synced LFO and envelope follower on the pitch. Jet flanges, metallic resonators, Karplus rings, robot voices.",
    params: &[
        ParamInfo::choice("type", "Type", TYPES, 0).group("Comb"),
        ParamInfo::choice("polarity", "Polarity", POLARITIES, 0).group("Comb"),
        ParamInfo::new("freq", "Frequency", 20.0, 5000.0, 220.0, Unit::Hz).group("Comb"),
        ParamInfo::new("feedback", "Feedback", 0.0, 0.98, 0.7, Unit::Normal).group("Comb"),
        ParamInfo::new("damping", "Damping", 0.0, 1.0, 0.2, Unit::Normal).group("Comb"),
        ParamInfo::new("spread", "Spread", 0.0, 100.0, 0.0, Unit::Cents).group("Comb"),
        ParamInfo::choice("lfo_shape", "Shape", SHAPES, 0).group("LFO"),
        ParamInfo::new("lfo_rate", "Rate", 0.01, 20.0, 0.5, Unit::Hz).group("LFO"),
        ParamInfo::new("lfo_sync", "Sync", 0.0, 1.0, 0.0, Unit::Toggle).group("LFO"),
        ParamInfo::choice("lfo_div", "Division", DIVISIONS, 2).group("LFO"),
        ParamInfo::new("lfo_depth", "Depth", -24.0, 24.0, 0.0, Unit::Semitones).group("LFO"),
        ParamInfo::new("lfo_phase", "Stereo Phase", 0.0, 180.0, 0.0, Unit::Generic).group("LFO"),
        ParamInfo::new("env_amount", "Amount", -24.0, 24.0, 0.0, Unit::Semitones)
            .group("Envelope"),
        ParamInfo::new("env_attack", "Attack", 0.1, 500.0, 5.0, Unit::Ms).group("Envelope"),
        ParamInfo::new("env_release", "Release", 5.0, 2000.0, 150.0, Unit::Ms).group("Envelope"),
        ParamInfo::new("env_sens", "Sensitivity", -24.0, 24.0, 0.0, Unit::Db).group("Envelope"),
        ParamInfo::new("mix", "Mix", 0.0, 1.0, 1.0, Unit::Normal).group("Output"),
        ParamInfo::new("output", "Output", -24.0, 6.0, 0.0, Unit::Db).group("Output"),
    ],
};

static PRESETS: &[Preset] = &[
    Preset {
        name: "Jet Flanger",
        tags: &["flanger", "jet", "sweep", "stereo"],
        params: &[
            ("freq", 400.0),
            ("feedback", 0.85),
            ("damping", 0.1),
            ("lfo_shape", 1.0),
            ("lfo_rate", 0.12),
            ("lfo_depth", 24.0),
            ("lfo_phase", 90.0),
            ("mix", 0.5),
        ],
    },
    Preset {
        name: "Metallic Resonator",
        tags: &["metallic", "resonator", "drums", "industrial"],
        params: &[
            ("freq", 180.0),
            ("feedback", 0.95),
            ("damping", 0.05),
            ("spread", 7.0),
            ("mix", 0.6),
        ],
    },
    Preset {
        name: "Karplus Ring",
        tags: &["karplus", "pluck", "string", "resonator"],
        params: &[
            ("freq", 110.0),
            ("feedback", 0.98),
            ("damping", 0.45),
            ("mix", 0.7),
            ("output", -3.0),
        ],
    },
    Preset {
        name: "Envelope Comb",
        tags: &["envelope", "auto-wah", "funk", "drums"],
        params: &[
            ("freq", 300.0),
            ("feedback", 0.8),
            ("damping", 0.2),
            ("env_amount", 12.0),
            ("env_attack", 2.0),
            ("env_release", 200.0),
            ("env_sens", 6.0),
        ],
    },
    Preset {
        name: "Synced Sweep",
        tags: &["sync", "sweep", "rhythmic", "edm"],
        params: &[
            ("freq", 600.0),
            ("feedback", 0.85),
            ("lfo_shape", 1.0),
            ("lfo_sync", 1.0),
            ("lfo_div", 2.0),
            ("lfo_depth", 12.0),
            ("mix", 0.8),
        ],
    },
    Preset {
        name: "Hollow Tube",
        tags: &["hollow", "odd harmonics", "negative", "tube"],
        params: &[
            ("polarity", 1.0),
            ("freq", 250.0),
            ("feedback", 0.9),
            ("damping", 0.3),
            ("mix", 0.8),
        ],
    },
    Preset {
        name: "Phasey Notches",
        tags: &["feedforward", "notch", "stereo", "subtle"],
        params: &[
            ("type", 1.0),
            ("freq", 800.0),
            ("feedback", 0.9),
            ("spread", 20.0),
            ("lfo_rate", 0.3),
            ("lfo_depth", 7.0),
            ("lfo_phase", 180.0),
        ],
    },
    Preset {
        name: "Robot Steps",
        tags: &["robot", "sample and hold", "sync", "glitch"],
        params: &[
            ("freq", 200.0),
            ("feedback", 0.9),
            ("damping", 0.15),
            ("lfo_shape", 4.0),
            ("lfo_sync", 1.0),
            ("lfo_div", 4.0),
            ("lfo_depth", 12.0),
        ],
    },
];

struct Channel {
    line: DelayLine,
    /// The damping one-pole's state.
    lp: f32,
    /// Current (gliding) delay and its target, in samples.
    delay: f32,
    target: f32,
}

pub struct CombFilter {
    sr: f32,
    feedforward: bool,
    sign: f32,
    freq: f32,
    feedback: f32,
    damping: f32,
    spread: f32,
    shape: usize,
    rate: f32,
    sync: bool,
    division: usize,
    depth: f32,
    stereo: f32,
    env_amount: f32,
    sens: f32,
    mix: f32,
    output: f32,
    bpm: f32,
    follower: EnvelopeFollower,
    env_attack: f32,
    env_release: f32,
    ch: [Channel; 2],
    phase: f32,
    held: [f32; 2],
    rng: u32,
    countdown: usize,
    /// Per-sample glide coefficient on the delay time (~10 ms).
    glide: f32,
}

const RNG_SEED: u32 = 0x1234_5678;

impl CombFilter {
    pub fn new(sample_rate: f32) -> Self {
        let max = (sample_rate / MIN_HZ).ceil() as usize + 4;
        let channel = || Channel {
            line: DelayLine::new(max),
            lp: 0.0,
            delay: 1.0,
            target: 1.0,
        };
        let mut f = Self {
            sr: sample_rate,
            feedforward: false,
            sign: 1.0,
            freq: 220.0,
            feedback: 0.7,
            damping: 0.2,
            spread: 0.0,
            shape: 0,
            rate: 0.5,
            sync: false,
            division: 2,
            depth: 0.0,
            stereo: 0.0,
            env_amount: 0.0,
            sens: 1.0,
            mix: 1.0,
            output: 1.0,
            bpm: 120.0,
            follower: EnvelopeFollower::new(5.0, 150.0, Detect::Peak, sample_rate),
            env_attack: 5.0,
            env_release: 150.0,
            ch: [channel(), channel()],
            phase: 0.0,
            held: [0.0; 2],
            rng: RNG_SEED,
            countdown: 0,
            glide: 1.0 - (-1.0 / (0.01 * sample_rate)).exp(),
        };
        f.snap();
        f
    }

    fn lfo_hz(&self) -> f32 {
        if self.sync {
            self.bpm / 60.0 / DIVISION_BEATS[self.division]
        } else {
            self.rate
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
    fn lfo_at(&self, phase: f32, held: f32) -> f32 {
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
            _ => held,
        }
    }

    /// Delay in samples for channel `i` shifted by `semis` semitones.
    fn delay_for(&self, i: usize, semis: f32) -> f32 {
        let detune = if i == 0 { -0.5 } else { 0.5 } * self.spread / 100.0;
        let hz = self.freq * ((semis + detune) / 12.0).exp2();
        let max_hz = self.sr / 3.0;
        self.sr / hz.clamp(MIN_HZ, max_hz)
    }

    /// Jumps both channels' delays to the unmodulated tuning.
    fn snap(&mut self) {
        for i in 0..2 {
            let d = self.delay_for(i, 0.0);
            self.ch[i].delay = d;
            self.ch[i].target = d;
        }
    }

    /// Advances the LFO and envelope by one sub-block and sets the delay targets.
    fn modulate(&mut self, env: f32) {
        let inc = self.lfo_hz() / self.sr * SUB_BLOCK as f32;
        let before = self.phase;
        self.phase = (self.phase + inc).fract();
        let offset = self.stereo / 360.0;
        // Sample and hold picks new values when each channel's phase wraps.
        for i in 0..2 {
            let p0 = (before + offset * i as f32).fract();
            let p1 = (self.phase + offset * i as f32).fract();
            if p1 < p0 || inc >= 1.0 {
                self.held[i] = self.rand();
            }
        }
        let env_semis = (env * self.sens).min(1.0) * self.env_amount;
        for i in 0..2 {
            let p = (self.phase + offset * i as f32).fract();
            let semis = self.lfo_at(p, self.held[i]) * self.depth + env_semis;
            self.ch[i].target = self.delay_for(i, semis);
        }
    }

    #[inline]
    fn run(&mut self, i: usize, x: f32) -> f32 {
        let (g, sign, damp, glide) = (self.feedback, self.sign, self.damping, self.glide);
        let ff = self.feedforward;
        let c = &mut self.ch[i];
        c.delay += (c.target - c.delay) * glide;
        // Read before writing: `read_cubic(d - 1)` is the sample written `d` samples ago.
        let tap = c.line.read_cubic(c.delay - 1.0);
        c.lp = tap + (c.lp - tap) * damp;
        let echo = sign * g * c.lp;
        if ff {
            c.line.write(x);
            (x + echo) / (1.0 + g)
        } else {
            // Input scaled so a peak sits at unity in the loop; the makeup restores
            // roughly half the lost broadband level (in dB).
            let v = safety(x * (1.0 - g) + echo);
            c.line.write(v);
            v * ((1.0 + g) / (1.0 - g)).sqrt().sqrt()
        }
    }
}

/// Transparent below 1, then a soft shoulder that never exceeds 2: keeps resonant peaks and
/// modulated feedback from running away.
#[inline]
fn safety(y: f32) -> f32 {
    let a = y.abs();
    if a <= 1.0 {
        y
    } else {
        y.signum() * (1.0 + tanh_fast(a - 1.0))
    }
}

impl Effect for CombFilter {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        let idx = |n: usize| (value.round().max(0.0) as usize).min(n - 1);
        match id {
            "type" => self.feedforward = idx(TYPES.len()) == 1,
            "polarity" => {
                self.sign = if idx(POLARITIES.len()) == 1 {
                    -1.0
                } else {
                    1.0
                }
            }
            "freq" => self.freq = value.clamp(20.0, 5000.0),
            "feedback" => self.feedback = value.clamp(0.0, 0.98),
            "damping" => self.damping = value.clamp(0.0, 1.0) * 0.95,
            "spread" => self.spread = value.clamp(0.0, 100.0),
            "lfo_shape" => self.shape = idx(SHAPES.len()),
            "lfo_rate" => self.rate = value.clamp(0.01, 20.0),
            "lfo_sync" => self.sync = value >= 0.5,
            "lfo_div" => self.division = idx(DIVISIONS.len()),
            "lfo_depth" => self.depth = value.clamp(-24.0, 24.0),
            "lfo_phase" => self.stereo = value.clamp(0.0, 180.0),
            "env_amount" => self.env_amount = value.clamp(-24.0, 24.0),
            "env_attack" => self.env_attack = value.clamp(0.1, 500.0),
            "env_release" => self.env_release = value.clamp(5.0, 2000.0),
            "env_sens" => self.sens = db_to_gain(value.clamp(-24.0, 24.0)),
            "mix" => self.mix = value.clamp(0.0, 1.0),
            "output" => self.output = db_to_gain(value.clamp(-24.0, 6.0)),
            _ => return,
        }
        self.follower
            .set_times(self.env_attack, self.env_release, self.sr);
        if self.depth == 0.0 && self.env_amount == 0.0 {
            // Unmodulated: the delays glide to the new tuning right away.
            for i in 0..2 {
                self.ch[i].target = self.delay_for(i, 0.0);
            }
        }
    }

    fn set_tempo(&mut self, bpm: f32) {
        self.bpm = bpm.clamp(20.0, 999.0);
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
            c.line.clear();
            c.lp = 0.0;
        }
        self.follower.reset();
        self.phase = 0.0;
        self.held = [0.0; 2];
        self.rng = RNG_SEED;
        self.countdown = 0;
        self.snap();
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}

impl CombFilter {
    /// The block, with the envelope follower listening to `key` (a sidechain) when given,
    /// else to the input.
    fn run_block(&mut self, left: &mut [f32], right: &mut [f32], key: Option<(&[f32], &[f32])>) {
        let (mix, out) = (self.mix, self.output);
        let modulated = self.depth != 0.0 || self.env_amount != 0.0;
        for (i, (l, r)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
            let detect = match key {
                Some((kl, kr)) => kl[i].abs().max(kr[i].abs()),
                None => l.abs().max(r.abs()),
            };
            let env = self.follower.process(detect);
            if modulated {
                if self.countdown == 0 {
                    self.countdown = SUB_BLOCK;
                    self.modulate(env);
                }
                self.countdown -= 1;
            }
            let (dl, dr) = (*l, *r);
            let yl = safety(self.run(0, dl));
            let yr = safety(self.run(1, dr));
            *l = (dl + (yl - dl) * mix) * out;
            *r = (dr + (yr - dr) * mix) * out;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    /// Output/input energy ratio in dB for a sine, over the second half; checks the output
    /// stays finite and bounded.
    fn gain_db(f: &mut CombFilter, freq: f32, amp: f32) -> f32 {
        let n = 24_000;
        let x: Vec<f32> = (0..n)
            .map(|i| amp * (TAU * freq * i as f32 / SR).sin())
            .collect();
        let (mut l, mut r) = (x.clone(), x.clone());
        f.reset();
        f.process(&mut l, &mut r);
        assert!(l
            .iter()
            .chain(r.iter())
            .all(|v| v.is_finite() && v.abs() <= 2.0));
        let e = |v: &[f32]| v[n / 2..].iter().map(|s| s * s).sum::<f32>();
        10.0 * (e(&l) / e(&x)).log10()
    }

    #[test]
    fn peaks_sit_on_the_harmonics() {
        let mut f = CombFilter::new(SR);
        f.set_param("freq", 500.0);
        f.set_param("feedback", 0.9);
        f.set_param("damping", 0.0);
        f.reset();
        // Positive feedback: peaks at 500, 1000, 1500 Hz; dips halfway between.
        let peak = gain_db(&mut f, 1000.0, 0.3);
        let dip = gain_db(&mut f, 750.0, 0.3);
        assert!(peak > -1.0, "peak {peak}");
        assert!(peak > dip + 20.0, "peak {peak} dip {dip}");
        assert!(gain_db(&mut f, 1500.0, 0.3) > dip + 20.0);
        // Negative polarity: the peaks move to the odd half-harmonics.
        f.set_param("polarity", 1.0);
        let peak = gain_db(&mut f, 750.0, 0.3);
        let dip = gain_db(&mut f, 1000.0, 0.3);
        assert!(peak > dip + 20.0, "neg: peak {peak} dip {dip}");
        // Feedforward: unity on the harmonics, notches between.
        f.set_param("polarity", 0.0);
        f.set_param("type", 1.0);
        let peak = gain_db(&mut f, 1000.0, 0.3);
        let notch = gain_db(&mut f, 750.0, 0.3);
        assert!(
            peak.abs() < 1.0 && peak > notch + 20.0,
            "ff: {peak} {notch}"
        );
    }

    #[test]
    fn envelope_moves_the_comb() {
        let mut f = CombFilter::new(SR);
        f.set_param("freq", 200.0);
        f.set_param("feedback", 0.9);
        f.set_param("damping", 0.0);
        f.set_param("env_amount", 7.0);
        f.set_param("env_sens", 6.0);
        f.set_param("env_attack", 1.0);
        // 800 Hz sits on a harmonic of 200 Hz; a loud input retunes the comb to ~300 Hz.
        let quiet = gain_db(&mut f, 800.0, 0.01);
        let loud = gain_db(&mut f, 800.0, 0.8);
        assert!(quiet > loud + 10.0, "quiet {quiet} loud {loud}");
    }

    #[test]
    fn bounded_at_max_feedback_and_modulation() {
        let mut f = CombFilter::new(SR);
        f.set_param("feedback", 0.98);
        f.set_param("damping", 0.0);
        f.set_param("lfo_depth", 24.0);
        f.set_param("lfo_rate", 20.0);
        f.set_param("env_amount", 24.0);
        f.set_param("env_sens", 24.0);
        f.set_param("spread", 100.0);
        for shape in [0.0, 4.0] {
            f.set_param("lfo_shape", shape);
            for ty in [0.0, 1.0] {
                f.set_param("type", ty);
                for pol in [0.0, 1.0] {
                    f.set_param("polarity", pol);
                    for hz in [20.0, 5000.0] {
                        f.set_param("freq", hz);
                        gain_db(&mut f, hz, 1.0);
                        gain_db(&mut f, 333.0, 1.0);
                    }
                }
            }
        }
    }

    #[test]
    fn reset_clears_the_tail() {
        let mut f = CombFilter::new(SR);
        f.set_param("feedback", 0.98);
        f.set_param("damping", 0.0);
        f.set_param("freq", 50.0);
        let mut l: Vec<f32> = (0..4800)
            .map(|i| ((i * 7919) % 13) as f32 / 13.0 - 0.5)
            .collect();
        let mut r = l.clone();
        f.process(&mut l, &mut r);
        let (mut l, mut r) = (vec![0.0; 4800], vec![0.0; 4800]);
        f.process(&mut l, &mut r);
        assert!(l.iter().any(|v| v.abs() > 1e-3), "rings before the reset");
        f.reset();
        let (mut l, mut r) = (vec![0.0; 4800], vec![0.0; 4800]);
        f.process(&mut l, &mut r);
        assert!(l.iter().chain(&r).all(|v| *v == 0.0));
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
