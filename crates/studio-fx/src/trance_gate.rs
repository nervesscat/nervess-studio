//! Trance gate: a sixteen-step volume sequencer locked to the song. Each step has a level; the
//! gate opens for part of every step (Gate) with its own attack and release, so the chop can
//! be a hard stutter or a soft pulse. Swing delays the off-steps; Ping-Pong sends even steps
//! left and odd steps right. The pattern follows the transport position, so it lands on the
//! same sixteenths wherever playback starts or loops; Depth blends back to the dry level.

use studio_device::{DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::follower::time_coeff;

macro_rules! step {
    ($id:literal, $name:literal, $default:expr) => {
        ParamInfo::new($id, $name, 0.0, 1.0, $default, Unit::Normal).group("Steps")
    };
}

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.trance_gate",
    name: "Trance Gate",
    role: DeviceRole::Effect,
    category: "Modulation",
    description: "Sixteen-step tempo-locked gate: a level per step, gate length, attack and \
                  release, swing, ping-pong and depth. Trance chops, pumping pads, stutters.",
    params: &[
        ParamInfo::choice("rate", "Rate", RATES, 2),
        ParamInfo::new("length", "Steps", 1.0, 16.0, 16.0, Unit::Generic),
        ParamInfo::new("gate", "Gate", 0.05, 1.0, 0.6, Unit::Normal),
        ParamInfo::new("attack", "Attack", 0.5, 50.0, 2.0, Unit::Ms).group("Shape"),
        ParamInfo::new("release", "Release", 1.0, 300.0, 15.0, Unit::Ms).group("Shape"),
        ParamInfo::new("swing", "Swing", 0.0, 0.5, 0.0, Unit::Normal),
        ParamInfo::choice("stereo", "Stereo", &["Mono", "Ping-Pong"], 0),
        ParamInfo::new("depth", "Depth", 0.0, 1.0, 1.0, Unit::Normal),
        step!("step1", "Step 1", 1.0),
        step!("step2", "Step 2", 0.0),
        step!("step3", "Step 3", 1.0),
        step!("step4", "Step 4", 1.0),
        step!("step5", "Step 5", 0.0),
        step!("step6", "Step 6", 1.0),
        step!("step7", "Step 7", 1.0),
        step!("step8", "Step 8", 0.0),
        step!("step9", "Step 9", 1.0),
        step!("step10", "Step 10", 0.0),
        step!("step11", "Step 11", 1.0),
        step!("step12", "Step 12", 1.0),
        step!("step13", "Step 13", 0.0),
        step!("step14", "Step 14", 1.0),
        step!("step15", "Step 15", 0.0),
        step!("step16", "Step 16", 1.0),
    ],
};

const RATES: &[&str] = &["1/4", "1/8", "1/16", "1/32", "1/8T", "1/16T"];
/// Beats per step for each rate.
const RATE_BEATS: [f64; 6] = [1.0, 0.5, 0.25, 0.125, 1.0 / 3.0, 1.0 / 6.0];
const STEPS: usize = 16;
const STEP_IDS: [&str; STEPS] = [
    "step1", "step2", "step3", "step4", "step5", "step6", "step7", "step8", "step9", "step10",
    "step11", "step12", "step13", "step14", "step15", "step16",
];

/// A preset's params: its sixteen step levels, then any other settings.
macro_rules! preset_params {
    ([$s1:expr, $s2:expr, $s3:expr, $s4:expr, $s5:expr, $s6:expr, $s7:expr, $s8:expr,
      $s9:expr, $s10:expr, $s11:expr, $s12:expr, $s13:expr, $s14:expr, $s15:expr, $s16:expr]
     $(, ($id:literal, $v:expr))* $(,)?) => {
        &[
            ("step1", $s1), ("step2", $s2), ("step3", $s3), ("step4", $s4),
            ("step5", $s5), ("step6", $s6), ("step7", $s7), ("step8", $s8),
            ("step9", $s9), ("step10", $s10), ("step11", $s11), ("step12", $s12),
            ("step13", $s13), ("step14", $s14), ("step15", $s15), ("step16", $s16),
            $(($id, $v)),*
        ]
    };
}

