//! Expander: below the threshold, a downward expander pushes quiet material further down
//! (ratio 1:N, never more than the range), for softer room bleed, breaths and noise floors
//! without a gate's on/off chop. Upward mode turns it around into upward compression: quiet
//! detail and tails are lifted towards the threshold (at most by the range) while loud parts
//! pass untouched. Soft knee, optional lookahead, a key high-pass and an external key
//! (sidechain).

use studio_device::{db_to_gain, DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::follower::{db_to_lin, lin_to_db, time_coeff, Detect, EnvelopeFollower};
use studio_dsp::{Smoother, Svf};

const MODES: &[&str] = &["Downward", "Upward"];
/// Longest lookahead.
const MAX_LOOKAHEAD_MS: f32 = 10.0;

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.expander",
    name: "Expander",
    role: DeviceRole::Effect,
    category: "Dynamics",
    description: "Downward expander for gentle noise and bleed control, or upward compressor that lifts quiet detail; soft knee, range, lookahead and keyable sidechain.",
    params: &[
        ParamInfo::choice("mode", "Mode", MODES, 0).group("Expander"),
        ParamInfo::new("threshold", "Threshold", -80.0, 0.0, -40.0, Unit::Db).group("Expander"),
        ParamInfo::new("ratio", "Ratio", 1.0, 20.0, 2.0, Unit::Ratio).group("Expander"),
        ParamInfo::new("knee", "Knee", 0.0, 24.0, 6.0, Unit::Db).group("Expander"),
        ParamInfo::new("range", "Range", 0.0, 60.0, 40.0, Unit::Db).group("Expander"),
        ParamInfo::new("attack", "Attack", 0.05, 100.0, 1.0, Unit::Ms).group("Expander"),
        ParamInfo::new("release", "Release", 5.0, 2000.0, 100.0, Unit::Ms).group("Expander"),
        ParamInfo::new(
            "lookahead",
            "Lookahead",
            0.0,
            MAX_LOOKAHEAD_MS,
            0.0,
            Unit::Ms,
        )
        .group("Expander"),
        ParamInfo::new("key_hpf", "Key High-Pass", 20.0, 2000.0, 20.0, Unit::Hz).group("Sidechain"),
        ParamInfo::new("link", "Stereo Link", 0.0, 1.0, 1.0, Unit::Toggle).group("Sidechain"),
        ParamInfo::new("mix", "Mix", 0.0, 1.0, 1.0, Unit::Normal).group("Output"),
        ParamInfo::new("output", "Output", -24.0, 24.0, 0.0, Unit::Db).group("Output"),
    ],
};

