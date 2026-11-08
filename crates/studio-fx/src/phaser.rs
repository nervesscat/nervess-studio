//! Phaser: a chain of first-order allpass stages swept by an LFO and mixed with the dry
//! signal, so notches move through the spectrum. 4 stages is the MXR Phase 90 / Small Stone,
//! 8 and 12 get deeper and more vocal; Vibe staggers the stages and bends the sweep like the
//! lamp and photocells of a Uni-Vibe.

use studio_device::{DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::{Allpass1, Lfo, LfoShape};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.phaser",
    name: "Phaser",
    role: DeviceRole::Effect,
    category: "Modulation",
    description: "Analog-style phaser with 4, 8 or 12 allpass stages: swirling Phase 90 and \
                  Small Stone sweeps, deep resonant whooshes, Uni-Vibe throb, tempo sync.",
    params: &[
        ParamInfo::choice("stages", "Stages", &["4", "8", "12"], 0),
        ParamInfo::choice("style", "Style", &["Classic", "Vibe"], 0),
        ParamInfo::new("centre", "Centre", 100.0, 4_000.0, 700.0, Unit::Hz),
        ParamInfo::new("depth", "Depth", 0.0, 1.0, 0.7, Unit::Normal),
        ParamInfo::new("feedback", "Feedback", -0.95, 0.95, 0.4, Unit::Normal),
        ParamInfo::new("rate", "Rate", 0.02, 10.0, 0.4, Unit::Hz).group("LFO"),
        ParamInfo::choice("shape", "Shape", &["Sine", "Triangle"], 0).group("LFO"),
        ParamInfo::new("sync", "Sync", 0.0, 1.0, 0.0, Unit::Toggle).group("LFO"),
        ParamInfo::choice("division", "Division", DIVISIONS, 3).group("LFO"),
        ParamInfo::new("stereo", "Stereo Phase", 0.0, 1.0, 0.25, Unit::Normal).group("LFO"),
        ParamInfo::new("mix", "Mix", 0.0, 1.0, 0.5, Unit::Normal),
    ],
};

const DIVISIONS: &[&str] = &["4 bars", "2 bars", "1 bar", "1/2", "1/4", "1/8", "1/16"];
const DIVISION_BEATS: [f32; 7] = [16.0, 8.0, 4.0, 2.0, 1.0, 0.5, 0.25];

static PRESETS: &[Preset] = &[
    Preset {
        name: "Phase 90",
        tags: &["mxr", "guitar", "classic", "70s"],
        params: &[
            ("stages", 0.0),
            ("feedback", 0.15),
            ("rate", 0.5),
            ("depth", 0.75),
            ("centre", 600.0),
        ],
    },
    Preset {
        name: "Small Stone Color",
        tags: &["small stone", "resonant", "synth", "70s"],
        params: &[
            ("stages", 0.0),
            ("feedback", 0.75),
            ("rate", 0.3),
            ("depth", 0.8),
            ("centre", 900.0),
        ],
    },
    Preset {
        name: "Deep Eight",
        tags: &["deep", "pad", "sweep"],
        params: &[
            ("stages", 1.0),
            ("feedback", 0.6),
            ("rate", 0.12),
            ("depth", 0.9),
        ],
    },
    Preset {
        name: "Twelve-Stage Whoosh",
        tags: &["whoosh", "extreme", "jet", "pad"],
        params: &[
            ("stages", 2.0),
            ("feedback", 0.85),
            ("rate", 0.07),
            ("depth", 1.0),
            ("centre", 1_000.0),
        ],
    },
    Preset {
        name: "Uni-Vibe",
        tags: &["vibe", "guitar", "throb", "60s"],
        params: &[
            ("style", 1.0),
            ("stages", 0.0),
            ("feedback", 0.0),
            ("rate", 4.5),
            ("depth", 0.6),
            ("centre", 500.0),
            ("stereo", 0.0),
        ],
    },
    Preset {
        name: "Slow Vibe Chorus",
        tags: &["vibe", "chorus", "keys"],
        params: &[
            ("style", 1.0),
            ("rate", 1.2),
            ("depth", 0.7),
            ("stereo", 0.5),
            ("feedback", -0.2),
        ],
    },
    Preset {
        name: "Synced Swirl",
        tags: &["sync", "edm", "rhythmic"],
        params: &[
            ("stages", 1.0),
            ("sync", 1.0),
            ("division", 4.0),
            ("feedback", 0.5),
            ("depth", 0.8),
        ],
    },
    Preset {
        name: "Negative Space",
        tags: &["negative", "hollow", "wide"],
        params: &[
            ("stages", 1.0),
            ("feedback", -0.7),
            ("rate", 0.2),
            ("stereo", 1.0),
            ("centre", 1_500.0),
        ],
    },
    Preset {
        name: "Subtle Keys",
        tags: &["subtle", "keys", "rhodes"],
        params: &[
            ("stages", 0.0),
            ("feedback", 0.1),
            ("rate", 0.35),
            ("mix", 0.35),
        ],
    },
];

