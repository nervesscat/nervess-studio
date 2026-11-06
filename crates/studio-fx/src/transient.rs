//! Transient shaper: level-independent attack and sustain control. A fast and a slow
//! envelope are compared; where the fast one leads (an onset) the attack knob applies, where
//! the slow one lingers (a decay tail) the sustain knob does. Snappier drums, tighter rooms.

use studio_device::{db_to_gain, DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::follower::{db_to_lin, lin_to_db, Detect, EnvelopeFollower};
use studio_dsp::Smoother;

/// Most gain change either knob can make, in dB.
const MAX_DB: f32 = 18.0;

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.transient",
    name: "Transient Shaper",
    role: DeviceRole::Effect,
    category: "Dynamics",
    description: "Boost or soften attacks and lengthen or tighten sustain, whatever the level: punchy drums, dry rooms.",
    params: &[
        ParamInfo::new("attack", "Attack", -1.0, 1.0, 0.0, Unit::Generic).group("Shape"),
        ParamInfo::new("sustain", "Sustain", -1.0, 1.0, 0.0, Unit::Generic).group("Shape"),
        ParamInfo::new("speed", "Speed", 0.0, 1.0, 0.5, Unit::Normal).group("Shape"),
        ParamInfo::new("output", "Output", -18.0, 18.0, 0.0, Unit::Db).group("Output"),
        ParamInfo::new("mix", "Mix", 0.0, 1.0, 1.0, Unit::Normal).group("Output"),
    ],
};

static PRESETS: &[Preset] = &[
    Preset {
        name: "Punchy Kick",
        tags: &["kick", "drums", "punch"],
        params: &[
            ("attack", 0.6),
            ("sustain", -0.2),
            ("speed", 0.6),
            ("output", -5.0),
        ],
    },
    Preset {
        name: "Snare Crack",
        tags: &["snare", "drums", "punch", "transient"],
        params: &[
            ("attack", 0.7),
            ("sustain", 0.0),
            ("speed", 0.7),
            ("output", -6.0),
        ],
    },
    Preset {
        name: "Tight Room",
        tags: &["drums", "room", "tight", "dry"],
        params: &[("attack", 0.1), ("sustain", -0.7), ("speed", 0.4)],
    },
    Preset {
        name: "Big Room Sustain",
        tags: &["drums", "room", "ambience", "sustain"],
        params: &[("attack", -0.1), ("sustain", 0.6), ("speed", 0.3)],
    },
    Preset {
        name: "Soften Picks",
        tags: &["guitar", "acoustic", "soft", "smooth"],
        params: &[("attack", -0.5), ("sustain", 0.1), ("speed", 0.6)],
    },
    Preset {
        name: "Pluck Snap",
        tags: &["synth", "pluck", "bass", "punch"],
        params: &[
            ("attack", 0.5),
            ("sustain", -0.4),
            ("speed", 0.8),
            ("output", -3.0),
        ],
    },
    Preset {
        name: "Parallel Smack",
        tags: &["drums", "bus", "parallel", "punch"],
        params: &[
            ("attack", 1.0),
            ("sustain", -0.3),
            ("mix", 0.5),
            ("output", -6.0),
        ],
    },
    Preset {
        name: "Gentle Bus Lift",
        tags: &["drums", "bus", "subtle"],
        params: &[
            ("attack", 0.25),
            ("sustain", 0.15),
            ("speed", 0.4),
            ("mix", 0.6),
            ("output", 0.0),
        ],
    },
    Preset {
        name: "Dry Vocal Tighten",
        tags: &["vocal", "clean", "subtle"],
        params: &[
            ("attack", 0.1),
            ("sustain", -0.5),
            ("speed", 0.5),
            ("output", 1.0),
        ],
    },
];

pub struct Transient {
    sr: f32,
    attack: f32,
    sustain: f32,
    speed: f32,
    /// Linear output gain, smoothed per sample so automating it does not step per block.
    output: Smoother,
    mix: f32,
    /// Onset detection: fast attack vs slow attack, same release.
    fast: EnvelopeFollower,
    slow: EnvelopeFollower,
    /// Tail detection: short release vs long release, same attack.
    short: EnvelopeFollower,
    long: EnvelopeFollower,
}