static PRESETS: &[Preset] = &[
    Preset {
        name: "Drum Room Tightener",
        tags: &["drums", "room", "tight", "bleed"],
        params: &[
            ("mode", 0.0),
            ("threshold", -35.0),
            ("ratio", 3.0),
            ("knee", 3.0),
            ("range", 20.0),
            ("attack", 0.5),
            ("release", 80.0),
            ("lookahead", 1.0),
            ("key_hpf", 100.0),
        ],
    },
    Preset {
        name: "Snare Bleed Remover",
        tags: &["snare", "drums", "bleed", "cleanup"],
        params: &[
            ("mode", 0.0),
            ("threshold", -28.0),
            ("ratio", 8.0),
            ("knee", 0.0),
            ("range", 40.0),
            ("attack", 0.2),
            ("release", 60.0),
            ("lookahead", 2.0),
            ("key_hpf", 200.0),
        ],
    },
    Preset {
        name: "Vocal Breath Softener",
        tags: &["vocal", "breath", "subtle", "cleanup"],
        params: &[
            ("mode", 0.0),
            ("threshold", -45.0),
            ("ratio", 2.0),
            ("knee", 9.0),
            ("range", 10.0),
            ("attack", 2.0),
            ("release", 150.0),
        ],
    },
    Preset {
        name: "Guitar Noise Floor",
        tags: &["guitar", "noise", "hum", "cleanup"],
        params: &[
            ("mode", 0.0),
            ("threshold", -50.0),
            ("ratio", 4.0),
            ("knee", 6.0),
            ("range", 30.0),
            ("attack", 1.0),
            ("release", 120.0),
            ("key_hpf", 150.0),
        ],
    },
    Preset {
        name: "Dialog Cleanup",
        tags: &["dialog", "voice", "noise", "podcast"],
        params: &[
            ("mode", 0.0),
            ("threshold", -48.0),
            ("ratio", 2.5),
            ("knee", 12.0),
            ("range", 15.0),
            ("attack", 3.0),
            ("release", 250.0),
            ("key_hpf", 120.0),
        ],
    },
    Preset {
        name: "Upward Detail Lift",
        tags: &["upward", "detail", "mix", "subtle"],
        params: &[
            ("mode", 1.0),
            ("threshold", -30.0),
            ("ratio", 2.0),
            ("knee", 6.0),
            ("range", 12.0),
            ("attack", 5.0),
            ("release", 200.0),
        ],
    },
    Preset {
        name: "Reverb Tail Lift",
        tags: &["upward", "reverb", "tail", "ambient"],
        params: &[
            ("mode", 1.0),
            ("threshold", -40.0),
            ("ratio", 3.0),
            ("knee", 9.0),
            ("range", 18.0),
            ("attack", 10.0),
            ("release", 400.0),
        ],
    },
    Preset {
        name: "Parallel Upward Drums",
        tags: &["upward", "drums", "parallel", "punch"],
        params: &[
            ("mode", 1.0),
            ("threshold", -24.0),
            ("ratio", 4.0),
            ("knee", 3.0),
            ("range", 15.0),
            ("attack", 1.0),
            ("release", 80.0),
            ("key_hpf", 80.0),
            ("mix", 0.5),
        ],
    },
];

pub struct Expander {
    sr: f32,
    upward: bool,
    threshold: f32,
    ratio: f32,
    knee: f32,
    range: f32,
    attack: f32,
    release: f32,
    lookahead_ms: f32,
    key_hpf: f32,
    link: bool,
    mix: f32,
    output_db: f32,
    // Derived.
    att: f32,
    rel: f32,
    lookahead: usize,
    max_lookahead: usize,
    /// The audio path's delay in samples, gliding to `lookahead` so a change moves the read
    /// smoothly (a brief pitch bend) instead of jumping it.
    delay_time: Smoother,
    /// Linear output gain, smoothed per sample so automating it does not step per block.
    output: Smoother,
    // State.
    detector: [EnvelopeFollower; 2],
    hpf: [Svf; 2],
    /// Smoothed gain change per channel, in dB (negative down, positive up).
    gain_db: [f32; 2],
    /// The audio path's lookahead delay, preallocated for the longest lookahead.
    delay: Vec<[f32; 2]>,
    pos: usize,
}

impl Expander {
    pub fn new(sample_rate: f32) -> Self {
        let max_lookahead = (MAX_LOOKAHEAD_MS * 0.001 * sample_rate).ceil() as usize;
        // One spare sample for the interpolated read.
        let len = max_lookahead + 2;
        let mut e = Self {
            sr: sample_rate,
            upward: false,
            threshold: -40.0,
            ratio: 2.0,
            knee: 6.0,
            range: 40.0,
            attack: 1.0,
            release: 100.0,
            lookahead_ms: 0.0,
            key_hpf: 20.0,
            link: true,
            mix: 1.0,
            output_db: 0.0,
            att: 0.0,
            rel: 0.0,
            lookahead: 0,
            max_lookahead,
            delay_time: Smoother::new(0.0, 20.0, sample_rate),
            output: Smoother::new(1.0, 10.0, sample_rate),
            // Fast peak detection; attack/release shape the gain itself.
            detector: [
                EnvelopeFollower::new(0.05, 20.0, Detect::Peak, sample_rate),
                EnvelopeFollower::new(0.05, 20.0, Detect::Peak, sample_rate),
            ],
            hpf: [Svf::default(), Svf::default()],
            gain_db: [0.0; 2],
            delay: vec![[0.0; 2]; len],
            pos: 0,
        };
        e.update();
        e.delay_time.snap();
        e.output.snap();
        e
    }