const MAX_STAGES: usize = 12;
/// Octaves swept either side of the centre at full depth.
const SWEEP_OCT: f32 = 2.0;
/// Uni-Vibe-like stage spread: each stage's break frequency as a ratio of the swept centre.
const VIBE_SPREAD: [f32; MAX_STAGES] =
    [0.35, 1.0, 2.6, 6.0, 0.5, 1.4, 3.3, 7.5, 0.7, 1.8, 4.2, 9.0];
/// Coefficients are recomputed every this many samples (they glide slowly).
const CONTROL_EVERY: usize = 16;

/// Keeps a howling feedback loop near ±2 with a smooth knee instead of a hard clip.
#[inline]
fn soft_limit(x: f32) -> f32 {
    let x = (x * 0.5).clamp(-3.0, 3.0);
    2.0 * x * (27.0 + x * x) / (27.0 + 9.0 * x * x)
}

struct Channel {
    stages: [Allpass1; MAX_STAGES],
    last: f32,
}

impl Channel {
    fn new() -> Self {
        Self {
            stages: Default::default(),
            last: 0.0,
        }
    }
}

pub struct Phaser {
    sr: f32,
    stages: usize,
    vibe: bool,
    centre: f32,
    depth: f32,
    feedback: f32,
    rate: f32,
    sync: bool,
    division: usize,
    bpm: f32,
    stereo: f32,
    mix: f32,
    lfo: Lfo,
    countdown: usize,
    ch: [Channel; 2],
}

impl Phaser {
    pub fn new(sample_rate: f32) -> Self {
        let mut p = Self {
            sr: sample_rate,
            stages: 4,
            vibe: false,
            centre: 700.0,
            depth: 0.7,
            feedback: 0.4,
            rate: 0.4,
            sync: false,
            division: 3,
            bpm: 120.0,
            stereo: 0.25,
            mix: 0.5,
            lfo: Lfo::new(LfoShape::Sine),
            countdown: 0,
            ch: [Channel::new(), Channel::new()],
        };
        p.update_rate();
        p
    }

    fn update_rate(&mut self) {
        let hz = if self.sync {
            self.bpm / 60.0 / DIVISION_BEATS[self.division]
        } else {
            self.rate
        };
        self.lfo.set_rate(hz, self.sr);
    }

    /// Sets every stage's break frequency from the LFO.
    fn update_coefs(&mut self) {
        let offsets = [0.0, self.stereo * 0.5];
        for (c, off) in self.ch.iter_mut().zip(offsets) {
            let mut m = self.lfo.value_at(off);
            if self.vibe {
                // The lamp lights fast and fades slowly, and the cells respond unevenly.
                m = 2.0 * (0.5 + 0.5 * m).powf(2.2) - 1.0;
            }
            let f = self.centre * (SWEEP_OCT * self.depth * m).exp2();
            if self.vibe {
                for (s, ratio) in c.stages.iter_mut().zip(VIBE_SPREAD).take(self.stages) {
                    s.set(f * ratio, self.sr);
                }
            } else {
                let t = (std::f32::consts::PI * f.clamp(1.0, self.sr * 0.49) / self.sr).tan();
                let a = (t - 1.0) / (t + 1.0);
                for s in c.stages.iter_mut().take(self.stages) {
                    s.set_coef(a);
                }
            }
        }
    }
}

