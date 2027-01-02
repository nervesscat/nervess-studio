//! Auto swell in the manner of the Boss SG-1 Slow Gear: every new note starts silent and fades
//! in, so a picked guitar bows like a violin and a piano chord blooms like a pad. An onset is
//! a jump of the fast level envelope over the slow one (by Sensitivity) while the signal is
//! above Threshold (under it the swell rests closed, so hum between notes stays out); the swell then rises over Rise on a linear, exponential or S-shaped curve.
//! Hold keeps a fresh swell from being restarted by the same note's ringing. The gain falls
//! back to silence over a couple of milliseconds at each onset, so the restart never clicks,
//! and it rests closed while the input is under the threshold, so a note after a rest starts
//! from silence.

use studio_device::{db_to_gain, DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::follower::{time_coeff, Detect, EnvelopeFollower};

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.swell",
    name: "Swell",
    role: DeviceRole::Effect,
    category: "Modulation",
    description: "Slow Gear-style auto swell: each new note starts silent and fades in over the \
                  rise time, linear, exponential or S-curve. Violin guitar, blooming keys, \
                  pads from plucks.",
    params: &[
        // Under the threshold the swell rests closed, ready for the next note.
        ParamInfo::new("threshold", "Threshold", -60.0, 0.0, -40.0, Unit::Db),
        ParamInfo::new("sensitivity", "Sensitivity", 0.0, 1.0, 0.6, Unit::Normal),
        ParamInfo::new("rise", "Rise", 10.0, 3_000.0, 350.0, Unit::Ms),
        ParamInfo::choice("curve", "Curve", &["Linear", "Exponential", "S-Curve"], 2),
        ParamInfo::new("hold", "Hold", 20.0, 1_000.0, 120.0, Unit::Ms),
        ParamInfo::new("depth", "Depth", 0.0, 1.0, 1.0, Unit::Normal),
    ],
};

static PRESETS: &[Preset] = &[
    Preset {
        name: "Violin Guitar",
        tags: &["guitar", "violin", "classic", "slow gear"],
        params: &[],
    },
    Preset {
        name: "Quick Fade-In",
        tags: &["fast", "soft attack", "guitar"],
        params: &[("rise", 80.0), ("curve", 0.0)],
    },
    Preset {
        name: "Slow Bloom",
        tags: &["slow", "pad", "ambient"],
        params: &[("rise", 1_500.0), ("curve", 1.0), ("hold", 400.0)],
    },
    Preset {
        name: "Piano to Pad",
        tags: &["piano", "keys", "pad"],
        params: &[("rise", 700.0), ("sensitivity", 0.4), ("threshold", -45.0)],
    },
    Preset {
        name: "Volume Pedal Feel",
        tags: &["pedal steel", "country", "smooth"],
        params: &[("rise", 450.0), ("curve", 0.0), ("hold", 250.0)],
    },
    Preset {
        name: "Half Swell",
        tags: &["subtle", "dynamics", "soften"],
        params: &[("depth", 0.5), ("rise", 250.0)],
    },
    Preset {
        name: "Reverse Pluck",
        tags: &["reverse", "sound design", "plucks"],
        params: &[
            ("rise", 220.0),
            ("curve", 1.0),
            ("sensitivity", 0.8),
            ("hold", 60.0),
        ],
    },
    Preset {
        name: "Ambient Wash Swell",
        tags: &["ambient", "long", "texture"],
        params: &[
            ("rise", 3_000.0),
            ("curve", 2.0),
            ("hold", 800.0),
            ("threshold", -50.0),
        ],
    },
];

/// The fast and slow level envelopes an onset is a jump between.
const FAST_ATTACK_MS: f32 = 1.0;
const FAST_RELEASE_MS: f32 = 30.0;
const SLOW_MS: f32 = 120.0;
/// How quickly the gain may fall back to silence at an onset.
const DUCK_MS: f32 = 1.5;

