//! Three-band compressor: Linkwitz-Riley crossovers, then a compressor per band. Controls
//! the low end without dulling the top, tames harsh mids, glues a master band by band. Keyed
//! from another track, the key is split by the same crossovers and each band listens to its
//! own part of it: a kick ducks only the bass's low band.

use studio_device::{db_to_gain, DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::crossover::Crossover3;
use studio_dsp::follower::{db_to_lin, lin_to_db, time_coeff, GainComputer};

const KNEE_DB: f32 = 6.0;

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.multiband",
    name: "Multiband Compressor",
    role: DeviceRole::Effect,
    category: "Dynamics",
    description: "Three-band compressor with phase-aligned crossovers: tighten lows, smooth mids, control highs separately.",
    params: &[
        ParamInfo::new("low_freq", "Low / Mid", 40.0, 1000.0, 200.0, Unit::Hz).group("Crossover"),
        ParamInfo::new("high_freq", "Mid / High", 1000.0, 12_000.0, 3000.0, Unit::Hz)
            .group("Crossover"),
        ParamInfo::new("lo_threshold", "Threshold", -60.0, 0.0, -18.0, Unit::Db).group("Low"),
        ParamInfo::new("lo_ratio", "Ratio", 1.0, 20.0, 2.0, Unit::Ratio).group("Low"),
        ParamInfo::new("lo_attack", "Attack", 0.1, 100.0, 10.0, Unit::Ms).group("Low"),
        ParamInfo::new("lo_release", "Release", 10.0, 1000.0, 150.0, Unit::Ms).group("Low"),
        ParamInfo::new("lo_gain", "Gain", -12.0, 12.0, 0.0, Unit::Db).group("Low"),
        ParamInfo::new("mid_threshold", "Threshold", -60.0, 0.0, -18.0, Unit::Db).group("Mid"),
        ParamInfo::new("mid_ratio", "Ratio", 1.0, 20.0, 2.0, Unit::Ratio).group("Mid"),
        ParamInfo::new("mid_attack", "Attack", 0.1, 100.0, 10.0, Unit::Ms).group("Mid"),
        ParamInfo::new("mid_release", "Release", 10.0, 1000.0, 150.0, Unit::Ms).group("Mid"),
        ParamInfo::new("mid_gain", "Gain", -12.0, 12.0, 0.0, Unit::Db).group("Mid"),
        ParamInfo::new("hi_threshold", "Threshold", -60.0, 0.0, -18.0, Unit::Db).group("High"),
        ParamInfo::new("hi_ratio", "Ratio", 1.0, 20.0, 2.0, Unit::Ratio).group("High"),
        ParamInfo::new("hi_attack", "Attack", 0.1, 100.0, 10.0, Unit::Ms).group("High"),
        ParamInfo::new("hi_release", "Release", 10.0, 1000.0, 150.0, Unit::Ms).group("High"),
        ParamInfo::new("hi_gain", "Gain", -12.0, 12.0, 0.0, Unit::Db).group("High"),
        ParamInfo::new("output", "Output", -12.0, 12.0, 0.0, Unit::Db).group("Output"),
        ParamInfo::new("mix", "Mix", 0.0, 1.0, 1.0, Unit::Normal).group("Output"),
    ],
};

