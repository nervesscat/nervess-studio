//! Ducker: the volume-shaping pump of sidechain compression without a compressor. In Key mode
//! every hit on the sidechain key (a kick on another track) fires a duck envelope: down to
//! the depth over the attack, held, then back up along a shaped release. In Tempo mode the
//! same envelope fires on a beat division, so it pumps with no key at all.

use studio_device::{db_to_gain, DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::follower::{lin_to_db, Detect, EnvelopeFollower};
use studio_dsp::Svf;

const MODES: &[&str] = &["Key", "Tempo"];
const DIVISIONS: &[&str] = &["1/1", "1/2", "1/4", "1/8", "1/16", "1/4 T", "1/8 T"];
/// Beats between triggers for each division.
const DIVISION_BEATS: [f32; 7] = [4.0, 2.0, 1.0, 0.5, 0.25, 2.0 / 3.0, 1.0 / 3.0];
/// The key must fall this far below the threshold before it can fire again.
const REARM_DB: f32 = 6.0;

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.ducker",
    name: "Ducker",
    role: DeviceRole::Effect,
    category: "Dynamics",
    description: "Sidechain-style volume pump: keyed by another track's kick or locked to the tempo, with depth, hold and a shaped release.",
    params: &[
        ParamInfo::choice("mode", "Mode", MODES, 0).group("Trigger"),
        ParamInfo::new("threshold", "Key Threshold", -60.0, 0.0, -24.0, Unit::Db).group("Trigger"),
        ParamInfo::new("key_lpf", "Key Low-Pass", 60.0, 20_000.0, 20_000.0, Unit::Hz)
            .group("Trigger"),
        ParamInfo::choice("division", "Division", DIVISIONS, 2).group("Trigger"),
        ParamInfo::new("depth", "Depth", -60.0, 0.0, -18.0, Unit::Db).group("Envelope"),
        ParamInfo::new("attack", "Attack", 0.0, 50.0, 2.0, Unit::Ms).group("Envelope"),
        ParamInfo::new("hold", "Hold", 0.0, 500.0, 20.0, Unit::Ms).group("Envelope"),
        ParamInfo::new("release", "Release", 10.0, 2000.0, 250.0, Unit::Ms).group("Envelope"),
        ParamInfo::new("curve", "Curve", 0.0, 1.0, 0.5, Unit::Normal).group("Envelope"),
        ParamInfo::new("mix", "Mix", 0.0, 1.0, 1.0, Unit::Normal).group("Output"),
    ],
};

static PRESETS: &[Preset] = &[
    Preset {
        name: "Kick Duck Bass",
        tags: &["bass", "kick", "sidechain", "tight", "edm"],
        params: &[
            ("mode", 0.0),
            ("threshold", -24.0),
            ("key_lpf", 150.0),
            ("depth", -24.0),
            ("attack", 1.0),
            ("hold", 30.0),
            ("release", 140.0),
            ("curve", 0.4),
        ],
    },
    Preset {
        name: "Pad Pump",
        tags: &["pad", "pump", "sidechain", "house"],
        params: &[
            ("mode", 0.0),
            ("key_lpf", 200.0),
            ("depth", -18.0),
            ("attack", 3.0),
            ("hold", 10.0),
            ("release", 320.0),
            ("curve", 0.7),
        ],
    },
    Preset {
        name: "Quarter Note Pump",
        tags: &["pump", "tempo", "house", "edm", "pad"],
        params: &[
            ("mode", 1.0),
            ("division", 2.0),
            ("depth", -30.0),
            ("attack", 2.0),
            ("hold", 15.0),
            ("release", 300.0),
            ("curve", 0.6),
        ],
    },
    Preset {
        name: "Eighth Note Chop",
        tags: &["chop", "tempo", "rhythmic", "trance"],
        params: &[
            ("mode", 1.0),
            ("division", 3.0),
            ("depth", -60.0),
            ("attack", 1.0),
            ("hold", 40.0),
            ("release", 60.0),
            ("curve", 0.1),
        ],
    },
    Preset {
        name: "Gentle Breathing",
        tags: &["subtle", "bus", "glue", "tempo"],
        params: &[
            ("mode", 1.0),
            ("division", 2.0),
            ("depth", -4.0),
            ("attack", 8.0),
            ("hold", 0.0),
            ("release", 400.0),
            ("curve", 0.8),
            ("mix", 0.8),
        ],
    },
    Preset {
        name: "Voice Over Duck",
        tags: &["dialogue", "podcast", "music bed", "sidechain", "slow"],
        params: &[
            ("mode", 0.0),
            ("threshold", -36.0),
            ("depth", -12.0),
            ("attack", 40.0),
            ("hold", 400.0),
            ("release", 1500.0),
            ("curve", 0.9),
        ],
    },
    Preset {
        name: "Half Bar Swell",
        tags: &["swell", "tempo", "ambient", "pad"],
        params: &[
            ("mode", 1.0),
            ("division", 1.0),
            ("depth", -36.0),
            ("attack", 5.0),
            ("hold", 0.0),
            ("release", 1200.0),
            ("curve", 1.0),
        ],
    },
    Preset {
        name: "Triplet Stutter",
        tags: &["stutter", "tempo", "rhythmic", "triplet"],
        params: &[
            ("mode", 1.0),
            ("division", 6.0),
            ("depth", -48.0),
            ("attack", 0.5),
            ("hold", 25.0),
            ("release", 40.0),
            ("curve", 0.2),
        ],
    },
];

