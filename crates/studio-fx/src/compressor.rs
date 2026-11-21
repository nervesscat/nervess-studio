//! Compressor with two characters: a clean feed-forward VCA (bus glue, leveling) and a FET
//! mode in the spirit of the 1176 (feedback detection, program-dependent release, stepped
//! ratios with "all buttons in" at the top, a little output-stage grit, oversampled; VCA mode
//! has no grit and no latency). Keyable from another track (sidechain): the key, through the
//! sidechain high-pass, drives the detector feed-forward in both modes.

use studio_device::{db_to_gain, DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::follower::{db_to_lin, lin_to_db, time_coeff, GainComputer};
use studio_dsp::oversample::Oversampler;
use studio_dsp::{Smoother, Svf};

const MODES: &[&str] = &["VCA", "FET"];
/// The 1176's ratio buttons; FET mode snaps the ratio to the nearest.
const FET_RATIOS: [f32; 4] = [4.0, 8.0, 12.0, 20.0];
const OVERSAMPLING: &[&str] = &["1x", "2x", "4x"];
/// Longest oversampler latency (4x) plus room: the dry path's delay buffer.
const DRY_LEN: usize = 32;

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.compressor",
    name: "Compressor",
    role: DeviceRole::Effect,
    category: "Dynamics",
    description: "Clean VCA bus compressor or aggressive 1176-style FET with all-buttons smash; parallel mix and sidechain high-pass.",
    params: &[
        ParamInfo::choice("mode", "Mode", MODES, 0).group("Compressor"),
        ParamInfo::new("threshold", "Threshold", -60.0, 0.0, -18.0, Unit::Db).group("Compressor"),
        ParamInfo::new("ratio", "Ratio", 1.0, 20.0, 4.0, Unit::Ratio).group("Compressor"),
        ParamInfo::new("attack", "Attack", 0.05, 100.0, 10.0, Unit::Ms).group("Compressor"),
        ParamInfo::new("release", "Release", 5.0, 2000.0, 120.0, Unit::Ms).group("Compressor"),
        ParamInfo::new("knee", "Knee", 0.0, 24.0, 6.0, Unit::Db).group("Compressor"),
        ParamInfo::new("link", "Stereo Link", 0.0, 1.0, 1.0, Unit::Toggle).group("Sidechain"),
        ParamInfo::new("sc_hpf", "SC High-Pass", 20.0, 500.0, 20.0, Unit::Hz).group("Sidechain"),
        ParamInfo::new("sc_listen", "SC Listen", 0.0, 1.0, 0.0, Unit::Toggle).group("Sidechain"),
        ParamInfo::new("makeup", "Makeup", 0.0, 24.0, 0.0, Unit::Db).group("Output"),
        ParamInfo::new("auto_makeup", "Auto Makeup", 0.0, 1.0, 0.0, Unit::Toggle).group("Output"),
        ParamInfo::new("mix", "Mix", 0.0, 1.0, 1.0, Unit::Normal).group("Output"),
        ParamInfo::choice("oversampling", "Oversampling", OVERSAMPLING, 1).group("Output"),
    ],
};