static PRESETS: &[Preset] = &[
    Preset {
        name: "Master Glue",
        tags: &["master", "glue", "subtle"],
        params: &[
            ("lo_threshold", -16.0),
            ("lo_ratio", 2.0),
            ("lo_attack", 30.0),
            ("lo_release", 200.0),
            ("mid_threshold", -14.0),
            ("mid_ratio", 1.5),
            ("mid_attack", 20.0),
            ("hi_threshold", -16.0),
            ("hi_ratio", 2.0),
            ("hi_attack", 5.0),
            ("hi_release", 100.0),
        ],
    },
    Preset {
        name: "Tame Low End",
        tags: &["bass", "low end", "master", "control"],
        params: &[
            ("low_freq", 150.0),
            ("lo_threshold", -24.0),
            ("lo_ratio", 4.0),
            ("lo_attack", 20.0),
            ("lo_release", 150.0),
            ("mid_ratio", 1.0),
            ("hi_ratio", 1.0),
        ],
    },
    Preset {
        name: "Vocal Smooth",
        tags: &["vocal", "smooth", "harsh"],
        params: &[
            ("low_freq", 250.0),
            ("high_freq", 4500.0),
            ("lo_threshold", -24.0),
            ("lo_ratio", 2.5),
            ("mid_threshold", -20.0),
            ("mid_ratio", 2.0),
            ("hi_threshold", -28.0),
            ("hi_ratio", 4.0),
            ("hi_attack", 1.0),
            ("hi_release", 60.0),
        ],
    },
    Preset {
        name: "Drum Bus Punch",
        tags: &["drums", "bus", "punch"],
        params: &[
            ("low_freq", 120.0),
            ("high_freq", 5000.0),
            ("lo_threshold", -20.0),
            ("lo_ratio", 3.0),
            ("lo_attack", 25.0),
            ("lo_release", 120.0),
            ("lo_gain", 2.0),
            ("mid_threshold", -22.0),
            ("mid_ratio", 3.0),
            ("mid_attack", 15.0),
            ("mid_release", 80.0),
            ("hi_ratio", 1.5),
            ("hi_gain", 1.5),
        ],
    },
    Preset {
        name: "Broadcast Loud",
        tags: &["loud", "broadcast", "master", "radio"],
        params: &[
            ("lo_threshold", -28.0),
            ("lo_ratio", 6.0),
            ("lo_gain", 6.0),
            ("mid_threshold", -26.0),
            ("mid_ratio", 5.0),
            ("mid_gain", 6.0),
            ("hi_threshold", -28.0),
            ("hi_ratio", 6.0),
            ("hi_gain", 6.0),
            ("hi_attack", 2.0),
        ],
    },
    Preset {
        name: "De-Harsh",
        tags: &["harsh", "mix", "smooth", "guitar"],
        params: &[
            ("low_freq", 400.0),
            ("high_freq", 2500.0),
            ("lo_ratio", 1.0),
            ("mid_ratio", 1.0),
            ("hi_threshold", -30.0),
            ("hi_ratio", 4.0),
            ("hi_attack", 0.5),
            ("hi_release", 80.0),
        ],
    },
    Preset {
        name: "Bass Guitar Even",
        tags: &["bass", "even", "control"],
        params: &[
            ("low_freq", 100.0),
            ("high_freq", 1500.0),
            ("lo_threshold", -22.0),
            ("lo_ratio", 4.0),
            ("mid_threshold", -20.0),
            ("mid_ratio", 3.0),
            ("hi_threshold", -24.0),
            ("hi_ratio", 2.0),
        ],
    },
    Preset {
        name: "Transparent Master",
        tags: &["master", "transparent", "subtle"],
        params: &[
            ("lo_threshold", -14.0),
            ("lo_ratio", 1.5),
            ("lo_attack", 40.0),
            ("lo_release", 250.0),
            ("mid_threshold", -12.0),
            ("mid_ratio", 1.3),
            ("hi_threshold", -14.0),
            ("hi_ratio", 1.5),
            ("hi_attack", 10.0),
            ("hi_release", 120.0),
            ("output", 0.5),
        ],
    },
    Preset {
        name: "Synth Bus Tighten",
        tags: &["synth", "bus", "glue"],
        params: &[
            ("low_freq", 180.0),
            ("high_freq", 6000.0),
            ("lo_threshold", -22.0),
            ("lo_ratio", 3.0),
            ("lo_attack", 15.0),
            ("mid_threshold", -18.0),
            ("mid_ratio", 2.0),
            ("mid_attack", 8.0),
            ("mid_release", 100.0),
            ("hi_threshold", -24.0),
            ("hi_ratio", 3.0),
            ("hi_attack", 2.0),
            ("hi_gain", -1.0),
            ("output", 1.0),
        ],
    },
    Preset {
        name: "Warm Dark Master",
        tags: &["master", "warm", "dark"],
        params: &[
            ("lo_gain", 1.5),
            ("mid_ratio", 1.5),
            ("hi_threshold", -30.0),
            ("hi_ratio", 3.0),
            ("hi_attack", 3.0),
            ("hi_gain", -3.0),
            ("output", 1.0),
        ],
    },
];