impl Effect for Phaser {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "stages" => self.stages = 4 * (1 + value.round().clamp(0.0, 2.0) as usize),
            "style" => self.vibe = value.round() >= 1.0,
            "centre" => self.centre = value.clamp(100.0, 4_000.0),
            "depth" => self.depth = value.clamp(0.0, 1.0),
            "feedback" => self.feedback = value.clamp(-0.95, 0.95),
            "rate" => self.rate = value.clamp(0.02, 10.0),
            "shape" => {
                self.lfo.shape = if value.round() >= 1.0 {
                    LfoShape::Triangle
                } else {
                    LfoShape::Sine
                }
            }
            "sync" => self.sync = value >= 0.5,
            "division" => {
                self.division = value.round().clamp(0.0, (DIVISIONS.len() - 1) as f32) as usize
            }
            "stereo" => self.stereo = value.clamp(0.0, 1.0),
            "mix" => self.mix = value.clamp(0.0, 1.0),
            _ => return,
        }
        self.update_rate();
    }

    fn set_tempo(&mut self, bpm: f32) {
        self.bpm = bpm.clamp(20.0, 999.0);
        self.update_rate();
    }

    /// Synced, the LFO is locked to the song: a cycle starts on every division from the top,
    /// wherever playback starts or loops.
    fn set_position(&mut self, beats: f64) {
        if self.sync && self.bpm / 60.0 / DIVISION_BEATS[self.division] < 0.5 * self.sr {
            let cycles = beats / DIVISION_BEATS[self.division] as f64;
            self.lfo.set_phase(cycles.rem_euclid(1.0) as f32);
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let n = self.stages;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            self.lfo.advance();
            if self.countdown == 0 {
                self.update_coefs();
                self.countdown = CONTROL_EVERY;
            }
            self.countdown -= 1;
            for (c, x) in self.ch.iter_mut().zip([l, r]) {
                let mut y = *x + soft_limit(c.last * self.feedback);
                for s in c.stages.iter_mut().take(n) {
                    y = s.process(y);
                }
                c.last = y;
                *x = *x * (1.0 - self.mix) + y * self.mix;
            }
        }
    }

    fn reset(&mut self) {
        for c in &mut self.ch {
            c.stages.iter_mut().for_each(Allpass1::clear);
            c.last = 0.0;
        }
        self.lfo.set_phase(0.0);
        self.countdown = 0;
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_in_range_and_tail_decays() {
        for p in PRESETS {
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|i| i.id == *id).expect(id);
                assert!(*v >= info.min && *v <= info.max, "{} {id}", p.name);
            }
        }
        let sr = 48_000.0;
        for (stages, style, fb) in [(0.0, 0.0, 0.95), (1.0, 0.0, -0.95), (2.0, 1.0, 0.95)] {
            let mut p = Phaser::new(sr);
            p.set_param("stages", stages);
            p.set_param("style", style);
            p.set_param("feedback", fb);
            p.set_param("depth", 1.0);
            p.set_param("rate", 3.0);
            let n = 24_000;
            let mut l: Vec<f32> = (0..n)
                .map(|i| (i as f32 * 440.0 * studio_dsp::TAU / sr).sin() * 0.9)
                .collect();
            let mut r = l.clone();
            p.process(&mut l, &mut r);
            assert!(
                l.iter().chain(&r).all(|x| x.is_finite() && x.abs() <= 3.0),
                "stages {stages} fb {fb}"
            );
            // Stable at the extremes; the tail is checked at a moderate setting.
            p.set_param("feedback", fb * 0.5);
            let mut l = vec![0.0; 9_600];
            let mut r = vec![0.0; 9_600];
            p.process(&mut l, &mut r);
            let tail = l[7_200..]
                .iter()
                .chain(&r[7_200..])
                .fold(0f32, |m, x| m.max(x.abs()));
            assert!(tail < 1e-4, "stages {stages} fb {fb} tail {tail}");
        }
    }
}
