//! String ensemble in the manner of the ARP Solina and Eminent 310: three bucket-brigade lines
//! swept by a slow and a fast LFO, each 120 degrees apart, so the voices never line up. The
//! sound of 70s string machines and the reason a single oscillator turns into a section.

use studio_device::{DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::{DelayLine, Lfo, LfoShape, OnePole};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.ensemble",
    name: "String Ensemble",
    role: DeviceRole::Effect,
    category: "Modulation",
    description: "Solina-style three-phase BBD ensemble: slow and fast modulation on three delay \
                  lines turns thin strings, organs and pads into a lush, moving section.",
    params: &[
        ParamInfo::new("slow_rate", "Slow Rate", 0.1, 2.0, 0.6, Unit::Hz).group("Slow"),
        ParamInfo::new("slow_depth", "Slow Depth", 0.0, 1.0, 0.6, Unit::Normal).group("Slow"),
        ParamInfo::new("fast_rate", "Fast Rate", 2.0, 12.0, 6.0, Unit::Hz).group("Fast"),
        ParamInfo::new("fast_depth", "Fast Depth", 0.0, 1.0, 0.35, Unit::Normal).group("Fast"),
        ParamInfo::new("delay", "Delay", 2.0, 15.0, 5.0, Unit::Ms).group("BBD"),
        ParamInfo::new("tone", "Tone", 2_000.0, 16_000.0, 8_000.0, Unit::Hz).group("BBD"),
        ParamInfo::new("spread", "Spread", 0.0, 1.0, 1.0, Unit::Normal),
        ParamInfo::new("mix", "Mix", 0.0, 1.0, 0.8, Unit::Normal),
    ],
};

static PRESETS: &[Preset] = &[
    Preset {
        name: "Solina Strings",
        tags: &["strings", "solina", "70s", "pad"],
        params: &[],
    },
    Preset {
        name: "Lush Section",
        tags: &["lush", "pad", "wide", "strings"],
        params: &[
            ("slow_rate", 0.45),
            ("slow_depth", 0.9),
            ("fast_depth", 0.4),
            ("delay", 7.0),
            ("mix", 0.9),
        ],
    },
    Preset {
        name: "Polymoog Vox",
        tags: &["70s", "vox", "pad", "choir"],
        params: &[
            ("slow_rate", 0.8),
            ("slow_depth", 0.7),
            ("fast_rate", 5.5),
            ("fast_depth", 0.55),
            ("tone", 6_500.0),
        ],
    },
    Preset {
        name: "Organ Ensemble",
        tags: &["organ", "vibrato", "70s"],
        params: &[
            ("slow_depth", 0.2),
            ("fast_rate", 7.0),
            ("fast_depth", 0.6),
            ("delay", 4.0),
            ("mix", 0.7),
        ],
    },
    Preset {
        name: "Subtle Thickener",
        tags: &["subtle", "mix", "thick"],
        params: &[
            ("slow_depth", 0.35),
            ("fast_depth", 0.15),
            ("tone", 12_000.0),
            ("mix", 0.35),
        ],
    },
    Preset {
        name: "Crystal Shimmer",
        tags: &["bright", "shimmer", "pad"],
        params: &[
            ("slow_rate", 1.2),
            ("fast_rate", 9.0),
            ("fast_depth", 0.3),
            ("tone", 15_000.0),
            ("delay", 3.0),
        ],
    },
    Preset {
        name: "Dark Tape Choir",
        tags: &["dark", "choir", "lofi"],
        params: &[
            ("slow_rate", 0.3),
            ("slow_depth", 1.0),
            ("fast_depth", 0.25),
            ("delay", 10.0),
            ("tone", 3_500.0),
            ("mix", 1.0),
        ],
    },
    Preset {
        name: "Wide Keys Chorus",
        tags: &["keys", "wide", "subtle"],
        params: &[
            ("slow_rate", 0.5),
            ("slow_depth", 0.4),
            ("fast_rate", 4.0),
            ("fast_depth", 0.2),
            ("delay", 6.0),
            ("tone", 12_000.0),
            ("spread", 1.0),
            ("mix", 0.5),
        ],
    },
    Preset {
        name: "80s Poly Chorus",
        tags: &["80s", "synth", "bright", "wide"],
        params: &[
            ("slow_rate", 0.9),
            ("slow_depth", 0.5),
            ("fast_depth", 0.1),
            ("delay", 4.0),
            ("tone", 14_000.0),
            ("mix", 0.6),
        ],
    },
    Preset {
        name: "Mono Tape Warble",
        tags: &["vintage", "warm", "guitar", "fx"],
        params: &[
            ("slow_rate", 1.6),
            ("slow_depth", 0.8),
            ("fast_rate", 3.5),
            ("fast_depth", 0.5),
            ("delay", 9.0),
            ("tone", 4500.0),
            ("spread", 0.0),
            ("mix", 0.4),
        ],
    },
];

