//! De-esser: a compressor keyed on the sibilance band. Split mode turns down only the
//! highs above the frequency; wideband turns down the whole signal. Listen solos the key.

use studio_device::{DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::follower::{db_to_lin, lin_to_db, time_coeff, Detect, EnvelopeFollower};
use studio_dsp::Svf;

const MODES: &[&str] = &["Split", "Wideband"];
/// Compression ratio above the threshold, before the range limit.
const RATIO: f32 = 4.0;

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.deesser",
    name: "De-Esser",
    role: DeviceRole::Effect,
    category: "Dynamics",
    description:
        "Tames harsh s, t and sh sounds by turning down the sibilance band only when it gets loud.",
    params: &[
        ParamInfo::new("freq", "Frequency", 2000.0, 12_000.0, 6000.0, Unit::Hz).group("De-Esser"),
        ParamInfo::new("threshold", "Threshold", -60.0, 0.0, -24.0, Unit::Db).group("De-Esser"),
        ParamInfo::new("range", "Range", 0.0, 24.0, 10.0, Unit::Db).group("De-Esser"),
        ParamInfo::new("release", "Release", 10.0, 500.0, 60.0, Unit::Ms).group("De-Esser"),
        ParamInfo::choice("mode", "Mode", MODES, 0).group("De-Esser"),
        ParamInfo::new("listen", "Listen", 0.0, 1.0, 0.0, Unit::Toggle).group("Monitor"),
    ],
};

static PRESETS: &[Preset] = &[
    Preset {
        name: "Female Vocal",
        tags: &["vocal", "female", "sibilance"],
        params: &[("freq", 7500.0), ("threshold", -26.0), ("range", 10.0)],
    },
    Preset {
        name: "Male Vocal",
        tags: &["vocal", "male", "sibilance"],
        params: &[("freq", 5500.0), ("threshold", -26.0), ("range", 9.0)],
    },
    Preset {
        name: "Gentle",
        tags: &["vocal", "subtle", "transparent"],
        params: &[("threshold", -20.0), ("range", 5.0), ("release", 80.0)],
    },
    Preset {
        name: "Heavy Sibilance",
        tags: &["vocal", "harsh", "fix"],
        params: &[
            ("freq", 6500.0),
            ("threshold", -36.0),
            ("range", 18.0),
            ("release", 40.0),
        ],
    },
    Preset {
        name: "Hi-Hat Tamer",
        tags: &["drums", "hats", "harsh"],
        params: &[
            ("freq", 9000.0),
            ("threshold", -30.0),
            ("range", 8.0),
            ("release", 30.0),
        ],
    },
    Preset {
        name: "Wideband Smooth",
        tags: &["vocal", "wideband", "smooth"],
        params: &[
            ("mode", 1.0),
            ("freq", 6000.0),
            ("threshold", -28.0),
            ("range", 6.0),
        ],
    },
    Preset {
        name: "Bus Harshness",
        tags: &["bus", "master", "harsh", "subtle"],
        params: &[
            ("freq", 4500.0),
            ("threshold", -22.0),
            ("range", 4.0),
            ("release", 120.0),
        ],
    },
    Preset {
        name: "Vocal Air Polish",
        tags: &["vocal", "bright", "subtle"],
        params: &[
            ("freq", 10_000.0),
            ("threshold", -30.0),
            ("range", 6.0),
            ("release", 50.0),
        ],
    },
    Preset {
        name: "Acoustic Guitar Squeak",
        tags: &["guitar", "clean", "subtle"],
        params: &[
            ("freq", 3500.0),
            ("threshold", -28.0),
            ("range", 8.0),
            ("release", 70.0),
        ],
    },
    Preset {
        name: "Synth Fizz Tamer",
        tags: &["synth", "bright", "dark"],
        params: &[
            ("mode", 1.0),
            ("freq", 8000.0),
            ("threshold", -32.0),
            ("range", 12.0),
            ("release", 40.0),
        ],
    },
];

pub struct DeEsser {
    sr: f32,
    freq: f32,
    threshold: f32,
    range: f32,
    release: f32,
    split: bool,
    listen: bool,
    /// Key filter (band pass around the frequency), per channel.
    key: [Svf; 2],
    /// Band splitter (the highs above the frequency get turned down), per channel.
    xover: [Svf; 2],
    detector: EnvelopeFollower,
    red: f32,
    rel: f32,
}