impl Transient {
    pub fn new(sample_rate: f32) -> Self {
        let f = || EnvelopeFollower::new(1.0, 50.0, Detect::Peak, sample_rate);
        let mut t = Self {
            sr: sample_rate,
            attack: 0.0,
            sustain: 0.0,
            speed: 0.5,
            output: Smoother::new(1.0, 10.0, sample_rate),
            mix: 1.0,
            fast: f(),
            slow: f(),
            short: f(),
            long: f(),
        };
        t.update();
        t
    }

    fn update(&mut self) {
        // Speed 0 is slow and broad, 1 fast and tight.
        let s = 2f32.powf(1.0 - 2.0 * self.speed);
        let sr = self.sr;
        self.fast.set_times(0.3, 40.0 * s, sr);
        self.slow.set_times(20.0 * s, 40.0 * s, sr);
        self.short.set_times(0.3, 40.0 * s, sr);
        self.long.set_times(0.3, 300.0 * s, sr);
    }
}

impl Effect for Transient {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "attack" => self.attack = value.clamp(-1.0, 1.0),
            "sustain" => self.sustain = value.clamp(-1.0, 1.0),
            "speed" => self.speed = value.clamp(0.0, 1.0),
            "output" => self.output.target = db_to_gain(value.clamp(-18.0, 18.0)),
            "mix" => self.mix = value.clamp(0.0, 1.0),
            _ => return,
        }
        self.update();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let (att, sus) = (self.attack * MAX_DB / 12.0, self.sustain * MAX_DB / 12.0);
        let mix = self.mix;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let x = l.abs().max(r.abs());
            let onset = lin_to_db(self.fast.process(x)) - lin_to_db(self.slow.process(x));
            let tail = lin_to_db(self.long.process(x)) - lin_to_db(self.short.process(x));
            // Each difference counts up to 12 dB, scaled so a full knob is MAX_DB.
            let g_db = att * onset.clamp(0.0, 12.0) + sus * tail.clamp(0.0, 12.0);
            let g = db_to_lin(g_db.clamp(-MAX_DB, MAX_DB)) * self.output.next();
            *l += (*l * g - *l) * mix;
            *r += (*r * g - *r) * mix;
        }
    }

    fn reset(&mut self) {
        self.fast.reset();
        self.slow.reset();
        self.short.reset();
        self.long.reset();
        self.output.snap();
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    /// A 200 Hz tone that starts at once and decays over ~150 ms.
    fn hit() -> Vec<f32> {
        (0..14_400)
            .map(|i| {
                let t = i as f32 / SR;
                (studio_dsp::TAU * 200.0 * t).sin() * (-t / 0.05).exp()
            })
            .collect()
    }

    fn energy(v: &[f32]) -> f32 {
        v.iter().map(|x| x * x).sum()
    }

    fn run(t: &mut Transient, x: &[f32]) -> Vec<f32> {
        let (mut l, mut r) = (x.to_vec(), x.to_vec());
        t.reset();
        t.process(&mut l, &mut r);
        assert!(l.iter().all(|v| v.is_finite() && v.abs() < 10.0));
        l
    }

    #[test]
    fn attack_lifts_onsets_and_sustain_cuts_tails() {
        let x = hit();
        let (head, tail) = (0..480, 4800..14_400);
        let mut t = Transient::new(SR);
        let flat = run(&mut t, &x);
        assert!((energy(&flat) / energy(&x) - 1.0).abs() < 1e-3, "neutral");

        t.set_param("attack", 1.0);
        let y = run(&mut t, &x);
        assert!(energy(&y[head.clone()]) > 2.0 * energy(&x[head.clone()]));

        t.set_param("attack", 0.0);
        t.set_param("sustain", -1.0);
        let y = run(&mut t, &x);
        assert!(energy(&y[tail.clone()]) < 0.5 * energy(&x[tail.clone()]));
        assert!(energy(&y[head.clone()]) > 0.7 * energy(&x[head]));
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
