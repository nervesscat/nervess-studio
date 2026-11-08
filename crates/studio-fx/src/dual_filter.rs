//! Dual filter: two resonant state-variable filters (low/high/band pass, notch, peak; 12 or
//! 24 dB) routed in series, in parallel with a balance, split left/right or split mid/side.
//! One LFO (free or tempo-synced, locked to the song position) and one envelope follower move
//! each filter's cutoff by its own amount, so the two can sweep together, against each other
//! or one at a time: band-pass from a low and a high pass, a sweeping formant pair, a stereo
//! filter that moves left and right apart.

use studio_device::{db_to_gain, DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::follower::{Detect, EnvelopeFollower};
use studio_dsp::saturate::tanh_fast;
use studio_dsp::{Smoother, Svf, TAU};

const ROUTINGS: &[&str] = &["Serial", "Parallel", "Split L/R", "Split M/S"];
const MODES: &[&str] = &["Low Pass", "High Pass", "Band Pass", "Notch", "Peak"];
const SLOPES: &[&str] = &["12 dB", "24 dB"];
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
const RNG_SEED: u32 = 0x9E37_79B9;

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.dual_filter",
    name: "Dual Filter",
    role: DeviceRole::Effect,
    category: "Filter",
    description: "Two resonant multimode filters in series, in parallel, split left/right or mid/side, each with its own LFO and envelope amounts.",
    params: &[
        ParamInfo::choice("routing", "Routing", ROUTINGS, 0).group("Routing"),
        ParamInfo::new("balance", "Balance", -1.0, 1.0, 0.0, Unit::Generic).group("Routing"),
        ParamInfo::choice("a_mode", "Mode", MODES, 0).group("Filter A"),
        ParamInfo::choice("a_slope", "Slope", SLOPES, 0).group("Filter A"),
        ParamInfo::new("a_cutoff", "Cutoff", 20.0, 20_000.0, 20_000.0, Unit::Hz).group("Filter A"),
        ParamInfo::new("a_resonance", "Resonance", 0.0, 1.0, 0.2, Unit::Normal).group("Filter A"),
        ParamInfo::choice("b_mode", "Mode", MODES, 1).group("Filter B"),
        ParamInfo::choice("b_slope", "Slope", SLOPES, 0).group("Filter B"),
        ParamInfo::new("b_cutoff", "Cutoff", 20.0, 20_000.0, 20.0, Unit::Hz).group("Filter B"),
        ParamInfo::new("b_resonance", "Resonance", 0.0, 1.0, 0.2, Unit::Normal).group("Filter B"),
        ParamInfo::choice("lfo_shape", "Shape", SHAPES, 0).group("LFO"),
        ParamInfo::new("lfo_rate", "Rate", 0.01, 20.0, 1.0, Unit::Hz).group("LFO"),
        ParamInfo::new("lfo_sync", "Sync", 0.0, 1.0, 0.0, Unit::Toggle).group("LFO"),
        ParamInfo::choice("lfo_div", "Division", DIVISIONS, 2).group("LFO"),
        ParamInfo::new("lfo_phase", "Stereo Phase", 0.0, 180.0, 0.0, Unit::Generic).group("LFO"),
        ParamInfo::new("lfo_a", "To A (oct)", -4.0, 4.0, 0.0, Unit::Generic).group("LFO"),
        ParamInfo::new("lfo_b", "To B (oct)", -4.0, 4.0, 0.0, Unit::Generic).group("LFO"),
        ParamInfo::new("env_attack", "Attack", 0.1, 500.0, 5.0, Unit::Ms).group("Envelope"),
        ParamInfo::new("env_release", "Release", 5.0, 2000.0, 150.0, Unit::Ms).group("Envelope"),
        ParamInfo::new("env_sens", "Sensitivity", -24.0, 24.0, 0.0, Unit::Db).group("Envelope"),
        ParamInfo::new("env_a", "To A (oct)", -4.0, 4.0, 0.0, Unit::Generic).group("Envelope"),
        ParamInfo::new("env_b", "To B (oct)", -4.0, 4.0, 0.0, Unit::Generic).group("Envelope"),
        ParamInfo::new("mix", "Mix", 0.0, 1.0, 1.0, Unit::Normal).group("Output"),
        ParamInfo::new("output", "Output", -24.0, 12.0, 0.0, Unit::Db).group("Output"),
    ],
};