pub struct Swell {
    sr: f32,
    threshold: f32,
    ratio: f32,
    rise_samples: f32,
    curve: usize,
    hold_samples: u32,
    depth: f32,
    fast: EnvelopeFollower,
    slow: EnvelopeFollower,
    /// Samples since the last onset (saturates).
    since: u32,
    /// Swell progress 0..1; 1 once fully open.
    progress: f32,
    gain: f32,
    duck: f32,
}

impl Swell {
    pub fn new(sample_rate: f32) -> Self {
        let mut s = Self {
            sr: sample_rate,
            threshold: db_to_gain(-40.0),
            ratio: 0.0,
            rise_samples: 0.0,
            curve: 2,
            hold_samples: 0,
            depth: 1.0,
            fast: EnvelopeFollower::new(FAST_ATTACK_MS, FAST_RELEASE_MS, Detect::Peak, sample_rate),
            slow: EnvelopeFollower::new(SLOW_MS, SLOW_MS, Detect::Peak, sample_rate),
            since: u32::MAX,
            progress: 0.0,
            gain: 0.0,
            duck: time_coeff(DUCK_MS, sample_rate),
        };
        s.set_param("sensitivity", 0.6);
        s.set_param("rise", 350.0);
        s.set_param("hold", 120.0);
        s.reset();
        s
    }

    /// The swell's gain at `p` (0..1) of the rise.
    #[inline]
    fn shape(&self, p: f32) -> f32 {
        match self.curve {
            0 => p,
            1 => p * p * p,
            _ => p * p * (3.0 - 2.0 * p),
        }
    }
}