#[derive(Clone, Copy)]
struct Band {
    curve: GainComputer,
    attack: f32,
    release: f32,
    att: f32,
    rel: f32,
    gain: f32,
    /// Gain reduction in dB (positive).
    red: f32,
    /// A level below which the curve surely gives no reduction (see [`Band::gain`]).
    quiet: f32,
}

impl Band {
    fn new() -> Self {
        Self {
            curve: GainComputer {
                threshold_db: -18.0,
                ratio: 2.0,
                knee_db: KNEE_DB,
            },
            attack: 10.0,
            release: 150.0,
            att: 0.0,
            rel: 0.0,
            gain: 1.0,
            red: 0.0,
            quiet: 0.0,
        }
        .with_quiet()
    }

    /// Updates `quiet` for the current curve: a hair under where its knee starts, so a level
    /// below it is certain to get no reduction (and 0 below the -120 dB floor of `lin_to_db`).
    fn with_quiet(mut self) -> Self {
        let edge = self.curve.threshold_db - 0.5 * self.curve.knee_db.max(0.0);
        self.quiet = if edge > -119.0 {
            0.999 * db_to_lin(edge)
        } else {
            0.0
        };
        self
    }

    /// The same as the curve and `db_to_lin` would give, without their `log10` and `powf` while
    /// the band is quiet and its reduction has fully recovered (most of the time, and all of an
    /// idle studio's).
    #[inline]
    fn gain(&mut self, level: f32) -> f32 {
        let target = if level < self.quiet {
            -0.0
        } else {
            -self.curve.gain_db(lin_to_db(level))
        };
        let a = if target > self.red {
            self.att
        } else {
            self.rel
        };
        self.red = target + (self.red - target) * a;
        if self.red == 0.0 {
            // db_to_lin(±0) is exactly 1.
            self.gain
        } else {
            db_to_lin(-self.red) * self.gain
        }
    }
}

pub struct Multiband {
    sr: f32,
    low_freq: f32,
    high_freq: f32,
    bands: [Band; 3],
    output: f32,
    mix: f32,
    xover: [Crossover3; 2],
    /// The sidechain key's crossovers, tuned like `xover`.
    key_xover: [Crossover3; 2],
}

impl Multiband {
    pub fn new(sample_rate: f32) -> Self {
        let mut m = Self {
            sr: sample_rate,
            low_freq: 200.0,
            high_freq: 3000.0,
            bands: [Band::new(); 3],
            output: 1.0,
            mix: 1.0,
            xover: [Crossover3::default(); 2],
            key_xover: [Crossover3::default(); 2],
        };
        for p in INFO.params {
            m.set_param(p.id, p.default);
        }
        m
    }
}