static PRESETS: &[Preset] = &[
    Preset {
        name: "Band Window",
        tags: &["band pass", "telephone", "serial", "mid-range"],
        params: &[
            ("routing", 0.0),
            ("a_mode", 0.0),
            ("a_slope", 1.0),
            ("a_cutoff", 3000.0),
            ("b_mode", 1.0),
            ("b_slope", 1.0),
            ("b_cutoff", 400.0),
        ],
    },
    Preset {
        name: "Breathing Window",
        tags: &["sweep", "serial", "lfo", "pad"],
        params: &[
            ("routing", 0.0),
            ("a_cutoff", 2500.0),
            ("a_resonance", 0.4),
            ("b_cutoff", 300.0),
            ("b_resonance", 0.4),
            ("lfo_shape", 1.0),
            ("lfo_rate", 0.1),
            ("lfo_a", 1.5),
            ("lfo_b", 1.5),
        ],
    },
    Preset {
        name: "Formant Pair",
        tags: &["vocal", "formant", "parallel", "band pass"],
        params: &[
            ("routing", 1.0),
            ("a_mode", 2.0),
            ("a_cutoff", 700.0),
            ("a_resonance", 0.75),
            ("b_mode", 2.0),
            ("b_cutoff", 1200.0),
            ("b_resonance", 0.75),
            ("lfo_rate", 0.4),
            ("lfo_a", 0.6),
            ("lfo_b", 1.0),
            ("output", 4.0),
        ],
    },
    Preset {
        name: "Stereo Scissors",
        tags: &["stereo", "split", "sync", "wide"],
        params: &[
            ("routing", 2.0),
            ("a_mode", 0.0),
            ("a_cutoff", 1200.0),
            ("a_resonance", 0.5),
            ("b_mode", 0.0),
            ("b_cutoff", 1200.0),
            ("b_resonance", 0.5),
            ("lfo_sync", 1.0),
            ("lfo_div", 2.0),
            ("lfo_a", 2.0),
            ("lfo_b", -2.0),
        ],
    },
    Preset {
        name: "Clean Sides",
        tags: &["mid/side", "mastering", "stereo", "subtle"],
        params: &[
            ("routing", 3.0),
            ("a_mode", 0.0),
            ("a_cutoff", 20_000.0),
            ("a_resonance", 0.0),
            ("b_mode", 1.0),
            ("b_cutoff", 200.0),
            ("b_resonance", 0.0),
        ],
    },
    Preset {
        name: "Envelope Twins",
        tags: &["envelope", "funk", "auto-wah", "parallel"],
        params: &[
            ("routing", 1.0),
            ("a_mode", 0.0),
            ("a_cutoff", 300.0),
            ("a_resonance", 0.6),
            ("b_mode", 2.0),
            ("b_cutoff", 900.0),
            ("b_resonance", 0.6),
            ("env_sens", 9.0),
            ("env_a", 3.0),
            ("env_b", 2.0),
            ("env_release", 180.0),
        ],
    },
    Preset {
        name: "Opposing Sweep",
        tags: &["sweep", "parallel", "dj", "lfo"],
        params: &[
            ("routing", 1.0),
            ("a_mode", 0.0),
            ("a_slope", 1.0),
            ("a_cutoff", 800.0),
            ("a_resonance", 0.45),
            ("b_mode", 1.0),
            ("b_slope", 1.0),
            ("b_cutoff", 800.0),
            ("b_resonance", 0.45),
            ("lfo_rate", 0.15),
            ("lfo_a", 2.5),
            ("lfo_b", 2.5),
        ],
    },
    Preset {
        name: "Notch and Peak",
        tags: &["notch", "peak", "serial", "phasey"],
        params: &[
            ("routing", 0.0),
            ("a_mode", 3.0),
            ("a_cutoff", 900.0),
            ("a_resonance", 0.3),
            ("b_mode", 4.0),
            ("b_cutoff", 2500.0),
            ("b_resonance", 0.5),
            ("lfo_rate", 0.25),
            ("lfo_phase", 90.0),
            ("lfo_a", 1.5),
            ("lfo_b", -1.0),
        ],
    },
];

/// One filter's settings.
#[derive(Clone, Copy)]
struct Shape {
    mode: usize,
    steep: bool,
    cutoff: f32,
    resonance: f32,
    lfo: f32,
    env: f32,
}

/// One filter on one channel: a cascade of two SVFs (the second only for 24 dB low/high
/// pass) and its smoothed modulation in octaves.
#[derive(Clone, Default)]
struct Stage {
    a: Svf,
    b: Svf,
    oct: f32,
}

