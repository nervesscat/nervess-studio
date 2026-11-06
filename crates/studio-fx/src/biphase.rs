//! Dual phaser in the manner of the Mu-Tron Bi-Phase (1971): two six-stage phasers, A and B,
//! and two sweep generators. Phaser A always follows Sweep 1; Phaser B follows Sweep 2, or
//! Sweep 1 in step, or Sweep 1 in opposition (the classic stereo throb, one side's notches
//! rising while the other's fall). In Parallel the two phasers take the same input and feed
//! the left and right outputs; in Series A runs into B for a twelve-stage, deeply vocal sweep
//! on both sides; Stereo feeds the left input to A and the right to B. Each sweep is a sine
//! or a rounded square (the switch's choppy "step" sweep), each phaser has its own manual
//! (centre), depth and feedback.

use studio_device::{DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::{Allpass1, Lfo, LfoShape};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.biphase",
    name: "Bi-Phase",
    role: DeviceRole::Effect,
    category: "Modulation",
    description: "Bi-Phase-style dual six-stage phaser: two sweep generators (sine or square), \
                  B in step or in opposition with A, parallel stereo, twelve-stage series, or \
                  true stereo. Lush stereo throb to deep vocal swirl.",
    params: &[
        ParamInfo::choice("routing", "Routing", &["Parallel", "Series", "Stereo"], 0),
        ParamInfo::choice(
            "b_source",
            "B Follows",
            &["Sweep 2", "Sweep 1", "Sweep 1 Opp"],
            2,
        ),
        ParamInfo::new("rate1", "Rate", 0.02, 10.0, 0.3, Unit::Hz).group("Sweep 1"),
        ParamInfo::choice("shape1", "Shape", SHAPES, 0).group("Sweep 1"),
        ParamInfo::new("rate2", "Rate", 0.02, 10.0, 0.45, Unit::Hz).group("Sweep 2"),
        ParamInfo::choice("shape2", "Shape", SHAPES, 0).group("Sweep 2"),
        ParamInfo::new("manual_a", "Manual", 100.0, 3_000.0, 500.0, Unit::Hz).group("Phaser A"),
        ParamInfo::new("depth_a", "Depth", 0.0, 1.0, 0.7, Unit::Normal).group("Phaser A"),
        ParamInfo::new("feedback_a", "Feedback", 0.0, 0.9, 0.4, Unit::Normal).group("Phaser A"),
        ParamInfo::new("manual_b", "Manual", 100.0, 3_000.0, 500.0, Unit::Hz).group("Phaser B"),
        ParamInfo::new("depth_b", "Depth", 0.0, 1.0, 0.7, Unit::Normal).group("Phaser B"),
        ParamInfo::new("feedback_b", "Feedback", 0.0, 0.9, 0.4, Unit::Normal).group("Phaser B"),
        ParamInfo::new("mix", "Mix", 0.0, 1.0, 0.5, Unit::Normal),
    ],
};

const SHAPES: &[&str] = &["Sine", "Square"];

