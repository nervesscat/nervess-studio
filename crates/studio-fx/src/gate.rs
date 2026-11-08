//! Noise gate with hold, hysteresis and a filtered key: tightens drums, cleans up noisy
//! takes, or chops pads rhythmically when keyed hard. Lookahead delays the audio behind the
//! detector so the gate is already open when a transient arrives, instead of chopping its
//! first milliseconds. Flip turns it into a ducker: shut while the key is loud.

use studio_device::{db_to_gain, DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::follower::{lin_to_db, time_coeff, Detect, EnvelopeFollower};
use studio_dsp::Svf;

const MAX_LOOKAHEAD_MS: f32 = 10.0;

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.gate",
    name: "Gate",
    role: DeviceRole::Effect,
    category: "Dynamics",
    description:
        "Noise gate with hold, hysteresis and key filters, for tight drums and clean takes.",
    params: &[
        ParamInfo::new("threshold", "Threshold", -80.0, 0.0, -40.0, Unit::Db).group("Gate"),
        ParamInfo::new("range", "Range", -80.0, 0.0, -80.0, Unit::Db).group("Gate"),
        ParamInfo::new("attack", "Attack", 0.01, 50.0, 0.5, Unit::Ms).group("Gate"),
        ParamInfo::new("hold", "Hold", 0.0, 500.0, 20.0, Unit::Ms).group("Gate"),
        ParamInfo::new("release", "Release", 5.0, 2000.0, 100.0, Unit::Ms).group("Gate"),
        ParamInfo::new("hysteresis", "Hysteresis", 0.0, 12.0, 3.0, Unit::Db).group("Gate"),
        ParamInfo::new("key_hpf", "Key High-Pass", 20.0, 2000.0, 20.0, Unit::Hz).group("Key"),
        ParamInfo::new(
            "key_lpf",
            "Key Low-Pass",
            100.0,
            20_000.0,
            20_000.0,
            Unit::Hz,
        )
        .group("Key"),
        ParamInfo::new("mix", "Mix", 0.0, 1.0, 1.0, Unit::Normal).group("Output"),
        ParamInfo::new("key_listen", "Key Listen", 0.0, 1.0, 0.0, Unit::Toggle).group("Key"),
        ParamInfo::new("flip", "Flip", 0.0, 1.0, 0.0, Unit::Toggle).group("Gate"),
        ParamInfo::new(
            "lookahead",
            "Lookahead",
            0.0,
            MAX_LOOKAHEAD_MS,
            0.0,
            Unit::Ms,
        )
        .group("Gate"),
    ],
};

static PRESETS: &[Preset] = &[
    Preset {
        name: "Tight Kick",
        tags: &["kick", "drums", "tight"],
        params: &[
            ("lookahead", 2.0),
            ("threshold", -30.0),
            ("attack", 0.1),
            ("hold", 40.0),
            ("release", 60.0),
            ("key_lpf", 300.0),
        ],
    },
    Preset {
        name: "Snare Gate",
        tags: &["snare", "drums", "tight"],
        params: &[
            ("lookahead", 2.0),
            ("threshold", -26.0),
            ("attack", 0.1),
            ("hold", 30.0),
            ("release", 90.0),
            ("key_hpf", 150.0),
            ("key_lpf", 8000.0),
        ],
    },
    Preset {
        name: "Tom Cleanup",
        tags: &["toms", "drums", "cleanup"],
        params: &[
            ("lookahead", 2.0),
            ("threshold", -32.0),
            ("range", -30.0),
            ("hold", 80.0),
            ("release", 250.0),
            ("key_hpf", 60.0),
            ("key_lpf", 2000.0),
        ],
    },
    Preset {
        name: "Gentle Noise Floor",
        tags: &["vocal", "cleanup", "subtle", "noise"],
        params: &[
            ("threshold", -50.0),
            ("range", -15.0),
            ("attack", 2.0),
            ("hold", 50.0),
            ("release", 300.0),
            ("hysteresis", 6.0),
        ],
    },
    Preset {
        name: "Guitar Hum Killer",
        tags: &["guitar", "noise", "cleanup"],
        params: &[
            ("threshold", -45.0),
            ("attack", 1.0),
            ("hold", 20.0),
            ("release", 150.0),
            ("key_hpf", 200.0),
        ],
    },
    Preset {
        name: "80s Gated Reverb",
        tags: &["80s", "drums", "reverb", "snare", "retro"],
        params: &[
            ("threshold", -24.0),
            ("attack", 0.05),
            ("hold", 220.0),
            ("release", 15.0),
            ("hysteresis", 0.0),
        ],
    },
    Preset {
        name: "Trance Chop",
        tags: &["pad", "rhythmic", "chop", "trance"],
        params: &[
            ("threshold", -18.0),
            ("attack", 0.5),
            ("hold", 0.0),
            ("release", 20.0),
            ("hysteresis", 1.0),
        ],
    },
    Preset {
        name: "Hat Spill Cut",
        tags: &["drums", "bright", "clean"],
        params: &[
            ("threshold", -28.0),
            ("attack", 0.05),
            ("hold", 10.0),
            ("release", 40.0),
            ("key_hpf", 1500.0),
        ],
    },
    Preset {
        name: "Bass DI Cleanup",
        tags: &["bass", "clean", "subtle"],
        params: &[
            ("threshold", -48.0),
            ("range", -24.0),
            ("attack", 3.0),
            ("hold", 60.0),
            ("release", 200.0),
            ("key_lpf", 400.0),
        ],
    },
    Preset {
        name: "Keyed Duck",
        tags: &["sidechain", "duck", "pump", "edm"],
        params: &[
            ("flip", 1.0),
            ("threshold", -30.0),
            ("range", -12.0),
            ("attack", 2.0),
            ("hold", 30.0),
            ("release", 180.0),
        ],
    },
    Preset {
        name: "Stutter Gate",
        tags: &["fx", "synth", "aggressive"],
        params: &[
            ("threshold", -14.0),
            ("range", -60.0),
            ("attack", 0.2),
            ("hold", 0.0),
            ("release", 8.0),
            ("hysteresis", 0.0),
        ],
    },
];

