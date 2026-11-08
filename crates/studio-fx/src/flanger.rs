//! Flanger: a short delay swept against the dry signal, with feedback for the resonant "jet"
//! sound. Through-zero mode delays the dry path too and lets the swept tape pass it, giving
//! the deep cancellation of two tape machines flanged by hand.

use studio_device::{DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::{DelayLine, Lfo, LfoShape, OnePole, Smoother};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.flanger",
    name: "Flanger",
    role: DeviceRole::Effect,
    category: "Modulation",
    description: "Tape and BBD flanger: swept comb filtering from subtle motion to screaming \
                  jet sweeps, positive or negative feedback, through-zero mode, tempo sync.",
    params: &[
        ParamInfo::new("manual", "Manual", 0.1, 10.0, 2.0, Unit::Ms),
        ParamInfo::new("depth", "Depth", 0.0, 1.0, 0.7, Unit::Normal),
        ParamInfo::new("feedback", "Feedback", -0.95, 0.95, 0.6, Unit::Normal),
        ParamInfo::new("rate", "Rate", 0.02, 10.0, 0.25, Unit::Hz).group("LFO"),
        ParamInfo::choice("shape", "Shape", &["Sine", "Triangle"], 1).group("LFO"),
        ParamInfo::new("sync", "Sync", 0.0, 1.0, 0.0, Unit::Toggle).group("LFO"),
        ParamInfo::choice("division", "Division", DIVISIONS, 2).group("LFO"),
        ParamInfo::new("stereo", "Stereo Phase", 0.0, 1.0, 0.5, Unit::Normal).group("LFO"),
        ParamInfo::new("through_zero", "Through Zero", 0.0, 1.0, 0.0, Unit::Toggle),
        ParamInfo::new("tone", "Tone", 1_000.0, 20_000.0, 12_000.0, Unit::Hz),
        ParamInfo::new("mix", "Mix", 0.0, 1.0, 0.5, Unit::Normal),
    ],
};

const DIVISIONS: &[&str] = &["4 bars", "2 bars", "1 bar", "1/2", "1/4", "1/8", "1/16"];
/// Beats per LFO cycle for each division.
const DIVISION_BEATS: [f32; 7] = [16.0, 8.0, 4.0, 2.0, 1.0, 0.5, 0.25];

static PRESETS: &[Preset] = &[
    Preset {
        name: "Classic Jet",
        tags: &["jet", "classic", "70s", "guitar"],
        params: &[
            ("manual", 2.0),
            ("depth", 0.8),
            ("feedback", 0.75),
            ("rate", 0.15),
        ],
    },
    Preset {
        name: "Through-Zero Tape",
        tags: &["tape", "through zero", "60s", "drums"],
        params: &[
            ("through_zero", 1.0),
            ("depth", 0.9),
            ("feedback", 0.0),
            ("rate", 0.1),
            ("shape", 0.0),
        ],
    },
    Preset {
        name: "Subtle Motion",
        tags: &["subtle", "mix", "pad"],
        params: &[
            ("manual", 3.5),
            ("depth", 0.35),
            ("feedback", 0.2),
            ("rate", 0.12),
            ("mix", 0.35),
        ],
    },
    Preset {
        name: "Metallic Negative",
        tags: &["metallic", "negative", "hollow"],
        params: &[
            ("manual", 1.2),
            ("depth", 0.6),
            ("feedback", -0.85),
            ("rate", 0.3),
        ],
    },
    Preset {
        name: "Synced Sweep",
        tags: &["sync", "edm", "sweep"],
        params: &[
            ("sync", 1.0),
            ("division", 2.0),
            ("depth", 0.9),
            ("feedback", 0.7),
            ("stereo", 0.0),
        ],
    },
    Preset {
        name: "Wide Stereo Flange",
        tags: &["wide", "stereo", "pad"],
        params: &[
            ("stereo", 1.0),
            ("depth", 0.7),
            ("feedback", 0.5),
            ("rate", 0.2),
        ],
    },
    Preset {
        name: "Fast Chorus-Flange",
        tags: &["fast", "vibrato", "guitar"],
        params: &[
            ("manual", 5.0),
            ("depth", 0.3),
            ("feedback", 0.3),
            ("rate", 4.0),
            ("shape", 0.0),
        ],
    },
    Preset {
        name: "Dark Drum Bus",
        tags: &["drums", "dark", "bus"],
        params: &[
            ("manual", 1.5),
            ("depth", 0.75),
            ("feedback", 0.6),
            ("rate", 0.08),
            ("tone", 4_000.0),
            ("mix", 0.4),
        ],
    },
];

const MAX_DELAY_MS: f32 = 30.0;
/// Fixed delay of the dry path in through-zero mode; the wet sweeps 0..2x around it.
const TZ_MS: f32 = 4.0;
/// Octaves swept either side of `manual` at full depth.
const SWEEP_OCT: f32 = 2.5;

struct Channel {
    wet: DelayLine,
    dry: DelayLine,
    tone: OnePole,
    fb: f32,
}