impl Multiband {
    /// The compressor, each band detecting on its band of `key` when given (a sidechain) or
    /// of the input.
    fn run(&mut self, left: &mut [f32], right: &mut [f32], key: Option<(&[f32], &[f32])>) {
        let (out, mix) = (self.output, self.mix);
        for (i, (l, r)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
            let bl = self.xover[0].process(*l);
            let br = self.xover[1].process(*r);
            let (kl, kr) = match key {
                Some((a, b)) => (
                    self.key_xover[0].process(a.get(i).copied().unwrap_or(0.0)),
                    self.key_xover[1].process(b.get(i).copied().unwrap_or(0.0)),
                ),
                None => (bl, br),
            };
            let (mut yl, mut yr) = (0.0, 0.0);
            for (k, band) in self.bands.iter_mut().enumerate() {
                // Stereo-linked per band.
                let g = band.gain(kl[k].abs().max(kr[k].abs()));
                yl += bl[k] * g;
                yr += br[k] * g;
            }
            // The dry path is the bands summed untouched: the crossovers' allpass, so a
            // parallel blend does not comb against the phase-shifted wet signal.
            let (dl, dr) = (bl[0] + bl[1] + bl[2], br[0] + br[1] + br[2]);
            *l = dl + (yl * out - dl) * mix;
            *r = dr + (yr * out - dr) * mix;
        }
    }
}