/// Where the duck envelope is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Idle,
    Attack,
    Hold,
    Release,
}

pub struct Ducker {
    sr: f32,
    tempo: bool,
    threshold: f32,
    key_lpf: f32,
    division: usize,
    depth: f32,
    attack: f32,
    hold: f32,
    release: f32,
    curve: f32,
    mix: f32,
    bpm: f32,
    // Derived, in samples.
    attack_n: f32,
    hold_n: f32,
    release_n: f32,
    period_n: f32,
    // State.
    follower: EnvelopeFollower,
    lpf: [Svf; 2],
    armed: bool,
    stage: Stage,
    /// Samples into the current stage.
    t: f32,
    /// Gain when the current attack began, so a retrigger glides instead of clicking.
    from: f32,
    gain: f32,
    /// Samples until the next tempo trigger.
    beat: f32,
}

impl Ducker {
    pub fn new(sample_rate: f32) -> Self {
        let mut d = Self {
            sr: sample_rate,
            tempo: false,
            threshold: -24.0,
            key_lpf: 20_000.0,
            division: 2,
            depth: db_to_gain(-18.0),
            attack: 2.0,
            hold: 20.0,
            release: 250.0,
            curve: 0.5,
            mix: 1.0,
            bpm: 120.0,
            attack_n: 0.0,
            hold_n: 0.0,
            release_n: 1.0,
            period_n: 1.0,
            follower: EnvelopeFollower::new(0.1, 30.0, Detect::Peak, sample_rate),
            lpf: [Svf::default(), Svf::default()],
            armed: true,
            stage: Stage::Idle,
            t: 0.0,
            from: 1.0,
            gain: 1.0,
            beat: 0.0,
        };
        d.update();
        d
    }

    fn update(&mut self) {
        let ms = self.sr / 1000.0;
        self.attack_n = self.attack * ms;
        self.hold_n = self.hold * ms;
        self.release_n = (self.release * ms).max(1.0);
        self.period_n = (60.0 / self.bpm * DIVISION_BEATS[self.division] * self.sr).max(1.0);
        for f in &mut self.lpf {
            f.set(self.key_lpf.min(self.sr * 0.45), 0.0, self.sr);
        }
    }

    fn fire(&mut self) {
        self.from = self.gain;
        self.stage = Stage::Attack;
        self.t = 0.0;
    }

    /// Advances the envelope one sample and returns the gain.
    #[inline]
    fn step(&mut self) -> f32 {
        let depth = self.depth;
        self.gain = match self.stage {
            Stage::Idle => 1.0,
            Stage::Attack => {
                if self.t >= self.attack_n {
                    self.stage = Stage::Hold;
                    self.t = 0.0;
                    depth
                } else {
                    self.from + (depth - self.from) * (self.t / self.attack_n)
                }
            }
            Stage::Hold => {
                if self.t >= self.hold_n {
                    self.stage = Stage::Release;
                    self.t = 0.0;
                }
                depth
            }
            Stage::Release => {
                let p = self.t / self.release_n;
                if p >= 1.0 {
                    self.stage = Stage::Idle;
                    1.0
                } else {
                    // Curve 0 is a straight line, 1 a slow start that rushes back at the end
                    // (the classic pump): p^(1 + 3 curve).
                    let shaped = p.powf(1.0 + 3.0 * self.curve);
                    depth + (1.0 - depth) * shaped
                }
            }
        };
        self.t += 1.0;
        self.gain
    }

    fn run(&mut self, left: &mut [f32], right: &mut [f32], key: Option<(&[f32], &[f32])>) {
        let filter = self.key_lpf < 19_999.0;
        let mix = self.mix;
        for (i, (l, r)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
            if self.tempo {
                self.beat -= 1.0;
                if self.beat <= 0.0 {
                    self.beat += self.period_n;
                    self.fire();
                }
            } else if let Some((a, b)) = key {
                let (mut kl, mut kr) = (
                    a.get(i).copied().unwrap_or(0.0),
                    b.get(i).copied().unwrap_or(0.0),
                );
                if filter {
                    kl = self.lpf[0].process(kl).low;
                    kr = self.lpf[1].process(kr).low;
                }
                let level = lin_to_db(self.follower.process(kl.abs().max(kr.abs())));
                if self.armed && level > self.threshold {
                    self.armed = false;
                    self.fire();
                } else if level < self.threshold - REARM_DB {
                    self.armed = true;
                }
            }
            let g = 1.0 + (self.step() - 1.0) * mix;
            *l *= g;
            *r *= g;
        }
    }
}