static PRESETS: &[Preset] = &[
    Preset {
        name: "Opposed Stereo Throb",
        tags: &["stereo", "classic", "70s", "keys"],
        params: &[],
    },
    Preset {
        name: "Twelve-Stage Series",
        tags: &["series", "deep", "vocal", "guitar"],
        params: &[
            ("routing", 1.0),
            ("b_source", 1.0),
            ("rate1", 0.15),
            ("feedback_a", 0.5),
            ("feedback_b", 0.3),
            ("depth_a", 0.9),
            ("depth_b", 0.9),
        ],
    },
    Preset {
        name: "Two Speeds",
        tags: &["complex", "evolving", "pad"],
        params: &[("b_source", 0.0), ("rate1", 0.2), ("rate2", 0.31)],
    },
    Preset {
        name: "Square Step Swirl",
        tags: &["square", "choppy", "rhythmic"],
        params: &[
            ("shape1", 1.0),
            ("rate1", 2.0),
            ("feedback_a", 0.6),
            ("feedback_b", 0.6),
        ],
    },
    Preset {
        name: "Slow Organ Wash",
        tags: &["organ", "slow", "wide"],
        params: &[
            ("rate1", 0.08),
            ("manual_a", 400.0),
            ("manual_b", 700.0),
            ("depth_a", 0.8),
            ("depth_b", 0.8),
            ("mix", 0.45),
        ],
    },
    Preset {
        name: "Fast Rotary-ish",
        tags: &["fast", "rotary", "keys"],
        params: &[
            ("rate1", 5.5),
            ("depth_a", 0.4),
            ("depth_b", 0.4),
            ("feedback_a", 0.2),
        ],
    },
    Preset {
        name: "True Stereo Mix Bus",
        tags: &["stereo", "subtle", "bus"],
        params: &[
            ("routing", 2.0),
            ("b_source", 1.0),
            ("rate1", 0.12),
            ("depth_a", 0.4),
            ("depth_b", 0.4),
            ("feedback_a", 0.1),
            ("feedback_b", 0.1),
            ("mix", 0.3),
        ],
    },
    Preset {
        name: "Resonant Series Jet",
        tags: &["series", "resonant", "jet", "extreme"],
        params: &[
            ("routing", 1.0),
            ("b_source", 2.0),
            ("rate1", 0.25),
            ("feedback_a", 0.85),
            ("feedback_b", 0.7),
            ("manual_a", 800.0),
            ("manual_b", 1_200.0),
        ],
    },
];

const STAGES: usize = 6;
/// Octaves swept either side of the manual setting at full depth.
const SWEEP_OCT: f32 = 2.0;
/// Coefficients are recomputed every this many samples.
const CONTROL_EVERY: usize = 16;

#[inline]
fn soft_limit(x: f32) -> f32 {
    let x = (x * 0.5).clamp(-3.0, 3.0);
    2.0 * x * (27.0 + x * x) / (27.0 + 9.0 * x * x)
}

/// A sweep generator: sine, or a square rounded enough not to click.
struct Sweep {
    lfo: Lfo,
    square: bool,
}

impl Sweep {
    fn new() -> Self {
        Self {
            lfo: Lfo::new(LfoShape::Sine),
            square: false,
        }
    }

    fn value_at(&self, offset: f32) -> f32 {
        let s = self.lfo.value_at(offset);
        if self.square {
            // tanh-like rounding of 4·sin: flat tops, quick but smooth edges.
            let x = (4.0 * s).clamp(-3.0, 3.0);
            x * (27.0 + x * x) / (27.0 + 9.0 * x * x)
        } else {
            s
        }
    }
}

struct Phaser {
    stages: [Allpass1; STAGES],
    last: f32,
    manual: f32,
    depth: f32,
    feedback: f32,
}

impl Phaser {
    fn new() -> Self {
        Self {
            stages: Default::default(),
            last: 0.0,
            manual: 500.0,
            depth: 0.7,
            feedback: 0.4,
        }
    }

    fn set_sweep(&mut self, m: f32, sr: f32) {
        let f = self.manual * (SWEEP_OCT * self.depth * m).exp2();
        let t = (std::f32::consts::PI * f.clamp(10.0, sr * 0.45) / sr).tan();
        let a = (t - 1.0) / (t + 1.0);
        for s in &mut self.stages {
            s.set_coef(a);
        }
    }

    /// The phase-shifted signal (the wet path, before mixing with dry).
    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let mut y = x + soft_limit(self.last * self.feedback);
        for s in &mut self.stages {
            y = s.process(y);
        }
        self.last = y;
        y
    }

    fn clear(&mut self) {
        self.stages.iter_mut().for_each(Allpass1::clear);
        self.last = 0.0;
    }
}

pub struct BiPhase {
    sr: f32,
    routing: usize,
    b_source: usize,
    mix: f32,
    sweep: [Sweep; 2],
    a: Phaser,
    b: Phaser,
    countdown: usize,
}