impl Effect for Multiband {
    fn gain_reduction_db(&self) -> f32 {
        // The band working hardest.
        let red = self.bands.iter().fold(0.0f32, |m, b| m.max(b.red));
        if red.is_finite() {
            red
        } else {
            0.0
        }
    }

    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        let band = [("lo_", 0), ("mid_", 1), ("hi_", 2)]
            .iter()
            .find_map(|(p, i)| id.strip_prefix(p).map(|f| (*i, f)));
        match (id, band) {
            ("low_freq", _) => self.low_freq = value.clamp(40.0, 1000.0),
            ("high_freq", _) => self.high_freq = value.clamp(1000.0, 12_000.0),
            ("output", _) => self.output = db_to_gain(value.clamp(-12.0, 12.0)),
            ("mix", _) => self.mix = value.clamp(0.0, 1.0),
            (_, Some((i, field))) => {
                let b = &mut self.bands[i];
                match field {
                    "threshold" => b.curve.threshold_db = value.clamp(-60.0, 0.0),
                    "ratio" => b.curve.ratio = value.clamp(1.0, 20.0),
                    "attack" => b.attack = value.clamp(0.1, 100.0),
                    "release" => b.release = value.clamp(10.0, 1000.0),
                    "gain" => b.gain = db_to_gain(value.clamp(-12.0, 12.0)),
                    _ => return,
                }
                b.att = time_coeff(b.attack, self.sr);
                b.rel = time_coeff(b.release, self.sr);
                *b = b.with_quiet();
                return;
            }
            _ => return,
        }
        for x in self.xover.iter_mut().chain(self.key_xover.iter_mut()) {
            x.set(self.low_freq, self.high_freq, self.sr);
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.run(left, right, None);
    }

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
        self.run(left, right, Some((key_left, key_right)));
    }

    fn reset(&mut self) {
        self.xover
            .iter_mut()
            .chain(self.key_xover.iter_mut())
            .for_each(Crossover3::reset);
        for b in &mut self.bands {
            b.red = 0.0;
        }
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn the_quiet_shortcut_changes_nothing() {
        // The band gain as the curve and db_to_lin compute it, step by step.
        fn reference(b: &mut Band, level: f32) -> f32 {
            let target = -b.curve.gain_db(lin_to_db(level));
            let a = if target > b.red { b.att } else { b.rel };
            b.red = target + (b.red - target) * a;
            db_to_lin(-b.red) * b.gain
        }
        let mut m = Multiband::new(48_000.0);
        let mut s = 7u32;
        for (threshold, ratio) in [(-60.0, 20.0), (-24.0, 4.0), (-6.0, 2.0), (0.0, 1.5)] {
            m.set_param("mid_threshold", threshold);
            m.set_param("mid_ratio", ratio);
            m.set_param("mid_attack", 0.5);
            m.set_param("mid_release", 20.0);
            let (mut fast, mut slow) = (m.bands[1], m.bands[1]);
            for i in 0..200_000 {
                s ^= s << 13;
                s ^= s >> 17;
                s ^= s << 5;
                // Loud bursts, quiet passages, levels right at the knee, silence.
                let level = match (i / 20_000) % 4 {
                    0 => (s >> 8) as f32 / (1 << 24) as f32,
                    1 => db_to_lin(threshold - 3.0 + (s % 600) as f32 * 0.01),
                    2 => 0.0,
                    _ => (s >> 8) as f32 / (1 << 24) as f32 * 1e-3,
                };
                let (a, b) = (fast.gain(level), reference(&mut slow, level));
                assert_eq!(a.to_bits(), b.to_bits(), "{threshold} {i} {level}");
            }
        }
    }
    use super::*;

    const SR: f32 = 48_000.0;

    fn change_db(m: &mut Multiband, freq: f32, amp: f32) -> f32 {
        let n = 24_000;
        let x: Vec<f32> = (0..n)
            .map(|i| amp * (studio_dsp::TAU * freq * i as f32 / SR).sin())
            .collect();
        let (mut l, mut r) = (x.clone(), x.clone());
        m.reset();
        m.process(&mut l, &mut r);
        assert!(l.iter().all(|v| v.is_finite()));
        let e = |v: &[f32]| v[n / 2..].iter().map(|s| s * s).sum::<f32>();
        10.0 * (e(&l) / e(&x)).log10()
    }

    #[test]
    fn compresses_only_the_band_that_is_over() {
        let mut m = Multiband::new(SR);
        for p in ["lo_", "mid_", "hi_"] {
            m.set_param(&format!("{p}threshold"), 0.0);
            m.set_param(&format!("{p}ratio"), 1.0);
        }
        // Neutral: flat.
        assert!(change_db(&mut m, 1000.0, 0.5).abs() < 0.1);
        m.set_param("lo_threshold", -30.0);
        m.set_param("lo_ratio", 4.0);
        assert!(change_db(&mut m, 60.0, 0.5) < -10.0);
        assert!(change_db(&mut m, 5000.0, 0.5).abs() < 0.2);
        // A parallel blend of neutral bands stays flat (the dry path is phase-matched).
        m.set_param("mix", 0.5);
        m.set_param("lo_threshold", 0.0);
        for f in [150.0, 200.0, 250.0, 3000.0] {
            assert!(change_db(&mut m, f, 0.5).abs() < 0.1, "{f} Hz");
        }
        m.set_param("mix", 1.0);
        m.set_param("hi_gain", 6.0);
        assert!((change_db(&mut m, 8000.0, 0.1) - 6.0).abs() < 0.3);
    }

    #[test]
    fn a_low_key_ducks_only_the_low_band() {
        let mut m = Multiband::new(SR);
        assert!(m.accepts_sidechain());
        for p in ["lo_", "mid_", "hi_"] {
            m.set_param(&format!("{p}threshold"), -30.0);
            m.set_param(&format!("{p}ratio"), 8.0);
        }
        let n = 24_000;
        let tone = |f: f32, amp: f32| -> Vec<f32> {
            (0..n)
                .map(|i| amp * (studio_dsp::TAU * f * i as f32 / SR).sin())
                .collect()
        };
        // Quiet program (under every threshold) with a bass note and a hi-hat-ish tone.
        let change = |m: &mut Multiband, f: f32, key: &[f32]| {
            let x = tone(f, 0.02);
            let (mut l, mut r) = (x.clone(), x.clone());
            m.reset();
            m.process_sidechain(&mut l, &mut r, key, key);
            let e = |v: &[f32]| v[n / 2..].iter().map(|s| s * s).sum::<f32>();
            10.0 * (e(&l) / e(&x)).log10()
        };
        let kick = tone(50.0, 0.9);
        assert!(change(&mut m, 60.0, &kick) < -15.0, "low band ducks");
        assert!(
            change(&mut m, 6000.0, &kick).abs() < 0.2,
            "high band untouched"
        );
        let silent = vec![0.0; n];
        assert!(change(&mut m, 60.0, &silent).abs() < 0.2);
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