impl Effect for Ducker {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        let idx = |n: usize| (value.round().max(0.0) as usize).min(n - 1);
        match id {
            "mode" => self.tempo = value >= 0.5,
            "threshold" => self.threshold = value.clamp(-60.0, 0.0),
            "key_lpf" => self.key_lpf = value.clamp(60.0, 20_000.0),
            "division" => self.division = idx(DIVISIONS.len()),
            "depth" => self.depth = db_to_gain(value.clamp(-60.0, 0.0)),
            "attack" => self.attack = value.clamp(0.0, 50.0),
            "hold" => self.hold = value.clamp(0.0, 500.0),
            "release" => self.release = value.clamp(10.0, 2000.0),
            "curve" => self.curve = value.clamp(0.0, 1.0),
            "mix" => self.mix = value.clamp(0.0, 1.0),
            _ => return,
        }
        self.update();
    }

    fn set_tempo(&mut self, bpm: f32) {
        self.bpm = bpm.clamp(20.0, 999.0);
        self.update();
    }

    /// Without a key, Key mode leaves the signal alone (Tempo mode pumps regardless).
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
        self.follower.reset();
        self.lpf.iter_mut().for_each(Svf::reset);
        self.armed = true;
        self.stage = Stage::Idle;
        self.t = 0.0;
        self.from = 1.0;
        self.gain = 1.0;
        self.beat = 0.0;
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    /// Gain the ducker applies to a constant 1.0 input, sample by sample.
    fn gains(d: &mut Ducker, key: Option<&[f32]>, n: usize) -> Vec<f32> {
        let (mut l, mut r) = (vec![1.0; n], vec![1.0; n]);
        d.reset();
        match key {
            Some(k) => d.process_sidechain(&mut l, &mut r, k, k),
            None => d.process(&mut l, &mut r),
        }
        assert!(l
            .iter()
            .all(|g| g.is_finite() && (0.0..=1.0001).contains(g)));
        l
    }

    #[test]
    fn a_kick_on_the_key_ducks_then_recovers() {
        let mut d = Ducker::new(SR);
        d.set_param("depth", -20.0);
        d.set_param("attack", 1.0);
        d.set_param("hold", 10.0);
        d.set_param("release", 100.0);
        // Two 5 ms bursts, 250 ms apart.
        let n = 24_000;
        let key: Vec<f32> = (0..n)
            .map(|i| {
                let t = i % 12_000;
                if t < 240 {
                    0.9 * (studio_dsp::TAU * 60.0 * i as f32 / SR).sin()
                } else {
                    0.0
                }
            })
            .collect();
        let g = gains(&mut d, Some(&key), n);
        // At the bottom (after attack, during hold): the depth.
        let bottom = g[48 + 240..48 + 480].iter().fold(1f32, |m, &v| m.min(v));
        assert!(
            (lin_to_db(bottom) + 20.0).abs() < 0.5,
            "{}",
            lin_to_db(bottom)
        );
        // Fully back before the next hit, and the second hit ducks again.
        assert!((g[11_900] - 1.0).abs() < 1e-4, "{}", g[11_900]);
        assert!(lin_to_db(g[12_000 + 400]) < -19.0);
        // No key: Key mode leaves the signal alone.
        assert!(gains(&mut d, None, 4800).iter().all(|&v| v == 1.0));
        // A silent key does nothing either.
        assert!(gains(&mut d, Some(&vec![0.0; 4800]), 4800)
            .iter()
            .all(|&v| v == 1.0));
    }

    #[test]
    fn tempo_mode_pumps_on_the_beat() {
        let mut d = Ducker::new(SR);
        d.set_param("mode", 1.0);
        d.set_param("division", 2.0); // quarter notes
        d.set_param("depth", -30.0);
        d.set_param("release", 200.0);
        d.set_tempo(120.0); // 0.5 s per beat = 24_000 samples
        let g = gains(&mut d, None, 48_000);
        // Ducked right after each beat, open just before the next.
        for beat in [0usize, 24_000] {
            assert!(lin_to_db(g[beat + 500]) < -29.0, "beat {beat}");
            assert!((g[beat + 23_000] - 1.0).abs() < 1e-4, "beat {beat}");
        }
        // Mix 0: untouched.
        d.set_param("mix", 0.0);
        assert!(gains(&mut d, None, 4800).iter().all(|&v| v == 1.0));
    }

    #[test]
    fn curve_shapes_the_release() {
        let mut d = Ducker::new(SR);
        d.set_param("mode", 1.0);
        d.set_param("attack", 0.0);
        d.set_param("hold", 0.0);
        d.set_param("release", 100.0);
        d.set_param("depth", -40.0);
        let mid = 2400; // halfway through the release
        d.set_param("curve", 0.0);
        let linear = gains(&mut d, None, 4800)[mid];
        d.set_param("curve", 1.0);
        let pumped = gains(&mut d, None, 4800)[mid];
        assert!((linear - 0.5).abs() < 0.02, "{linear}");
        assert!(pumped < 0.1, "{pumped}");
    }

    #[test]
    fn presets_use_real_params_in_range() {
        assert!((6..=12).contains(&PRESETS.len()));
        for p in PRESETS {
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|i| i.id == *id).expect(id);
                assert!((info.min..=info.max).contains(v), "{} {id}", p.name);
            }
        }
    }
}