pub struct Gate {
    sr: f32,
    threshold: f32,
    range: f32,
    attack: f32,
    hold_ms: f32,
    release: f32,
    hysteresis: f32,
    key_hpf: f32,
    key_lpf: f32,
    mix: f32,
    lookahead_ms: f32,
    /// Output the filtered key the detector hears instead of the audio, to tune the filters.
    listen: bool,
    /// Inverted: shut while the key is over the threshold, open while it is quiet (ducking).
    flip: bool,
    // Derived.
    lookahead: usize,
    floor: f32,
    att: f32,
    rel: f32,
    hold_samples: u32,
    // State.
    detector: EnvelopeFollower,
    hpf: [Svf; 2],
    lpf: [Svf; 2],
    open: bool,
    held: u32,
    gain: f32,
    /// The audio, delayed by the lookahead while the detector hears it first.
    delay: [Vec<f32>; 2],
    pos: usize,
}

impl Gate {
    pub fn new(sample_rate: f32) -> Self {
        let mut g = Self {
            sr: sample_rate,
            threshold: -40.0,
            range: -80.0,
            attack: 0.5,
            hold_ms: 20.0,
            release: 100.0,
            hysteresis: 3.0,
            key_hpf: 20.0,
            key_lpf: 20_000.0,
            mix: 1.0,
            lookahead_ms: 0.0,
            listen: false,
            flip: false,
            lookahead: 0,
            floor: 0.0,
            att: 0.0,
            rel: 0.0,
            hold_samples: 0,
            // Fast peak detection; the gate's own attack/release shape the gain.
            detector: EnvelopeFollower::new(0.05, 5.0, Detect::Peak, sample_rate),
            hpf: [Svf::default(), Svf::default()],
            lpf: [Svf::default(), Svf::default()],
            open: false,
            held: 0,
            gain: 0.0,
            delay: std::array::from_fn(|_| {
                vec![0.0; (MAX_LOOKAHEAD_MS * 0.001 * sample_rate).ceil() as usize + 1]
            }),
            pos: 0,
        };
        g.update();
        g.gain = g.floor;
        g
    }

    fn update(&mut self) {
        self.floor = db_to_gain(self.range);
        self.att = time_coeff(self.attack, self.sr);
        self.rel = time_coeff(self.release, self.sr);
        self.hold_samples = (self.hold_ms * 0.001 * self.sr) as u32;
        self.lookahead =
            ((self.lookahead_ms * 0.001 * self.sr).round() as usize).min(self.delay[0].len() - 1);
        for f in &mut self.hpf {
            f.set(self.key_hpf, 0.0, self.sr);
        }
        for f in &mut self.lpf {
            f.set(self.key_lpf, 0.0, self.sr);
        }
    }
}