impl Channel {
    fn new(sr: f32) -> Self {
        Self {
            wet: DelayLine::with_seconds(MAX_DELAY_MS * 0.001, sr),
            dry: DelayLine::with_seconds(TZ_MS * 0.001 + 0.001, sr),
            tone: OnePole::default(),
            fb: 0.0,
        }
    }

    fn clear(&mut self) {
        self.wet.clear();
        self.dry.clear();
        self.tone.reset();
        self.fb = 0.0;
    }
}

#[inline]
fn soft_clip(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    x * (27.0 + x * x) / (27.0 + 9.0 * x * x)
}

pub struct Flanger {
    sr: f32,
    feedback: f32,
    rate: f32,
    sync: bool,
    division: usize,
    bpm: f32,
    stereo: f32,
    through_zero: bool,
    mix: f32,
    manual: Smoother,
    depth: Smoother,
    lfo: Lfo,
    ch: [Channel; 2],
}

impl Flanger {
    pub fn new(sample_rate: f32) -> Self {
        let mut f = Self {
            sr: sample_rate,
            feedback: 0.6,
            rate: 0.25,
            sync: false,
            division: 2,
            bpm: 120.0,
            stereo: 0.5,
            through_zero: false,
            mix: 0.5,
            manual: Smoother::new(2.0, 40.0, sample_rate),
            depth: Smoother::new(0.7, 40.0, sample_rate),
            lfo: Lfo::new(LfoShape::Triangle),
            ch: [Channel::new(sample_rate), Channel::new(sample_rate)],
        };
        f.set_tone(12_000.0);
        f.update_rate();
        f
    }

    fn set_tone(&mut self, hz: f32) {
        for c in &mut self.ch {
            c.tone.set(hz, self.sr);
        }
    }

    fn update_rate(&mut self) {
        let hz = if self.sync {
            self.bpm / 60.0 / DIVISION_BEATS[self.division]
        } else {
            self.rate
        };
        self.lfo.set_rate(hz, self.sr);
    }

    fn tz_samples(&self) -> usize {
        (TZ_MS * 0.001 * self.sr).round() as usize
    }
}

impl Effect for Flanger {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "manual" => self.manual.target = value.clamp(0.1, 10.0),
            "depth" => self.depth.target = value.clamp(0.0, 1.0),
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
            "through_zero" => self.through_zero = value >= 0.5,
            "tone" => self.set_tone(value.clamp(1_000.0, 20_000.0)),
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
        let ms = self.sr * 0.001;
        let tz = self.tz_samples();
        let offset = self.stereo * 0.5;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let manual = self.manual.next();
            let depth = self.depth.next();
            self.lfo.advance();
            let mods = [self.lfo.value_at(0.0), self.lfo.value_at(offset)];
            for (k, x) in [l, r].into_iter().enumerate() {
                let c = &mut self.ch[k];
                let m = mods[k];
                let input = *x;
                let (delay, dry, sign) = if self.through_zero {
                    c.dry.write(input);
                    (TZ_MS * (1.0 + depth * m), c.dry.tap(tz), -1.0)
                } else {
                    (manual * (SWEEP_OCT * depth * m).exp2(), input, 1.0)
                };
                let y = c.wet.read_cubic((delay * ms).max(1.0));
                c.fb = c.tone.lowpass(y);
                c.wet.write(soft_clip(input + c.fb * self.feedback));
                *x = dry * (1.0 - self.mix) + sign * y * self.mix;
            }
        }
    }

    fn reset(&mut self) {
        for c in &mut self.ch {
            c.clear();
        }
        self.lfo.set_phase(0.0);
        self.manual.snap();
        self.depth.snap();
    }

    fn latency(&self) -> usize {
        if self.through_zero {
            self.tz_samples()
        } else {
            0
        }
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
        for (tz, fb) in [(0.0, 0.95), (0.0, -0.95), (1.0, 0.95)] {
            let mut f = Flanger::new(sr);
            f.set_param("through_zero", tz);
            f.set_param("feedback", fb);
            f.set_param("depth", 1.0);
            f.set_param("rate", 2.0);
            f.reset();
            assert_eq!(f.latency(), if tz > 0.0 { 192 } else { 0 });
            let n = 24_000;
            let mut l: Vec<f32> = (0..n)
                .map(|i| (i as f32 * 330.0 * studio_dsp::TAU / sr).sin() * 0.9)
                .collect();
            let mut r = l.clone();
            f.process(&mut l, &mut r);
            assert!(l.iter().chain(&r).all(|x| x.is_finite() && x.abs() <= 2.0));
            // Stable at the extremes; the tail is checked at a moderate setting.
            f.set_param("feedback", fb * 0.5);
            let mut l = vec![0.0; 9_600];
            let mut r = vec![0.0; 9_600];
            f.process(&mut l, &mut r);
            let tail = l[7_200..]
                .iter()
                .chain(&r[7_200..])
                .fold(0f32, |m, x| m.max(x.abs()));
            assert!(tail < 1e-4, "tz {tz} fb {fb} tail {tail}");
        }
    }
}