    fn update(&mut self) {
        self.att = time_coeff(self.attack, self.sr);
        self.rel = time_coeff(self.release, self.sr);
        self.lookahead =
            ((self.lookahead_ms * 0.001 * self.sr).round() as usize).min(self.max_lookahead);
        self.delay_time.target = self.lookahead as f32;
        self.output.target = db_to_gain(self.output_db);
        for f in &mut self.hpf {
            f.set(self.key_hpf, 0.0, self.sr);
        }
    }

    /// The static curve: the gain change in dB for a key level in dB.
    #[inline]
    fn curve(&self, level_db: f32) -> f32 {
        // How far under the threshold, rounded over the knee.
        let under = self.threshold - level_db;
        let w = self.knee;
        let shaped = if 2.0 * under < -w {
            0.0
        } else if w > 0.0 && 2.0 * under.abs() <= w {
            let t = under + w * 0.5;
            t * t / (2.0 * w)
        } else {
            under
        };
        if self.upward {
            // Upward compression: below the threshold the level moves 1/ratio as far.
            (shaped * (1.0 - 1.0 / self.ratio)).min(self.range)
        } else {
            // Downward expansion: below the threshold the level falls ratio times as far.
            (-shaped * (self.ratio - 1.0)).max(-self.range)
        }
    }

    /// Moves the smoothed gain of channel `ch` towards `target`: the attack while the change
    /// shrinks (the key got louder), the release while it grows. In upward mode the lift never
    /// takes the key's level over the threshold, however slow the attack: a hit after a quiet
    /// passage is not blown up by the lift that built during it.
    #[inline]
    fn smooth(&mut self, ch: usize, level_db: f32) -> f32 {
        let target = self.curve(level_db);
        let cur = self.gain_db[ch];
        let a = if target.abs() < cur.abs() {
            self.att
        } else {
            self.rel
        };
        let mut g = target + (cur - target) * a;
        if self.upward {
            g = g.min((self.threshold - level_db).max(0.0));
        }
        self.gain_db[ch] = g;
        db_to_lin(g)
    }

    /// The expander, detecting on `key` when given (a sidechain) or on the input.
    fn run(&mut self, left: &mut [f32], right: &mut [f32], key: Option<(&[f32], &[f32])>) {
        let filter_key = self.key_hpf > 20.5;
        let len = self.delay.len();
        let mix = self.mix;
        for (i, (l, r)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
            let (mut kl, mut kr) = match key {
                Some((a, b)) => (
                    a.get(i).copied().unwrap_or(0.0),
                    b.get(i).copied().unwrap_or(0.0),
                ),
                None => (*l, *r),
            };
            if filter_key {
                kl = self.hpf[0].process(kl).high;
                kr = self.hpf[1].process(kr).high;
            }
            let (gl, gr) = if self.link {
                let level = self.detector[0].process(kl.abs().max(kr.abs()));
                let g = self.smooth(0, lin_to_db(level));
                (g, g)
            } else {
                let ll = self.detector[0].process(kl.abs());
                let lr = self.detector[1].process(kr.abs());
                let gl = self.smooth(0, lin_to_db(ll));
                (gl, self.smooth(1, lin_to_db(lr)))
            };
            // The audio runs `lookahead` samples behind the key.
            self.delay[self.pos] = [*l, *r];
            let d = self.delay_time.next();
            let (n, frac) = (d as usize, d.fract());
            let [al, ar] = self.delay[(self.pos + len - n) % len];
            let [dl, dr] = if frac > 0.0 {
                let [bl, br] = self.delay[(self.pos + len - n - 1) % len];
                [al + (bl - al) * frac, ar + (br - ar) * frac]
            } else {
                [al, ar]
            };
            self.pos = (self.pos + 1) % len;
            let out = self.output.next();
            *l = (dl + (dl * gl - dl) * mix) * out;
            *r = (dr + (dr * gr - dr) * mix) * out;
        }
    }
}