static PRESETS: &[Preset] = &[
    Preset {
        name: "Drum Bus Glue",
        tags: &["drums", "bus", "glue"],
        params: &[
            ("mode", 0.0),
            ("threshold", -16.0),
            ("ratio", 2.0),
            ("attack", 10.0),
            ("release", 100.0),
            ("knee", 6.0),
            ("sc_hpf", 90.0),
            ("makeup", 3.0),
        ],
    },
    Preset {
        name: "Master Bus Gentle",
        tags: &["master", "bus", "glue", "subtle"],
        params: &[
            ("mode", 0.0),
            ("threshold", -10.0),
            ("ratio", 1.5),
            ("attack", 30.0),
            ("release", 300.0),
            ("knee", 12.0),
            ("sc_hpf", 120.0),
            ("makeup", 1.5),
        ],
    },
    Preset {
        name: "Vocal Leveler",
        tags: &["vocal", "leveling", "smooth"],
        params: &[
            ("mode", 0.0),
            ("threshold", -22.0),
            ("ratio", 3.0),
            ("attack", 5.0),
            ("release", 150.0),
            ("knee", 9.0),
            ("sc_hpf", 80.0),
            ("auto_makeup", 1.0),
        ],
    },
    Preset {
        name: "1176 Vocal",
        tags: &["vocal", "1176", "fet", "aggressive"],
        params: &[
            ("mode", 1.0),
            ("threshold", -20.0),
            ("ratio", 4.0),
            ("attack", 0.8),
            ("release", 80.0),
            ("knee", 3.0),
            ("makeup", 6.0),
        ],
    },
    Preset {
        name: "All Buttons Smash",
        tags: &["drums", "smash", "1176", "fet", "room"],
        params: &[
            ("mode", 1.0),
            ("threshold", -26.0),
            ("ratio", 20.0),
            ("attack", 0.3),
            ("release", 60.0),
            ("knee", 0.0),
            ("makeup", 12.0),
            ("mix", 0.6),
        ],
    },
    Preset {
        name: "NY Parallel Drums",
        tags: &["drums", "parallel", "smash", "punch"],
        params: &[
            ("mode", 0.0),
            ("threshold", -32.0),
            ("ratio", 8.0),
            ("attack", 1.0),
            ("release", 80.0),
            ("knee", 0.0),
            ("makeup", 12.0),
            ("mix", 0.4),
        ],
    },
    Preset {
        name: "Bass Control",
        tags: &["bass", "fet", "even"],
        params: &[
            ("mode", 1.0),
            ("threshold", -18.0),
            ("ratio", 8.0),
            ("attack", 3.0),
            ("release", 120.0),
            ("makeup", 5.0),
        ],
    },
    Preset {
        name: "Snare Snap",
        tags: &["snare", "drums", "punch", "transient"],
        params: &[
            ("mode", 0.0),
            ("threshold", -20.0),
            ("ratio", 4.0),
            ("attack", 20.0),
            ("release", 60.0),
            ("knee", 3.0),
            ("makeup", 4.0),
        ],
    },
    Preset {
        name: "Kick Punch",
        tags: &["kick", "drums", "punch"],
        params: &[
            ("mode", 0.0),
            ("threshold", -14.0),
            ("ratio", 5.0),
            ("attack", 15.0),
            ("release", 50.0),
            ("knee", 4.0),
            ("makeup", 3.0),
        ],
    },
];

/// Detector coefficients and the gain curve, shared by both channels.
#[derive(Clone, Copy, Default)]
struct Ballistics {
    curve: GainComputer,
    att: f32,
    /// Release after a short burst of reduction.
    rel_fast: f32,
    /// Release after sustained reduction (program dependence; equal to `rel_fast` in VCA).
    rel_slow: f32,
    /// How fast the "sustained" memory follows the reduction.
    memory: f32,
}

/// Per-channel detector state: gain reduction in dB (positive) and its slow memory.
#[derive(Clone, Copy, Default)]
struct Detector {
    red: f32,
    slow: f32,
}

impl Detector {
    #[inline]
    fn gain(&mut self, b: &Ballistics, level: f32) -> f32 {
        let target = -b.curve.gain_db(lin_to_db(level));
        let a = if target > self.red {
            b.att
        } else {
            let sustained = (self.slow / 12.0).clamp(0.0, 1.0);
            b.rel_fast + (b.rel_slow - b.rel_fast) * sustained
        };
        self.red = target + (self.red - target) * a;
        self.slow = self.red + (self.slow - self.red) * b.memory;
        db_to_lin(-self.red)
    }
}

/// Makeup gain smoothing, ms.
const GAIN_SMOOTH_MS: f32 = 10.0;

pub struct Compressor {
    sr: f32,
    fet: bool,
    threshold: f32,
    ratio: f32,
    attack: f32,
    release: f32,
    knee: f32,
    makeup_db: f32,
    auto_makeup: bool,
    mix: f32,
    link: bool,
    sc_hpf: f32,
    /// Output the filtered key the detector hears instead of the audio, to tune the filter.
    listen: bool,
    // Derived.
    ball: Ballistics,
    /// Linear makeup gain, smoothed per sample so automating it does not step per block.
    makeup: Smoother,
    saturation: f32,
    // State.
    det: [Detector; 2],
    sc: [Svf; 2],
    /// Last output (pre makeup), the FET mode's detector input.
    fb: [f32; 2],
    /// FET output-stage oversamplers and the dry path's delay to match them.
    os: [Oversampler; 2],
    dry: [[f32; DRY_LEN]; 2],
    pos: usize,
}