impl Stage {
    fn tune(&mut self, s: &Shape, sr: f32) {
        let hz = s.cutoff * self.oct.exp2();
        if s.steep && s.mode <= 1 {
            self.a.set(hz, 0.0, sr);
            self.b.set(hz, s.resonance, sr);
        } else {
            self.a.set(hz, s.resonance, sr);
        }
    }

    #[inline]
    fn run(&mut self, s: &Shape, x: f32) -> f32 {
        let o = self.a.process(x);
        match s.mode {
            0 if s.steep => self.b.process(o.low).low,
            1 if s.steep => self.b.process(o.high).high,
            0 => o.low,
            1 => o.high,
            // Normalised so the peak sits at unity whatever the resonance.
            2 => o.band * (2.0 - 1.98 * s.resonance),
            3 => o.low + o.high,
            _ => o.low - o.high,
        }
    }

    fn reset(&mut self) {
        self.a.reset();
        self.b.reset();
        self.oct = 0.0;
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

pub struct DualFilter {
    sr: f32,
    routing: usize,
    balance: f32,
    shapes: [Shape; 2],
    /// `stages[filter][channel]`.
    stages: [[Stage; 2]; 2],
    lfo_shape: usize,
    rate: f32,
    sync: bool,
    division: usize,
    stereo: f32,
    sens: f32,
    env_attack: f32,
    env_release: f32,
    mix: f32,
    /// Output gain, glided so automating it does not zipper.
    output: Smoother,
    bpm: f32,
    follower: EnvelopeFollower,
    phase: f32,
    held: [f32; 2],
    rng: u32,
    countdown: usize,
    smooth: f32,
}

impl DualFilter {
    pub fn new(sample_rate: f32) -> Self {
        let shape = |mode, cutoff| Shape {
            mode,
            steep: false,
            cutoff,
            resonance: 0.2,
            lfo: 0.0,
            env: 0.0,
        };
        let mut f = Self {
            sr: sample_rate,
            routing: 0,
            balance: 0.0,
            shapes: [shape(0, 20_000.0), shape(1, 20.0)],
            stages: Default::default(),
            lfo_shape: 0,
            rate: 1.0,
            sync: false,
            division: 2,
            stereo: 0.0,
            sens: 1.0,
            env_attack: 5.0,
            env_release: 150.0,
            mix: 1.0,
            output: Smoother::new(1.0, 10.0, sample_rate),
            bpm: 120.0,
            follower: EnvelopeFollower::new(5.0, 150.0, Detect::Peak, sample_rate),
            phase: 0.0,
            held: [0.0; 2],
            rng: RNG_SEED,
            countdown: 0,
            smooth: (-(SUB_BLOCK as f32) / (0.003 * sample_rate)).exp(),
        };
        f.retune();
        f
    }

    fn modulated(&self) -> bool {
        self.shapes.iter().any(|s| s.lfo != 0.0 || s.env != 0.0)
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

    fn lfo_at(&self, phase: f32, held: f32) -> f32 {
        match self.lfo_shape {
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

    fn retune(&mut self) {
        for (stages, shape) in self.stages.iter_mut().zip(&self.shapes) {
            for st in stages {
                st.tune(shape, self.sr);
            }
        }
    }

    fn modulate(&mut self, env: f32) {
        let inc = self.lfo_hz() / self.sr * SUB_BLOCK as f32;
        let before = self.phase;
        self.phase = (self.phase + inc).fract();
        let offset = self.stereo / 360.0;
        for i in 0..2 {
            let p0 = (before + offset * i as f32).fract();
            let p1 = (self.phase + offset * i as f32).fract();
            if p1 < p0 || inc >= 1.0 {
                self.held[i] = self.rand();
            }
        }
        let env = (env * self.sens).min(1.0);
        for i in 0..2 {
            let p = (self.phase + offset * i as f32).fract();
            let lfo = self.lfo_at(p, self.held[i]);
            for f in 0..2 {
                let s = &self.shapes[f];
                let target = lfo * s.lfo + env * s.env;
                let st = &mut self.stages[f][i];
                st.oct = target + (st.oct - target) * self.smooth;
            }
        }
        self.retune();
    }
}

impl Effect for DualFilter {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        let idx = |n: usize| (value.round().max(0.0) as usize).min(n - 1);
        let (which, rest) = match id.split_at_checked(2) {
            Some(("a_", rest)) => (Some(0), rest),
            Some(("b_", rest)) => (Some(1), rest),
            _ => (None, id),
        };
        if let Some(f) = which {
            let s = &mut self.shapes[f];
            match rest {
                "mode" => s.mode = idx(MODES.len()),
                "slope" => s.steep = value >= 0.5,
                "cutoff" => s.cutoff = value.clamp(20.0, 20_000.0),
                "resonance" => s.resonance = value.clamp(0.0, 1.0),
                _ => return,
            }
        } else {
            match id {
                "routing" => self.routing = idx(ROUTINGS.len()),
                "balance" => self.balance = value.clamp(-1.0, 1.0),
                "lfo_shape" => self.lfo_shape = idx(SHAPES.len()),
                "lfo_rate" => self.rate = value.clamp(0.01, 20.0),
                "lfo_sync" => self.sync = value >= 0.5,
                "lfo_div" => self.division = idx(DIVISIONS.len()),
                "lfo_phase" => self.stereo = value.clamp(0.0, 180.0),
                "lfo_a" => self.shapes[0].lfo = value.clamp(-4.0, 4.0),
                "lfo_b" => self.shapes[1].lfo = value.clamp(-4.0, 4.0),
                "env_a" => self.shapes[0].env = value.clamp(-4.0, 4.0),
                "env_b" => self.shapes[1].env = value.clamp(-4.0, 4.0),
                "env_attack" => self.env_attack = value.clamp(0.1, 500.0),
                "env_release" => self.env_release = value.clamp(5.0, 2000.0),
                "env_sens" => self.sens = db_to_gain(value.clamp(-24.0, 24.0)),
                "mix" => self.mix = value.clamp(0.0, 1.0),
                "output" => self.output.target = db_to_gain(value.clamp(-24.0, 12.0)),
                _ => return,
            }
        }
        self.follower
            .set_times(self.env_attack, self.env_release, self.sr);
        for (stages, s) in self.stages.iter_mut().zip(&self.shapes) {
            if s.lfo == 0.0 && s.env == 0.0 {
                stages.iter_mut().for_each(|st| st.oct = 0.0);
            }
        }
        self.retune();
    }

    fn set_tempo(&mut self, bpm: f32) {
        self.bpm = bpm.clamp(20.0, 999.0);
    }

    fn set_position(&mut self, beats: f64) {
        if self.sync {
            let cycles = beats / DIVISION_BEATS[self.division] as f64;
            self.phase = cycles.rem_euclid(1.0) as f32;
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
        self.stages.iter_mut().flatten().for_each(|st| st.reset());
        self.follower.reset();
        self.phase = 0.0;
        self.held = [0.0; 2];
        self.rng = RNG_SEED;
        self.countdown = 0;
        self.output.snap();
        self.retune();
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}

impl DualFilter {
    /// The block, with the envelope follower listening to `key` (a sidechain) when given,
    /// else to the input.
    fn run_block(&mut self, left: &mut [f32], right: &mut [f32], key: Option<(&[f32], &[f32])>) {
        let modulated = self.modulated();
        let [sa, sb] = self.shapes;
        // Parallel balance: equal-gain crossfade, both at unity in the middle.
        let ga = (1.0 - self.balance).min(1.0);
        let gb = (1.0 + self.balance).min(1.0);
        // Pull the input down as resonance rises so the peaks do not explode.
        let pad = 1.0 - 0.4 * sa.resonance.max(sb.resonance);
        let mix = self.mix;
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
            let (x0, x1) = (*l * pad, *r * pad);
            let [a, b] = &mut self.stages;
            let (y0, y1) = match self.routing {
                0 => (
                    b[0].run(&sb, a[0].run(&sa, x0)),
                    b[1].run(&sb, a[1].run(&sa, x1)),
                ),
                1 => (
                    0.5 * (ga * a[0].run(&sa, x0) + gb * b[0].run(&sb, x0)),
                    0.5 * (ga * a[1].run(&sa, x1) + gb * b[1].run(&sb, x1)),
                ),
                2 => (a[0].run(&sa, x0), b[1].run(&sb, x1)),
                _ => {
                    let m = a[0].run(&sa, 0.5 * (x0 + x1));
                    let s = b[1].run(&sb, 0.5 * (x0 - x1));
                    (m + s, m - s)
                }
            };
            let out = self.output.next();
            let (wl, wr) = (safety(y0 * out), safety(y1 * out));
            let (dl, dr) = (*l * out, *r * out);
            *l = dl + (wl - dl) * mix;
            *r = dr + (wr - dr) * mix;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    /// Output/input energy in dB for a sine on (left, right), over the second half.
    fn gain_db(f: &mut DualFilter, freq: f32, amp: f32) -> (f32, f32) {
        let n = 19_200;
        let x: Vec<f32> = (0..n)
            .map(|i| amp * (TAU * freq * i as f32 / SR).sin())
            .collect();
        let (mut l, mut r) = (x.clone(), x.clone());
        f.reset();
        f.process(&mut l, &mut r);
        let worst = l.iter().chain(r.iter()).fold(0f32, |m, v| {
            if v.is_finite() {
                m.max(v.abs())
            } else {
                f32::NAN
            }
        });
        assert!(worst <= 2.001, "peak {worst}");
        let e = |v: &[f32]| v[n / 2..].iter().map(|s| s * s).sum::<f32>();
        let db = |v: &[f32]| 10.0 * (e(v) / e(&x)).log10();
        (db(&l), db(&r))
    }

    fn zero_res(f: &mut DualFilter) {
        f.set_param("a_resonance", 0.0);
        f.set_param("b_resonance", 0.0);
    }

    #[test]
    fn serial_low_and_high_pass_make_a_band() {
        let mut f = DualFilter::new(SR);
        zero_res(&mut f);
        f.set_param("a_cutoff", 2000.0);
        f.set_param("b_cutoff", 200.0);
        f.set_param("a_slope", 1.0);
        f.set_param("b_slope", 1.0);
        let pass = gain_db(&mut f, 630.0, 0.5).0;
        assert!(pass > -5.0, "{pass}");
        assert!(gain_db(&mut f, 30.0, 0.5).0 < -30.0);
        assert!(gain_db(&mut f, 12_000.0, 0.5).0 < -30.0);
    }

    #[test]
    fn parallel_balance_and_splits() {
        let mut f = DualFilter::new(SR);
        zero_res(&mut f);
        f.set_param("routing", 1.0);
        f.set_param("a_cutoff", 300.0);
        f.set_param("b_cutoff", 3000.0);
        // Balance fully to B: the low pass is gone, only the high pass is heard.
        f.set_param("balance", 1.0);
        assert!(gain_db(&mut f, 100.0, 0.5).0 < -20.0);
        f.set_param("balance", -1.0);
        assert!(gain_db(&mut f, 100.0, 0.5).0 > -8.0);

        // Split L/R: left through the low pass, right through the high pass.
        f.set_param("routing", 2.0);
        let (l, r) = gain_db(&mut f, 100.0, 0.5);
        assert!(l > -1.0 && r < -30.0, "{l} {r}");
        let (l, r) = gain_db(&mut f, 10_000.0, 0.5);
        assert!(l < -20.0 && r > -1.0, "{l} {r}");

        // Split M/S: a mono signal is all mid, so filter B (on the side) does nothing.
        f.set_param("routing", 3.0);
        f.set_param("a_cutoff", 20_000.0);
        let (l, r) = gain_db(&mut f, 100.0, 0.5);
        assert!(l.abs() < 0.5 && r.abs() < 0.5, "{l} {r}");
    }

    #[test]
    fn modulation_amounts_are_per_filter() {
        let mut f = DualFilter::new(SR);
        zero_res(&mut f);
        f.set_param("routing", 2.0);
        f.set_param("a_cutoff", 200.0);
        f.set_param("b_mode", 0.0);
        f.set_param("b_cutoff", 200.0);
        f.set_param("env_sens", 6.0);
        f.set_param("env_a", 4.0);
        // Loud: the envelope opens A (left) but not B (right).
        let (l, r) = gain_db(&mut f, 2000.0, 0.8);
        assert!(l > r + 15.0, "{l} {r}");

        f.set_param("lfo_sync", 1.0);
        f.set_param("lfo_div", 2.0);
        f.set_position(3.5);
        assert!((f.phase - 0.5).abs() < 1e-6);
        // Extremes stay bounded in every routing.
        for id in ["a_resonance", "b_resonance"] {
            f.set_param(id, 1.0);
        }
        f.set_param("lfo_a", 4.0);
        f.set_param("lfo_b", -4.0);
        f.set_param("lfo_shape", 4.0);
        f.set_param("lfo_sync", 0.0);
        f.set_param("lfo_rate", 20.0);
        f.set_param("output", 12.0);
        for routing in 0..4 {
            f.set_param("routing", routing as f32);
            for mode in 0..5 {
                f.set_param("a_mode", mode as f32);
                f.set_param("b_mode", (4 - mode) as f32);
                gain_db(&mut f, 300.0, 1.0);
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