impl BiPhase {
    pub fn new(sample_rate: f32) -> Self {
        let mut p = Self {
            sr: sample_rate,
            routing: 0,
            b_source: 2,
            mix: 0.5,
            sweep: [Sweep::new(), Sweep::new()],
            a: Phaser::new(),
            b: Phaser::new(),
            countdown: 0,
        };
        p.sweep[0].lfo.set_rate(0.3, sample_rate);
        p.sweep[1].lfo.set_rate(0.45, sample_rate);
        p
    }

    /// Phaser B's sweep value, from its source.
    fn b_sweep(&self) -> f32 {
        match self.b_source {
            0 => self.sweep[1].value_at(0.0),
            1 => self.sweep[0].value_at(0.0),
            _ => -self.sweep[0].value_at(0.0),
        }
    }

    fn update_coefs(&mut self) {
        let ma = self.sweep[0].value_at(0.0);
        let mb = self.b_sweep();
        self.a.set_sweep(ma, self.sr);
        self.b.set_sweep(mb, self.sr);
    }
}

impl Effect for BiPhase {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "routing" => self.routing = value.round().clamp(0.0, 2.0) as usize,
            "b_source" => self.b_source = value.round().clamp(0.0, 2.0) as usize,
            "rate1" => self.sweep[0].lfo.set_rate(value.clamp(0.02, 10.0), self.sr),
            "shape1" => self.sweep[0].square = value >= 0.5,
            "rate2" => self.sweep[1].lfo.set_rate(value.clamp(0.02, 10.0), self.sr),
            "shape2" => self.sweep[1].square = value >= 0.5,
            "manual_a" => self.a.manual = value.clamp(100.0, 3_000.0),
            "depth_a" => self.a.depth = value.clamp(0.0, 1.0),
            "feedback_a" => self.a.feedback = value.clamp(0.0, 0.9),
            "manual_b" => self.b.manual = value.clamp(100.0, 3_000.0),
            "depth_b" => self.b.depth = value.clamp(0.0, 1.0),
            "feedback_b" => self.b.feedback = value.clamp(0.0, 0.9),
            "mix" => self.mix = value.clamp(0.0, 1.0),
            _ => {}
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let mix = self.mix;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            self.sweep[0].lfo.next();
            self.sweep[1].lfo.next();
            if self.countdown == 0 {
                self.update_coefs();
                self.countdown = CONTROL_EVERY;
            }
            self.countdown -= 1;
            let (dl, dr) = (*l, *r);
            let (wl, wr) = match self.routing {
                0 => {
                    let x = 0.5 * (dl + dr);
                    (self.a.process(x), self.b.process(x))
                }
                1 => {
                    let x = 0.5 * (dl + dr);
                    let y = self.b.process(self.a.process(x));
                    (y, y)
                }
                _ => (self.a.process(dl), self.b.process(dr)),
            };
            // Parallel and Series mix with the mono input, Stereo with each side's own.
            let (xl, xr) = if self.routing == 2 {
                (dl, dr)
            } else {
                let x = 0.5 * (dl + dr);
                (x, x)
            };
            *l = xl + (wl - xl) * mix;
            *r = xr + (wr - xr) * mix;
        }
    }

    fn reset(&mut self) {
        self.a.clear();
        self.b.clear();
        self.sweep[0].lfo.set_phase(0.0);
        self.sweep[1].lfo.set_phase(0.0);
        self.countdown = 0;
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn noise(n: usize) -> Vec<f32> {
        let mut s = 0x9E37_79B9u32;
        (0..n)
            .map(|_| {
                s ^= s << 13;
                s ^= s >> 17;
                s ^= s << 5;
                (s as f32 / u32::MAX as f32 - 0.5) * 0.6
            })
            .collect()
    }

    #[test]
    fn b_follows_its_source() {
        let mut p = BiPhase::new(SR);
        let (mut l, mut r) = (vec![0.0; 3_000], vec![0.0; 3_000]);
        p.process(&mut l, &mut r);
        let a = p.sweep[0].value_at(0.0);
        assert!(a.abs() > 0.1);
        p.set_param("b_source", 2.0);
        assert!((p.b_sweep() + a).abs() < 1e-6, "opposite");
        p.set_param("b_source", 1.0);
        assert!((p.b_sweep() - a).abs() < 1e-6, "in step");
        p.set_param("b_source", 0.0);
        assert!(
            (p.b_sweep() - p.sweep[1].value_at(0.0)).abs() < 1e-6,
            "own sweep"
        );
    }

    #[test]
    fn parallel_is_stereo_series_is_mono_and_in_step_parallel_is_mono() {
        let run = |params: &[(&str, f32)]| {
            let mut p = BiPhase::new(SR);
            for (id, v) in params {
                p.set_param(id, *v);
            }
            let mut l = noise(24_000);
            let mut r = l.clone();
            p.process(&mut l, &mut r);
            let side = l.iter().zip(&r).map(|(a, b)| (a - b).powi(2)).sum::<f32>() / 24e3;
            let rms = (l.iter().map(|x| x * x).sum::<f32>() / 24e3).sqrt();
            (side, rms)
        };
        let (side, rms) = run(&[]);
        assert!(side > 1e-3 && rms > 0.05, "opposed parallel {side} {rms}");
        let (side, _) = run(&[("routing", 1.0)]);
        assert!(side < 1e-10, "series {side}");
        let (side, _) = run(&[("b_source", 1.0)]);
        assert!(side < 1e-10, "in-step parallel {side}");
    }

    #[test]
    fn series_doubles_the_stages_and_moves_the_notches() {
        // Six equal first-order stages at 500 Hz cancel the dry signal where each stage turns
        // 30, 90 or 150 degrees; twelve where each turns 15, 45, 75... degrees. So 500 Hz is a
        // notch in Parallel but sums in phase in Series, and 207 Hz (45 degrees per stage)
        // the other way round.
        let level = |routing: f32, hz: f32| {
            let mut p = BiPhase::new(SR);
            for (id, v) in [
                ("routing", routing),
                ("b_source", 1.0),
                ("depth_a", 0.0),
                ("depth_b", 0.0),
                ("feedback_a", 0.0),
                ("feedback_b", 0.0),
            ] {
                p.set_param(id, v);
            }
            p.reset();
            let mut l: Vec<f32> = (0..9_600)
                .map(|i| (i as f32 * hz * studio_dsp::TAU / SR).sin() * 0.5)
                .collect();
            let mut r = l.clone();
            p.process(&mut l, &mut r);
            (l[4_800..].iter().map(|x| x * x).sum::<f32>() / 4_800.0).sqrt() / 0.3536
        };
        let notch_207 = 500.0 * (22.5f32).to_radians().tan();
        assert!(
            level(0.0, 500.0) < 0.05,
            "parallel at 500: {}",
            level(0.0, 500.0)
        );
        assert!(
            level(1.0, 500.0) > 0.95,
            "series at 500: {}",
            level(1.0, 500.0)
        );
        assert!(
            level(1.0, notch_207) < 0.05,
            "series at 207: {}",
            level(1.0, notch_207)
        );
        assert!(
            level(0.0, notch_207) > 0.3,
            "parallel at 207: {}",
            level(0.0, notch_207)
        );
    }

    #[test]
    fn presets_in_range_bounded_and_tail_ends() {
        for p in PRESETS {
            let mut fx = BiPhase::new(SR);
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|i| i.id == *id).expect(id);
                assert!(*v >= info.min && *v <= info.max, "{} {id}", p.name);
                fx.set_param(id, *v);
            }
            let mut l = noise(24_000);
            let mut r = l.clone();
            fx.process(&mut l, &mut r);
            assert!(
                l.iter().chain(&r).all(|x| x.is_finite() && x.abs() < 2.5),
                "{}",
                p.name
            );
            let (mut l, mut r) = (vec![0.0; 9_600], vec![0.0; 9_600]);
            fx.process(&mut l, &mut r);
            let tail = l[7_200..]
                .iter()
                .chain(&r[7_200..])
                .fold(0f32, |m, x| m.max(x.abs()));
            assert!(tail < 1e-4, "{} tail {tail}", p.name);
        }
    }
}