impl Gate {
    /// The gate, detecting on `key` when given (a sidechain) or on the input.
    fn run(&mut self, left: &mut [f32], right: &mut [f32], key: Option<(&[f32], &[f32])>) {
        let close_at = self.threshold - self.hysteresis;
        let filter_key = self.key_hpf > 20.5 || self.key_lpf < 19_999.0;
        let (la, cap) = (self.lookahead, self.delay[0].len());
        for (i, (l, r)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
            let (mut kl, mut kr) = match key {
                Some((a, b)) => (
                    a.get(i).copied().unwrap_or(0.0),
                    b.get(i).copied().unwrap_or(0.0),
                ),
                None => (*l, *r),
            };
            if filter_key {
                kl = self.lpf[0].process(self.hpf[0].process(kl).high).low;
                kr = self.lpf[1].process(self.hpf[1].process(kr).high).low;
            }
            let level = lin_to_db(self.detector.process(kl.abs().max(kr.abs())));
            if level > self.threshold {
                self.open = true;
                self.held = self.hold_samples;
            } else if level < close_at {
                if self.held > 0 {
                    self.held -= 1;
                } else {
                    self.open = false;
                }
            }
            // The attack follows the key crossing the threshold, the release its falling back:
            // flipped, the attack ducks and the release recovers.
            let a = if self.open { self.att } else { self.rel };
            let target = if self.open != self.flip {
                1.0
            } else {
                self.floor
            };
            self.gain = target + (self.gain - target) * a;
            let g = 1.0 + (self.gain - 1.0) * self.mix;
            if la > 0 {
                let read = (self.pos + cap - la) % cap;
                self.delay[0][self.pos] = *l;
                self.delay[1][self.pos] = *r;
                *l = self.delay[0][read];
                *r = self.delay[1][read];
                self.pos = (self.pos + 1) % cap;
            }
            *l *= g;
            *r *= g;
            if self.listen {
                (*l, *r) = (kl, kr);
            }
        }
    }
}