impl Compressor {
    pub fn new(sample_rate: f32) -> Self {
        let mut c = Self {
            sr: sample_rate,
            fet: false,
            threshold: -18.0,
            ratio: 4.0,
            attack: 10.0,
            release: 120.0,
            knee: 6.0,
            makeup_db: 0.0,
            auto_makeup: false,
            mix: 1.0,
            link: true,
            sc_hpf: 20.0,
            listen: false,
            ball: Ballistics::default(),
            makeup: Smoother::new(1.0, GAIN_SMOOTH_MS, sample_rate),
            saturation: 0.0,
            det: [Detector::default(); 2],
            sc: [Svf::default(), Svf::default()],
            fb: [0.0; 2],
            os: [Oversampler::new(2), Oversampler::new(2)],
            dry: [[0.0; DRY_LEN]; 2],
            pos: 0,
        };
        c.update();
        c.makeup.snap();
        c
    }

    fn update(&mut self) {
        let sr = self.sr;
        let mut curve = GainComputer {
            threshold_db: self.threshold,
            ratio: self.ratio,
            knee_db: self.knee,
        };
        let mut release = self.release;
        self.saturation = 0.0;
        let (mut rel_fast, mut rel_slow) = (release, release);
        if self.fet {
            let nearest = FET_RATIOS
                .iter()
                .copied()
                .min_by(|a, b| (a - self.ratio).abs().total_cmp(&(b - self.ratio).abs()))
                .unwrap_or(4.0);
            curve.ratio = nearest;
            self.saturation = 0.2;
            if self.ratio >= 19.5 {
                // All buttons in: hard knee, deeper bite, faster recovery, more distortion.
                curve.knee_db = 0.0;
                curve.threshold_db -= 4.0;
                release *= 0.6;
                self.saturation = 0.5;
            }
            rel_fast = release * 0.4;
            rel_slow = release * 2.0;
        }
        self.ball = Ballistics {
            curve,
            att: time_coeff(self.attack, sr),
            rel_fast: time_coeff(rel_fast, sr),
            rel_slow: time_coeff(rel_slow, sr),
            memory: time_coeff(800.0, sr),
        };
        let auto = if self.auto_makeup {
            -0.5 * curve.gain_db(0.0)
        } else {
            0.0
        };
        self.makeup.target = db_to_gain(self.makeup_db + auto);
        for f in &mut self.sc {
            f.set(self.sc_hpf, 0.0, sr);
        }
    }

    #[inline]
    fn saturate(amount: f32, x: f32) -> f32 {
        x + amount * ((x * 1.5).tanh() / 1.5 - x)
    }
}

impl Compressor {
    /// The compressor, detecting on `key` when given (a sidechain) or on its own signal.
    fn run(&mut self, left: &mut [f32], right: &mut [f32], key: Option<(&[f32], &[f32])>) {
        let b = self.ball;
        let (mix, sat) = (self.mix, self.saturation);
        let lat = self.latency();
        for (i, (l, r)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
            let (dl, dr) = match key {
                Some((a, b)) => (
                    a.get(i).copied().unwrap_or(0.0),
                    b.get(i).copied().unwrap_or(0.0),
                ),
                None if self.fet => (self.fb[0], self.fb[1]),
                None => (*l, *r),
            };
            let (hl, hr) = (self.sc[0].process(dl).high, self.sc[1].process(dr).high);
            let (kl, kr) = (hl.abs(), hr.abs());
            let (gl, gr) = if self.link {
                let g = self.det[0].gain(&b, kl.max(kr));
                (g, g)
            } else {
                (self.det[0].gain(&b, kl), self.det[1].gain(&b, kr))
            };
            let (wl, wr) = (*l * gl, *r * gr);
            self.fb = [wl, wr];
            let (mut dl, mut dr) = (*l, *r);
            let (wl, wr) = if sat > 0.0 {
                let (pos, back) = (self.pos, (self.pos + DRY_LEN - lat) % DRY_LEN);
                self.dry[0][pos] = dl;
                self.dry[1][pos] = dr;
                dl = self.dry[0][back];
                dr = self.dry[1][back];
                self.pos = (pos + 1) % DRY_LEN;
                (
                    self.os[0].process(wl, |v| Self::saturate(sat, v)),
                    self.os[1].process(wr, |v| Self::saturate(sat, v)),
                )
            } else {
                (wl, wr)
            };
            let makeup = self.makeup.next();
            *l = dl + (wl * makeup - dl) * mix;
            *r = dr + (wr * makeup - dr) * mix;
            if self.listen {
                (*l, *r) = (hl, hr);
            }
        }
    }
}