impl Effect for Swell {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "threshold" => self.threshold = db_to_gain(value.clamp(-60.0, 0.0)),
            // Sensitivity 1 fires on a 1 dB jump over the slow level, 0 on a 9 dB one.
            "sensitivity" => {
                self.ratio = db_to_gain(9.0 - 8.0 * value.clamp(0.0, 1.0));
            }
            "rise" => self.rise_samples = value.clamp(10.0, 3_000.0) * 0.001 * self.sr,
            "curve" => self.curve = value.round().clamp(0.0, 2.0) as usize,
            "hold" => self.hold_samples = (value.clamp(20.0, 1_000.0) * 0.001 * self.sr) as u32,
            "depth" => self.depth = value.clamp(0.0, 1.0),
            _ => {}
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let step = 1.0 / self.rise_samples.max(1.0);
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let x = l.abs().max(r.abs());
            let fast = self.fast.process(x);
            // The slow level follows the fast one, so a steady note sits at a ratio of 1.
            let slow = self.slow.smooth(fast);
            self.since = self.since.saturating_add(1);
            if fast < self.threshold {
                // Between notes the swell closes, so the next note starts from silence.
                self.progress = 0.0;
            } else if fast > self.threshold
                && fast > slow * self.ratio
                && self.since > self.hold_samples
            {
                self.since = 0;
                self.progress = 0.0;
            }
            if fast >= self.threshold {
                self.progress = (self.progress + step).min(1.0);
            }
            let target = self.shape(self.progress);
            // Falls quickly to the new swell's start; rises exactly along the curve.
            self.gain = if target < self.gain {
                target + (self.gain - target) * self.duck
            } else {
                target
            };
            let g = 1.0 - self.depth + self.depth * self.gain;
            *l *= g;
            *r *= g;
        }
    }

    fn reset(&mut self) {
        self.fast.reset();
        self.slow.reset();
        self.since = u32::MAX;
        self.progress = 0.0;
        self.gain = 0.0;
    }

    fn gain_reduction_db(&self) -> f32 {
        let g = 1.0 - self.depth + self.depth * self.gain;
        if g.is_finite() {
            (-20.0 * g.max(1e-6).log10()).max(0.0)
        } else {
            0.0
        }
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    /// Silence, then a 220 Hz note at `amp` starting at `start`, `len` samples in all.
    fn note(len: usize, start: usize, amp: f32) -> Vec<f32> {
        (0..len)
            .map(|i| {
                if i < start {
                    0.0
                } else {
                    amp * ((i - start) as f32 * 220.0 * studio_dsp::TAU / SR).sin()
                }
            })
            .collect()
    }

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
    }

    #[test]
    fn a_note_after_silence_swells_in_over_the_rise() {
        let mut s = Swell::new(SR);
        s.set_param("rise", 200.0);
        s.set_param("curve", 0.0);
        let mut l = note(48_000, 4_800, 0.5);
        let mut r = l.clone();
        s.process(&mut l, &mut r);
        // 10 ms in: barely started. Halfway: about half. After the rise: full level.
        let at = |ms: f32| 4_800 + (ms * 48.0) as usize;
        assert!(
            peak(&l[at(5.0)..at(10.0)]) < 0.05,
            "{}",
            peak(&l[at(5.0)..at(10.0)])
        );
        let mid = peak(&l[at(95.0)..at(105.0)]);
        assert!(mid > 0.2 && mid < 0.3, "half-way {mid}");
        assert!(peak(&l[at(250.0)..at(300.0)]) > 0.49);
    }

    #[test]
    fn a_sustained_note_does_not_retrigger_and_a_new_one_does() {
        let mut s = Swell::new(SR);
        s.set_param("rise", 100.0);
        let mut l = note(48_000, 0, 0.5);
        // A short gap, then a second, louder note half a second in.
        l[23_000..24_000].fill(0.0);
        for (i, v) in l.iter_mut().enumerate().skip(24_000) {
            *v = 0.9 * ((i - 24_000) as f32 * 330.0 * studio_dsp::TAU / SR).sin();
        }
        let mut r = l.clone();
        s.process(&mut l, &mut r);
        // Fully open well before the second note, and not restarted by the first one ringing.
        assert!(peak(&l[14_400..22_900]) > 0.49);
        // A few ms after the second note's onset is detected, the gain is back near zero.
        assert!(
            peak(&l[24_400..24_700]) < 0.2,
            "{}",
            peak(&l[24_400..24_700])
        );
        assert!(peak(&l[36_000..]) > 0.85);
    }

    #[test]
    fn quiet_notes_under_the_threshold_stay_closed_and_depth_blends() {
        // Under the threshold the swell rests closed, like the pedal: hum and string noise
        // between notes are not let through.
        let mut s = Swell::new(SR);
        s.set_param("threshold", -20.0);
        let mut l = note(9_600, 2_400, 0.05); // -26 dBFS
        let mut r = l.clone();
        s.process(&mut l, &mut r);
        assert!(peak(&l) < 1e-3, "quiet note came through: {}", peak(&l));

        let mut s = Swell::new(SR);
        s.set_param("depth", 0.5);
        let mut l = note(9_600, 2_400, 0.5);
        let mut r = l.clone();
        s.process(&mut l, &mut r);
        let start = peak(&l[2_500..2_700]);
        assert!(
            start > 0.2 && start < 0.3,
            "half depth starts at half: {start}"
        );

        for p in PRESETS {
            let mut s = Swell::new(SR);
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|i| i.id == *id).expect(id);
                assert!(*v >= info.min && *v <= info.max, "{} {id}", p.name);
                s.set_param(id, *v);
            }
            let mut l = note(48_000, 2_400, 0.8);
            let mut r = l.clone();
            s.process(&mut l, &mut r);
            assert!(l
                .iter()
                .chain(&r)
                .all(|x| x.is_finite() && x.abs() <= 0.8 + 1e-6));
            let depth = p
                .params
                .iter()
                .find(|(id, _)| *id == "depth")
                .map_or(1.0, |p| p.1);
            let start = peak(&l[2_400..3_000]);
            assert!(
                start < 0.8 * (1.0 - 0.6 * depth),
                "{} does not swell: {start}",
                p.name
            );
        }
    }
}