const MAX_DELAY_MS: f32 = 22.0;
/// Sweep at full depth, ±ms.
const SLOW_MS: f32 = 2.5;
const FAST_MS: f32 = 0.35;
const PHASES: [f32; 3] = [0.0, 1.0 / 3.0, 2.0 / 3.0];

struct Voice {
    line: DelayLine,
    pre: OnePole,
    post: [OnePole; 2],
}

pub struct Ensemble {
    sr: f32,
    slow_depth: f32,
    fast_depth: f32,
    delay_ms: f32,
    spread: f32,
    mix: f32,
    slow: Lfo,
    fast: Lfo,
    voices: [Voice; 3],
}

impl Ensemble {
    pub fn new(sample_rate: f32) -> Self {
        let voice = || Voice {
            line: DelayLine::with_seconds(MAX_DELAY_MS * 0.001, sample_rate),
            pre: OnePole::default(),
            post: Default::default(),
        };
        let mut e = Self {
            sr: sample_rate,
            slow_depth: 0.6,
            fast_depth: 0.35,
            delay_ms: 5.0,
            spread: 1.0,
            mix: 0.8,
            slow: Lfo::new(LfoShape::Sine),
            fast: Lfo::new(LfoShape::Sine),
            voices: [voice(), voice(), voice()],
        };
        e.slow.set_rate(0.6, sample_rate);
        e.fast.set_rate(6.0, sample_rate);
        e.set_tone(8_000.0);
        e
    }

    fn set_tone(&mut self, hz: f32) {
        for v in &mut self.voices {
            v.pre.set(hz, self.sr);
            v.post[0].set(hz, self.sr);
            v.post[1].set(hz, self.sr);
        }
    }
}

impl Effect for Ensemble {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "slow_rate" => self.slow.set_rate(value.clamp(0.1, 2.0), self.sr),
            "slow_depth" => self.slow_depth = value.clamp(0.0, 1.0),
            "fast_rate" => self.fast.set_rate(value.clamp(2.0, 12.0), self.sr),
            "fast_depth" => self.fast_depth = value.clamp(0.0, 1.0),
            "delay" => self.delay_ms = value.clamp(2.0, 15.0),
            "tone" => self.set_tone(value.clamp(2_000.0, 16_000.0)),
            "spread" => self.spread = value.clamp(0.0, 1.0),
            "mix" => self.mix = value.clamp(0.0, 1.0),
            _ => {}
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let ms = self.sr * 0.001;
        let slow_amt = self.slow_depth * SLOW_MS;
        let fast_amt = self.fast_depth * FAST_MS;
        // Voice 0 leans left, 2 right, 1 sits in the middle; spread 0 folds them to mono.
        let far = 1.0 - self.spread;
        let norm = 1.0 / (1.5 + far);
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            self.slow.advance();
            self.fast.advance();
            let x = 0.5 * (*l + *r);
            let mut w = [0.0f32; 3];
            for (k, v) in self.voices.iter_mut().enumerate() {
                let m = self.slow.value_at(PHASES[k]) * slow_amt
                    + self.fast.value_at(PHASES[k]) * fast_amt;
                v.line.write(v.pre.lowpass(x));
                let y = v.line.read_cubic((self.delay_ms + m).max(0.3) * ms);
                let y = v.post[0].lowpass(y);
                w[k] = v.post[1].lowpass(y);
            }
            let wl = (w[0] + 0.5 * w[1] + far * w[2]) * norm;
            let wr = (w[2] + 0.5 * w[1] + far * w[0]) * norm;
            *l += (wl - *l) * self.mix;
            *r += (wr - *r) * self.mix;
        }
    }

    fn reset(&mut self) {
        for v in &mut self.voices {
            v.line.clear();
            v.pre.reset();
            v.post[0].reset();
            v.post[1].reset();
        }
        self.slow.set_phase(0.0);
        self.fast.set_phase(0.0);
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
        let mut e = Ensemble::new(sr);
        e.set_param("slow_depth", 1.0);
        e.set_param("fast_depth", 1.0);
        e.set_param("mix", 1.0);
        let n = 24_000;
        let mut l: Vec<f32> = (0..n)
            .map(|i| (i as f32 * 220.0 * studio_dsp::TAU / sr).sin() * 0.9)
            .collect();
        let mut r = l.clone();
        e.process(&mut l, &mut r);
        let wet: f32 = l.iter().map(|x| x * x).sum::<f32>() / n as f32;
        assert!(wet > 0.05, "silent: {wet}");
        assert!(l.iter().chain(&r).all(|x| x.is_finite() && x.abs() <= 1.5));
        let mut l = vec![0.0; 9_600];
        let mut r = vec![0.0; 9_600];
        e.process(&mut l, &mut r);
        let tail = l[4_800..]
            .iter()
            .chain(&r[4_800..])
            .fold(0f32, |m, x| m.max(x.abs()));
        assert!(tail < 1e-4, "tail {tail}");
    }
}