impl Effect for Compressor {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_oversampling_cap(&mut self, cap: Option<usize>) {
        let cap = cap.unwrap_or(4);
        for o in &mut self.os {
            o.set_cap(cap);
        }
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "mode" => self.fet = value >= 0.5,
            "threshold" => self.threshold = value.clamp(-60.0, 0.0),
            "ratio" => self.ratio = value.clamp(1.0, 20.0),
            "attack" => self.attack = value.clamp(0.05, 100.0),
            "release" => self.release = value.clamp(5.0, 2000.0),
            "knee" => self.knee = value.clamp(0.0, 24.0),
            "makeup" => self.makeup_db = value.clamp(0.0, 24.0),
            "auto_makeup" => self.auto_makeup = value >= 0.5,
            "mix" => self.mix = value.clamp(0.0, 1.0),
            "link" => self.link = value >= 0.5,
            "sc_hpf" => self.sc_hpf = value.clamp(20.0, 500.0),
            "sc_listen" => {
                self.listen = value >= 0.5;
                return;
            }
            "oversampling" => {
                let f = 1 << (value.round().clamp(0.0, 2.0) as usize);
                self.os.iter_mut().for_each(|o| o.set_factor(f));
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

    fn gain_reduction_db(&self) -> f32 {
        let red = self.det[0].red.max(self.det[1].red);
        if red.is_finite() {
            red.max(0.0)
        } else {
            0.0
        }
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
        self.det = [Detector::default(); 2];
        self.sc.iter_mut().for_each(Svf::reset);
        self.fb = [0.0; 2];
        self.os.iter_mut().for_each(Oversampler::reset);
        self.dry = [[0.0; DRY_LEN]; 2];
        self.makeup.snap();
    }

    fn latency(&self) -> usize {
        if self.saturation > 0.0 {
            self.os[0].latency()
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

    const SR: f32 = 48_000.0;

    /// Output peak in dB relative to input peak, over the last quarter of a 1 kHz sine.
    fn change_db(c: &mut Compressor, amp: f32) -> f32 {
        let n = 24_000;
        let mut l: Vec<f32> = (0..n)
            .map(|i| amp * (studio_dsp::TAU * 1000.0 * i as f32 / SR).sin())
            .collect();
        let mut r = l.clone();
        c.reset();
        c.process(&mut l, &mut r);
        assert!(l.iter().chain(r.iter()).all(|x| x.is_finite()));
        let peak = l[n * 3 / 4..].iter().fold(0f32, |m, x| m.max(x.abs()));
        lin_to_db(peak) - lin_to_db(amp)
    }

    #[test]
    fn reduces_loud_signal_by_ratio_and_leaves_quiet_alone() {
        let mut c = Compressor::new(SR);
        c.set_param("threshold", -20.0);
        c.set_param("ratio", 4.0);
        c.set_param("knee", 0.0);
        c.set_param("attack", 1.0);
        c.set_param("release", 200.0);
        // 12 dB over at ratio 4 -> 9 dB of reduction, and the meter says so.
        let gr = change_db(&mut c, db_to_lin(-8.0));
        assert!((gr + 9.0).abs() < 1.0, "{gr}");
        let meter = c.gain_reduction_db();
        assert!((meter - 9.0).abs() < 1.5, "{meter}");
        assert!(change_db(&mut c, db_to_lin(-30.0)).abs() < 0.1);
        assert!(c.gain_reduction_db() < 0.1);
        // FET all buttons on a hot signal: heavy reduction, finite, bounded.
        c.set_param("mode", 1.0);
        c.set_param("ratio", 20.0);
        c.set_param("makeup", 24.0);
        let gr = change_db(&mut c, 1.0);
        assert!(gr < 0.0 + 24.0 - 6.0, "{gr}");
    }

    #[test]
    fn fet_grit_is_oversampled_and_vca_has_no_latency() {
        let mut c = Compressor::new(SR);
        assert_eq!(c.latency(), 0);
        c.set_param("mode", 1.0);
        assert_eq!(c.latency(), 16);
        c.set_param("oversampling", 2.0);
        assert_eq!(c.latency(), 20);
        // Parallel at zero mix while gritty: the input, delayed by the reported latency.
        c.set_param("mix", 0.0);
        let x: Vec<f32> = (0..4800)
            .map(|i| 0.5 * (studio_dsp::TAU * 440.0 * i as f32 / SR).sin())
            .collect();
        let (mut l, mut r) = (x.clone(), x.clone());
        c.reset();
        c.process(&mut l, &mut r);
        let lat = c.latency();
        assert!((lat..x.len()).all(|i| (l[i] - x[i - lat]).abs() < 1e-6));
    }

    #[test]
    fn external_key_ducks_the_input() {
        let mut c = Compressor::new(SR);
        assert!(c.accepts_sidechain());
        c.set_param("threshold", -30.0);
        c.set_param("ratio", 10.0);
        c.set_param("knee", 0.0);
        c.set_param("attack", 1.0);
        let n = 9600;
        let tone = |amp: f32| -> Vec<f32> {
            (0..n)
                .map(|i| amp * (studio_dsp::TAU * 220.0 * i as f32 / SR).sin())
                .collect()
        };
        let quiet = 0.02; // -34 dB: under the threshold on its own
        let pk = |v: &[f32]| v[n / 2..].iter().fold(0f32, |m, x| m.max(x.abs()));
        for mode in [0.0, 1.0] {
            c.set_param("mode", mode);
            let lat = c.latency();
            // A silent key leaves it alone; a loud kick-like key ducks it hard.
            let (mut l, mut r) = (tone(quiet), tone(quiet));
            c.reset();
            c.process_sidechain(&mut l, &mut r, &vec![0.0; n], &vec![0.0; n]);
            assert!(
                (lin_to_db(pk(&l)) - lin_to_db(quiet)).abs() < 1.0,
                "mode {mode}"
            );
            let key = tone(0.8);
            let (mut l, mut r) = (tone(quiet), tone(quiet));
            c.reset();
            c.process_sidechain(&mut l, &mut r, &key, &key);
            let duck = lin_to_db(pk(&l)) - lin_to_db(quiet);
            assert!(duck < -15.0, "mode {mode} lat {lat}: {duck}");
        }
    }

    #[test]
    fn sc_listen_plays_the_filtered_key() {
        let wave = |f: f32, n: usize| -> Vec<f32> {
            (0..n)
                .map(|i| 0.5 * (studio_dsp::TAU * f * i as f32 / SR).sin())
                .collect()
        };
        let tail_peak = |v: &[f32]| v[4800..].iter().fold(0f32, |m, x| m.max(x.abs()));
        let listened = |f: f32| {
            let mut c = Compressor::new(SR);
            c.set_param("sc_hpf", 500.0);
            c.set_param("sc_listen", 1.0);
            let (mut l, mut r) = (wave(f, 9600), wave(f, 9600));
            c.process(&mut l, &mut r);
            tail_peak(&l)
        };
        // The high-passed key: lows are filtered out, highs pass at their level, uncompressed.
        assert!(listened(50.0) < 0.06, "{}", listened(50.0));
        assert!(
            (listened(5000.0) - 0.5).abs() < 0.03,
            "{}",
            listened(5000.0)
        );
        // With a sidechain, it is the key that is heard, not the input.
        let mut c = Compressor::new(SR);
        c.set_param("sc_listen", 1.0);
        let key = wave(1000.0, 9600);
        let (mut l, mut r) = (vec![0.0; 9600], vec![0.0; 9600]);
        c.process_sidechain(&mut l, &mut r, &key, &key);
        assert!((tail_peak(&l) - 0.5).abs() < 0.03);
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