impl DeEsser {
    pub fn new(sample_rate: f32) -> Self {
        let mut d = Self {
            sr: sample_rate,
            freq: 6000.0,
            threshold: -24.0,
            range: 10.0,
            release: 60.0,
            split: true,
            listen: false,
            key: [Svf::default(), Svf::default()],
            xover: [Svf::default(), Svf::default()],
            detector: EnvelopeFollower::new(0.2, 20.0, Detect::Peak, sample_rate),
            red: 0.0,
            rel: 0.0,
        };
        d.update();
        d
    }

    fn update(&mut self) {
        for f in &mut self.key {
            f.set(self.freq, 0.5, self.sr);
        }
        // Split an octave under the key so the whole sibilance band is reachable; the low
        // part and the rest always sum back to the input.
        for f in &mut self.xover {
            f.set(self.freq * 0.5, 0.296, self.sr);
        }
        self.rel = time_coeff(self.release, self.sr);
    }
}

impl Effect for DeEsser {
    fn gain_reduction_db(&self) -> f32 {
        if self.red.is_finite() {
            self.red.max(0.0)
        } else {
            0.0
        }
    }

    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "freq" => self.freq = value.clamp(2000.0, 12_000.0),
            "threshold" => self.threshold = value.clamp(-60.0, 0.0),
            "range" => self.range = value.clamp(0.0, 24.0),
            "release" => self.release = value.clamp(10.0, 500.0),
            "mode" => self.split = value < 0.5,
            "listen" => self.listen = value >= 0.5,
            _ => return,
        }
        self.update();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let slope = 1.0 - 1.0 / RATIO;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            // Band pass normalised to unity at its centre (k = 2 - 1.98 * 0.5).
            let kl = self.key[0].process(*l).band * 1.01;
            let kr = self.key[1].process(*r).band * 1.01;
            if self.listen {
                *l = kl;
                *r = kr;
                continue;
            }
            let level = lin_to_db(self.detector.process(kl.abs().max(kr.abs())));
            let target = ((level - self.threshold) * slope).clamp(0.0, self.range);
            // Instant attack (the detector already smooths), release from the param.
            self.red = if target > self.red {
                target
            } else {
                target + (self.red - target) * self.rel
            };
            let g = db_to_lin(-self.red);
            if self.split {
                for (s, f) in [&mut *l, &mut *r].into_iter().zip(self.xover.iter_mut()) {
                    let o = f.process(*s);
                    *s = o.low + (*s - o.low) * g;
                }
            } else {
                *l *= g;
                *r *= g;
            }
        }
    }

    fn reset(&mut self) {
        self.key
            .iter_mut()
            .chain(self.xover.iter_mut())
            .for_each(Svf::reset);
        self.detector.reset();
        self.red = 0.0;
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn change_db(d: &mut DeEsser, freq: f32, amp: f32) -> f32 {
        let n = 9600;
        let x: Vec<f32> = (0..n)
            .map(|i| amp * (studio_dsp::TAU * freq * i as f32 / SR).sin())
            .collect();
        let (mut l, mut r) = (x.clone(), x.clone());
        d.reset();
        d.process(&mut l, &mut r);
        assert!(l.iter().all(|v| v.is_finite()));
        let e = |v: &[f32]| v[n / 2..].iter().map(|s| s * s).sum::<f32>();
        10.0 * (e(&l) / e(&x)).log10()
    }

    #[test]
    fn turns_down_loud_sibilance_only() {
        let mut d = DeEsser::new(SR);
        d.set_param("threshold", -30.0);
        d.set_param("range", 12.0);
        // Loud 6 kHz "ess": pulled down by close to the range.
        assert!(change_db(&mut d, 6000.0, 0.5) < -8.0);
        // Quiet ess and a loud low tone: untouched.
        assert!(change_db(&mut d, 6000.0, 0.01).abs() < 0.5);
        assert!(change_db(&mut d, 300.0, 0.5).abs() < 0.5);
        d.set_param("mode", 1.0);
        assert!(change_db(&mut d, 6000.0, 0.5) < -8.0);
    }

    #[test]
    fn presets_use_real_params_in_range() {
        assert!((6..=32).contains(&PRESETS.len()));
        for p in PRESETS {
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|i| i.id == *id).expect(id);
                assert!((info.min..=info.max).contains(v), "{} {id}", p.name);
            }
        }
    }
}