impl Effect for Expander {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "mode" => self.upward = value >= 0.5,
            "threshold" => self.threshold = value.clamp(-80.0, 0.0),
            "ratio" => self.ratio = value.clamp(1.0, 20.0),
            "knee" => self.knee = value.clamp(0.0, 24.0),
            "range" => self.range = value.clamp(0.0, 60.0),
            "attack" => self.attack = value.clamp(0.05, 100.0),
            "release" => self.release = value.clamp(5.0, 2000.0),
            "lookahead" => self.lookahead_ms = value.clamp(0.0, MAX_LOOKAHEAD_MS),
            "key_hpf" => self.key_hpf = value.clamp(20.0, 2000.0),
            "link" => self.link = value >= 0.5,
            "mix" => self.mix = value.clamp(0.0, 1.0),
            "output" => self.output_db = value.clamp(-24.0, 24.0),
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
        self.detector.iter_mut().for_each(EnvelopeFollower::reset);
        self.hpf.iter_mut().for_each(Svf::reset);
        self.gain_db = [0.0; 2];
        self.delay.iter_mut().for_each(|s| *s = [0.0; 2]);
        self.pos = 0;
        self.delay_time.snap();
        self.output.snap();
    }

    fn latency(&self) -> usize {
        self.lookahead
    }

    fn gain_reduction_db(&self) -> f32 {
        // Upward it only lifts.
        let other = if self.link { 0 } else { 1 };
        let red = -self.gain_db[0].min(self.gain_db[other]);
        if red.is_finite() {
            red.max(0.0)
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

    fn sine(amp: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (studio_dsp::TAU * 440.0 * i as f32 / SR).sin())
            .collect()
    }

    fn peak(v: &[f32]) -> f32 {
        v.iter().fold(0f32, |m, x| m.max(x.abs()))
    }

    /// Output peak in dB relative to input peak over the second half of a 440 Hz sine.
    fn change_db(e: &mut Expander, amp: f32) -> f32 {
        let (mut l, mut r) = (sine(amp, 24_000), sine(amp, 24_000));
        e.reset();
        e.process(&mut l, &mut r);
        assert!(l.iter().chain(r.iter()).all(|x| x.is_finite()));
        lin_to_db(peak(&l[12_000..])) - lin_to_db(amp)
    }

    fn hard(e: &mut Expander) {
        e.set_param("threshold", -30.0);
        e.set_param("ratio", 2.0);
        e.set_param("knee", 0.0);
        e.set_param("range", 40.0);
    }

    #[test]
    fn expands_quiet_signal_down_and_leaves_loud_alone() {
        let mut e = Expander::new(SR);
        hard(&mut e);
        // 10 dB under at 1:2 -> 10 dB further down.
        let d = change_db(&mut e, db_to_lin(-40.0));
        assert!((d + 10.0).abs() < 1.5, "{d}");
        assert!(change_db(&mut e, db_to_lin(-10.0)).abs() < 0.1);
        // The range caps the reduction.
        e.set_param("range", 6.0);
        let d = change_db(&mut e, db_to_lin(-60.0));
        assert!((d + 6.0).abs() < 0.5, "{d}");
    }

    #[test]
    fn upward_mode_lifts_quiet_signal() {
        let mut e = Expander::new(SR);
        hard(&mut e);
        e.set_param("mode", 1.0);
        // 10 dB under at 2:1 -> lifted 5 dB.
        let d = change_db(&mut e, db_to_lin(-40.0));
        assert!((d - 5.0).abs() < 1.0, "{d}");
        assert!(change_db(&mut e, db_to_lin(-10.0)).abs() < 0.1);
        e.set_param("range", 3.0);
        let d = change_db(&mut e, db_to_lin(-70.0));
        assert!((d - 3.0).abs() < 0.5, "{d}");
    }

    #[test]
    fn upward_lift_does_not_blow_up_a_hit_after_silence() {
        let mut e = Expander::new(SR);
        e.set_param("mode", 1.0);
        e.set_param("range", 60.0);
        e.set_param("attack", 100.0);
        let (mut l, mut r) = (vec![0.0; 4800], vec![0.0; 4800]);
        e.process(&mut l, &mut r);
        let (mut l, mut r) = (sine(0.5, 4800), sine(0.5, 4800));
        e.process(&mut l, &mut r);
        assert!(peak(&l) <= 0.5 + 1e-3, "{}", peak(&l));
    }

    #[test]
    fn stays_finite_and_bounded_at_extremes() {
        let mut e = Expander::new(SR);
        let mut state = 0x1234_5678u32;
        let mut noise = || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            (state as f32 / u32::MAX as f32) * 2.0 - 1.0
        };
        let (mut l, mut r): (Vec<f32>, Vec<f32>) = (0..24_000)
            .map(|i| (noise() * (i % 4800) as f32 / 4800.0, noise()))
            .unzip();
        for (k, v) in [
            ("mode", 1.0),
            ("threshold", 0.0),
            ("ratio", 20.0),
            ("range", 60.0),
            ("attack", 0.05),
            ("release", 5.0),
            ("knee", 24.0),
            ("link", 0.0),
            ("output", 24.0),
        ] {
            e.set_param(k, v);
        }
        e.process(&mut l, &mut r);
        assert!(l.iter().chain(r.iter()).all(|x| x.is_finite()));
        // Never more than the range plus the output gain.
        assert!(peak(&l).max(peak(&r)) <= db_to_lin(84.0));
        e.set_param("mode", 0.0);
        e.set_param("output", 0.0);
        // The output gain glides; settle it so only the downward mode is measured.
        e.reset();
        let (mut l, mut r) = (sine(1.0, 4800), sine(1.0, 4800));
        e.process(&mut l, &mut r);
        assert!(peak(&l) <= 1.0 + 1e-4 && peak(&r) <= 1.0 + 1e-4);
    }

    #[test]
    fn lookahead_is_reported_and_dry_path_matches_it() {
        let mut e = Expander::new(SR);
        assert_eq!(e.latency(), 0);
        e.set_param("lookahead", 5.0);
        assert_eq!(e.latency(), 240);
        e.set_param("lookahead", 99.0);
        assert_eq!(e.latency(), 480);
        e.set_param("mix", 0.0);
        let x = sine(0.5, 4800);
        let (mut l, mut r) = (x.clone(), x.clone());
        e.reset();
        e.process(&mut l, &mut r);
        let lat = e.latency();
        assert!(l[..lat].iter().all(|v| *v == 0.0));
        assert!((lat..x.len()).all(|i| (l[i] - x[i - lat]).abs() < 1e-6));
    }

    #[test]
    fn external_key_opens_and_closes_it() {
        let mut e = Expander::new(SR);
        assert!(e.accepts_sidechain());
        hard(&mut e);
        e.set_param("range", 30.0);
        e.set_param("release", 20.0);
        // A loud input is pushed down while the key is silent...
        let silent = vec![0.0; 9600];
        let (mut l, mut r) = (sine(0.5, 9600), sine(0.5, 9600));
        e.reset();
        e.process_sidechain(&mut l, &mut r, &silent, &silent);
        let d = lin_to_db(peak(&l[4800..]) / 0.5);
        assert!((d + 30.0).abs() < 0.5, "{d}");
        // ...and a quiet input passes while the key is loud.
        let key = sine(0.5, 9600);
        let (mut l, mut r) = (sine(0.01, 9600), sine(0.01, 9600));
        e.reset();
        e.process_sidechain(&mut l, &mut r, &key, &key);
        assert!((peak(&l[4800..]) - 0.01).abs() < 0.0005);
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