static PRESETS: &[Preset] = &[
    Preset {
        name: "Classic Trance 1/16",
        tags: &["trance", "classic", "pad", "chop"],
        params: preset_params!([
            1.0, 0.0, 1.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0, 0.0, 1.0
        ]),
    },
    Preset {
        name: "Soft Pulse",
        tags: &["soft", "pulse", "pad"],
        params: preset_params!(
            [1.0, 0.0, 1.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0, 0.0, 1.0],
            ("attack", 12.0),
            ("release", 80.0),
            ("gate", 0.8),
        ),
    },
    Preset {
        name: "Offbeat Pump",
        tags: &["offbeat", "house", "pump"],
        params: preset_params!(
            [0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
            ("gate", 0.9),
            ("attack", 5.0),
            ("release", 60.0),
        ),
    },
    Preset {
        name: "Straight Eighths",
        tags: &["eighths", "simple", "rhythmic"],
        params: preset_params!(
            [1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0],
            ("rate", 1.0),
            ("gate", 0.5),
            ("release", 25.0),
        ),
    },
    Preset {
        name: "Ping-Pong Sixteenths",
        tags: &["stereo", "ping-pong", "wide"],
        params: preset_params!(
            [1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0],
            ("stereo", 1.0),
            ("gate", 0.7),
        ),
    },
    Preset {
        name: "Swung Accents",
        tags: &["swing", "groove", "accents"],
        params: preset_params!(
            [1.0, 0.4, 0.6, 0.4, 1.0, 0.4, 0.6, 0.4, 1.0, 0.4, 0.6, 0.4, 1.0, 0.4, 0.6, 0.8],
            ("swing", 0.33),
            ("gate", 0.55),
        ),
    },
    Preset {
        name: "Triplet Stutter",
        tags: &["triplet", "stutter", "glitch"],
        params: preset_params!(
            [1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0, 0.0, 1.0, 1.0, 1.0],
            ("rate", 5.0),
            ("length", 12.0),
            ("gate", 0.5),
        ),
    },
    Preset {
        name: "Fading Steps",
        tags: &["fade", "decay", "build"],
        params: preset_params!(
            [
                1.0, 0.94, 0.88, 0.81, 0.75, 0.69, 0.63, 0.56, 0.5, 0.44, 0.38, 0.31, 0.25, 0.19,
                0.13, 0.06
            ],
            ("depth", 0.8),
            ("gate", 0.9),
        ),
    },
];

pub struct TranceGate {
    sr: f32,
    rate: usize,
    length: usize,
    gate: f32,
    attack: f32,
    release: f32,
    swing: f32,
    ping_pong: bool,
    depth: f32,
    steps: [f32; STEPS],
    bpm: f32,
    /// Song position in beats, advanced per sample and set from the transport per block.
    beats: f64,
    env: [f32; 2],
}

impl TranceGate {
    pub fn new(sample_rate: f32) -> Self {
        let mut steps = [0.0; STEPS];
        for (s, id) in steps.iter_mut().zip(STEP_IDS) {
            *s = studio_device::default_of(&INFO, id).unwrap_or(1.0);
        }
        let mut g = Self {
            sr: sample_rate,
            rate: 2,
            length: STEPS,
            gate: 0.6,
            attack: 0.0,
            release: 0.0,
            swing: 0.0,
            ping_pong: false,
            depth: 1.0,
            steps,
            bpm: 120.0,
            beats: 0.0,
            env: [0.0; 2],
        };
        g.set_param("attack", 2.0);
        g.set_param("release", 15.0);
        g.reset();
        g
    }

    /// The step playing at `beats`, and how far through its own length the position is
    /// (0..1). Swing lengthens each even step and shortens the odd one after it.
    fn step_at(&self, beats: f64) -> (usize, f32) {
        let step = RATE_BEATS[self.rate];
        let pair = (beats / (2.0 * step)).floor();
        let t = (beats - pair * 2.0 * step) / step; // 0..2 within the pair
        let first = 1.0 + self.swing as f64;
        let (k, frac) = if t < first {
            (0, t / first)
        } else {
            (1, (t - first) / (2.0 - first))
        };
        let index = (pair as i64 * 2 + k).rem_euclid(self.length as i64) as usize;
        (index, frac as f32)
    }

    /// Target gain of each side at `beats`.
    fn targets(&self, beats: f64) -> [f32; 2] {
        let (i, frac) = self.step_at(beats);
        let level = if frac < self.gate { self.steps[i] } else { 0.0 };
        if self.ping_pong {
            if i % 2 == 0 {
                [level, 0.0]
            } else {
                [0.0, level]
            }
        } else {
            [level, level]
        }
    }
}

impl Effect for TranceGate {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "rate" => self.rate = value.round().clamp(0.0, (RATES.len() - 1) as f32) as usize,
            "length" => self.length = value.round().clamp(1.0, STEPS as f32) as usize,
            "gate" => self.gate = value.clamp(0.05, 1.0),
            "attack" => self.attack = time_coeff(value.clamp(0.5, 50.0), self.sr),
            "release" => self.release = time_coeff(value.clamp(1.0, 300.0), self.sr),
            "swing" => self.swing = value.clamp(0.0, 0.5),
            "stereo" => self.ping_pong = value >= 0.5,
            "depth" => self.depth = value.clamp(0.0, 1.0),
            _ => {
                if let Some(i) = STEP_IDS.iter().position(|s| *s == id) {
                    self.steps[i] = value.clamp(0.0, 1.0);
                }
            }
        }
    }

    fn set_tempo(&mut self, bpm: f32) {
        self.bpm = bpm.clamp(20.0, 999.0);
    }

    fn set_position(&mut self, beats: f64) {
        self.beats = beats;
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let per_sample = self.bpm as f64 / 60.0 / self.sr as f64;
        let dry = 1.0 - self.depth;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let t = self.targets(self.beats);
            self.beats += per_sample;
            for (e, target) in self.env.iter_mut().zip(t) {
                let a = if target > *e {
                    self.attack
                } else {
                    self.release
                };
                *e = target + (*e - target) * a;
            }
            *l *= dry + self.depth * self.env[0];
            *r *= dry + self.depth * self.env[1];
        }
    }

    fn reset(&mut self) {
        self.beats = 0.0;
        self.env = self.targets(0.0);
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;
    /// Samples per sixteenth at 120 BPM.
    const SIXTEENTH: usize = 6_000;

    /// Gain applied to a constant 1.0 input, per sample, for `n` samples.
    fn gains(g: &mut TranceGate, n: usize) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = (vec![1.0; n], vec![1.0; n]);
        g.process(&mut l, &mut r);
        (l, r)
    }

    #[test]
    fn the_default_pattern_plays_on_the_sixteenths() {
        let mut g = TranceGate::new(SR);
        g.set_tempo(120.0);
        g.reset();
        let (l, _) = gains(&mut g, 16 * SIXTEENTH);
        for (i, id) in STEP_IDS.iter().enumerate() {
            let want = studio_device::default_of(&INFO, id).unwrap();
            // Mid-gate (30% into the step) the gain has settled on the step's level.
            let at = i * SIXTEENTH + SIXTEENTH * 3 / 10;
            assert!((l[at] - want).abs() < 0.02, "step {} gain {}", i + 1, l[at]);
            // Well past the gate (99% in) it has closed.
            let late = i * SIXTEENTH + SIXTEENTH * 99 / 100;
            assert!(l[late] < 0.05, "step {} still open: {}", i + 1, l[late]);
        }
    }

    #[test]
    fn the_pattern_follows_the_song_position_and_swing_and_ping_pong() {
        let mut g = TranceGate::new(SR);
        g.set_tempo(120.0);
        g.reset();
        // Step 2 of the default pattern is off: jump the transport there.
        g.set_position(0.25 + 0.05);
        let (l, _) = gains(&mut g, 3_000);
        assert!(l[2_999] < 0.05, "{}", l[2_999]);
        g.set_position(0.5 + 0.05); // step 3 is on
        let (l, _) = gains(&mut g, 2_000);
        assert!(l[1_999] > 0.95, "{}", l[1_999]);

        // Swing: the first step of a pair stretches, so 1.05 steps in is still step 1.
        let mut g = TranceGate::new(SR);
        g.set_param("swing", 0.5);
        assert_eq!(g.step_at(0.25 * 1.05).0, 0);
        assert_eq!(g.step_at(0.25 * 1.55).0, 1);
        assert_eq!(g.step_at(0.25 * 2.05).0, 2);

        // Ping-pong: even steps left, odd steps right.
        let mut g = TranceGate::new(SR);
        g.set_param("stereo", 1.0);
        for id in STEP_IDS {
            g.set_param(id, 1.0);
        }
        g.reset();
        let (l, r) = gains(&mut g, 2 * SIXTEENTH);
        let (a, b) = (SIXTEENTH * 3 / 10, SIXTEENTH + SIXTEENTH * 3 / 10);
        assert!(l[a] > 0.95 && r[a] < 0.05 && l[b] < 0.05 && r[b] > 0.95);
    }

    #[test]
    fn depth_blends_to_dry_length_wraps_and_presets_are_sane() {
        let mut g = TranceGate::new(SR);
        g.set_param("depth", 0.0);
        g.reset();
        let (l, r) = gains(&mut g, 16 * SIXTEENTH);
        assert!(l.iter().chain(&r).all(|x| (*x - 1.0).abs() < 1e-6));

        let mut g = TranceGate::new(SR);
        g.set_param("length", 3.0);
        assert_eq!(g.step_at(0.25 * 3.5).0, 0);

        for p in PRESETS {
            let mut g = TranceGate::new(SR);
            for (id, v) in p.params {
                let info = INFO.params.iter().find(|i| i.id == *id).expect(id);
                assert!(*v >= info.min && *v <= info.max, "{} {id}", p.name);
                g.set_param(id, *v);
            }
            g.reset();
            let (l, r) = gains(&mut g, 48_000);
            assert!(l.iter().chain(&r).all(|x| (0.0..=1.0 + 1e-6).contains(x)));
            let mean = l.iter().chain(&r).sum::<f32>() / 96_000.0;
            assert!(mean > 0.1 && mean < 0.95, "{} mean gain {mean}", p.name);
        }
    }
}