impl Effect for Gate {
    fn gain_reduction_db(&self) -> f32 {
        // The gate's gain runs from its floor (closed) to 1 (open).
        if self.gain.is_finite() && self.gain > 0.0 {
            (-20.0 * self.gain.log10()).clamp(0.0, 120.0)
        } else {
            0.0
        }
    }

    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "threshold" => self.threshold = value.clamp(-80.0, 0.0),
            "range" => self.range = value.clamp(-80.0, 0.0),
            "attack" => self.attack = value.clamp(0.01, 50.0),
            "hold" => self.hold_ms = value.clamp(0.0, 500.0),
            "release" => self.release = value.clamp(5.0, 2000.0),
            "hysteresis" => self.hysteresis = value.clamp(0.0, 12.0),
            "key_hpf" => self.key_hpf = value.clamp(20.0, 2000.0),
            "key_lpf" => self.key_lpf = value.clamp(100.0, 20_000.0),
            "mix" => self.mix = value.clamp(0.0, 1.0),
            "key_listen" => {
                self.listen = value >= 0.5;
                return;
            }
            "flip" => {
                self.flip = value >= 0.5;
                return;
            }
            "lookahead" => {
                self.lookahead_ms = value.clamp(0.0, MAX_LOOKAHEAD_MS);
                let before = self.lookahead;
                self.update();
                if self.lookahead != before {
                    // The delay changes length: start it clean rather than replay stale audio.
                    self.delay.iter_mut().for_each(|d| d.fill(0.0));
                    self.pos = 0;
                }
                return;
            }
            _ => return,
        }
        self.update();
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
        self.detector.reset();
        self.hpf
            .iter_mut()
            .chain(self.lpf.iter_mut())
            .for_each(Svf::reset);
        self.open = false;
        self.held = 0;
        self.gain = self.floor;
        self.delay.iter_mut().for_each(|d| d.fill(0.0));
        self.pos = 0;
    }

    fn latency(&self) -> usize {
        self.lookahead
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn sine(amp: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (studio_dsp::TAU * 440.0 * i as f32 / SR).sin())
            .collect()
    }

    fn peak(v: &[f32]) -> f32 {
        v.iter().fold(0f32, |m, x| m.max(x.abs()))
    }

    #[test]
    fn closes_to_range_below_threshold_and_opens_above() {
        let mut g = Gate::new(SR);
        g.set_param("threshold", -30.0);
        g.set_param("range", -40.0);
        g.reset();
        let quiet = 0.01; // -40 dB, under the threshold
        let (mut l, mut r) = (sine(quiet, 9600), sine(quiet, 9600));
        g.process(&mut l, &mut r);
        let ratio = peak(&l[4800..]) / quiet;
        assert!(
            (lin_to_db(ratio) + 40.0).abs() < 1.0,
            "{}",
            lin_to_db(ratio)
        );

        let (mut l, mut r) = (sine(0.5, 9600), sine(0.5, 9600));
        g.process(&mut l, &mut r);
        assert!((peak(&l[4800..]) - 0.5).abs() < 0.01);
        assert!(l.iter().chain(r.iter()).all(|x| x.is_finite()));
    }

    #[test]
    fn external_key_opens_and_closes_the_gate() {
        let mut g = Gate::new(SR);
        assert!(g.accepts_sidechain());
        g.set_param("threshold", -30.0);
        g.set_param("range", -60.0);
        // A loud input stays shut while the key is silent...
        g.reset();
        let silent = vec![0.0; 9600];
        let (mut l, mut r) = (sine(0.5, 9600), sine(0.5, 9600));
        g.process_sidechain(&mut l, &mut r, &silent, &silent);
        assert!(
            peak(&l[4800..]) < 0.5 * db_to_gain(-55.0),
            "{}",
            peak(&l[4800..])
        );
        // ...and a quiet input passes while the key is loud.
        let key = sine(0.5, 9600);
        let (mut l, mut r) = (sine(0.01, 9600), sine(0.01, 9600));
        g.process_sidechain(&mut l, &mut r, &key, &key);
        assert!((peak(&l[4800..]) - 0.01).abs() < 0.001);
    }

    #[test]
    fn lookahead_opens_before_the_hit_and_reports_its_delay() {
        // Silence, then a hit: with a slow attack and no lookahead the hit's start is chopped.
        let hit = |g: &mut Gate| {
            let mut l = vec![0.0; 4800];
            l[2400..].copy_from_slice(&sine(0.5, 2400));
            let mut r = l.clone();
            g.process(&mut l, &mut r);
            l
        };
        let mut g = Gate::new(SR);
        g.set_param("attack", 2.0);
        assert_eq!(g.latency(), 0);
        let plain = hit(&mut g);
        // The first millisecond of the hit comes through well down.
        let first_ms = |v: &[f32], at: usize| peak(&v[at..at + 48]);
        assert!(first_ms(&plain, 2400) < 0.3, "{}", first_ms(&plain, 2400));

        let mut g = Gate::new(SR);
        g.set_param("attack", 2.0);
        g.set_param("lookahead", 5.0);
        assert_eq!(g.latency(), 240);
        let ahead = hit(&mut g);
        // The hit arrives 240 samples late, with the gate already open for it.
        assert!(peak(&ahead[..2400 + 240]) < 1e-6);
        assert!(
            first_ms(&ahead, 2400 + 240) > 0.45,
            "{}",
            first_ms(&ahead, 2640)
        );
        g.reset();
        let (mut l, mut r) = (vec![0.0; 512], vec![0.0; 512]);
        g.process(&mut l, &mut r);
        assert!(peak(&l) == 0.0);
    }

    #[test]
    fn key_listen_plays_the_filtered_key() {
        // A 440 Hz key through a 2 kHz high-pass is mostly gone; without filters it passes.
        let mut g = Gate::new(SR);
        g.set_param("key_listen", 1.0);
        g.set_param("key_hpf", 2000.0);
        let (mut l, mut r) = (sine(0.5, 9600), sine(0.5, 9600));
        g.process(&mut l, &mut r);
        assert!(peak(&l[4800..]) < 0.05, "{}", peak(&l[4800..]));
        let mut g = Gate::new(SR);
        g.set_param("key_listen", 1.0);
        // Even under the threshold, where the gate itself would be shut.
        g.set_param("threshold", 0.0);
        let (mut l, mut r) = (sine(0.5, 9600), sine(0.5, 9600));
        g.process(&mut l, &mut r);
        assert!((peak(&l[4800..]) - 0.5).abs() < 0.01);
    }

    #[test]
    fn flip_shuts_while_the_key_is_loud() {
        let mut g = Gate::new(SR);
        g.set_param("threshold", -30.0);
        g.set_param("range", -40.0);
        g.set_param("flip", 1.0);
        g.reset();
        // A loud key turns a steady pad down by the range...
        let key = sine(0.5, 9600);
        let (mut l, mut r) = (sine(0.2, 9600), sine(0.2, 9600));
        g.process_sidechain(&mut l, &mut r, &key, &key);
        let down = lin_to_db(peak(&l[4800..]) / 0.2);
        assert!((down + 40.0).abs() < 1.0, "{down}");
        // ...and once it falls silent, the pad comes back over the release.
        let silent = vec![0.0; 48_000];
        let (mut l, mut r) = (sine(0.2, 48_000), sine(0.2, 48_000));
        g.process_sidechain(&mut l, &mut r, &silent, &silent);
        let back = peak(&l[36_000..]);
        assert!((back - 0.2).abs() < 0.005, "{back}");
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
