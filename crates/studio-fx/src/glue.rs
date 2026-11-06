//! Glue Compressor: a stereo bus compressor in the spirit of the SSL G-bus. Feed-forward,
//! always stereo-linked, stepped ratio / attack / release with a program-dependent Auto
//! release, a sidechain high-pass so the kick doesn't pump the mix, a parallel mix and an
//! optional subtle VCA colour (oversampled 2x; the dry path is delayed to match). Keyable
//! from another track: the key, through the same high-pass, drives the detector.

use studio_device::{db_to_gain, DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::follower::{db_to_lin, lin_to_db, time_coeff, GainComputer};
use studio_dsp::oversample::Oversampler;
use studio_dsp::saturate::tanh_fast;
use studio_dsp::{OnePole, Smoother, Svf};

const RATIOS: &[&str] = &["2:1", "4:1", "10:1"];
const RATIO_VALUES: [f32; 3] = [2.0, 4.0, 10.0];
const ATTACKS: &[&str] = &["0.1 ms", "0.3 ms", "1 ms", "3 ms", "10 ms", "30 ms"];
const ATTACK_MS: [f32; 6] = [0.1, 0.3, 1.0, 3.0, 10.0, 30.0];
const RELEASES: &[&str] = &["0.1 s", "0.3 s", "0.6 s", "1.2 s", "Auto"];
const RELEASE_MS: [f32; 4] = [100.0, 300.0, 600.0, 1200.0];
const SC_HPF: &[&str] = &["Off", "60 Hz", "90 Hz", "150 Hz"];
const SC_HPF_HZ: [f32; 4] = [0.0, 60.0, 90.0, 150.0];
/// The G-bus knee is fairly hard; a few dB of rounding keeps it from clicking in.
const KNEE_DB: f32 = 3.0;
/// Auto release: the fast detector recovers in this time after transients...
const AUTO_FAST_MS: f32 = 80.0;
/// ...the slow one charges this slowly, so only sustained reduction reaches it...
const AUTO_CHARGE_MS: f32 = 400.0;
/// ...and recovers this slowly once it has.
const AUTO_SLOW_MS: f32 = 1500.0;
/// The oversampler's 2x latency plus room: the dry path's delay buffer.
const DRY_LEN: usize = 32;

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.glue",
    name: "Glue Compressor",
    role: DeviceRole::Effect,
    category: "Dynamics",
    description: "SSL G-bus style stereo bus compressor: stepped ratio, attack and release with program-dependent Auto, sidechain high-pass, parallel mix and subtle VCA colour.",
    params: &[
        ParamInfo::new("threshold", "Threshold", -40.0, 0.0, -12.0, Unit::Db).group("Compressor"),
        ParamInfo::choice("ratio", "Ratio", RATIOS, 1).group("Compressor"),
        ParamInfo::choice("attack", "Attack", ATTACKS, 4).group("Compressor"),
        ParamInfo::choice("release", "Release", RELEASES, 4).group("Compressor"),
        ParamInfo::choice("sc_hpf", "SC High-Pass", SC_HPF, 0).group("Sidechain"),
        ParamInfo::new("makeup", "Makeup", 0.0, 24.0, 0.0, Unit::Db).group("Output"),
        ParamInfo::new("drive", "Drive", 0.0, 1.0, 0.0, Unit::Normal).group("Output"),
        ParamInfo::new("mix", "Mix", 0.0, 1.0, 1.0, Unit::Normal).group("Output"),
    ],
};

static PRESETS: &[Preset] = &[
    Preset {
        name: "Drum Bus Glue",
        tags: &["drums", "bus", "glue", "punch"],
        params: &[
            ("threshold", -18.0),
            ("ratio", 1.0),
            ("attack", 4.0),
            ("release", 4.0),
            ("sc_hpf", 2.0),
            ("makeup", 4.0),
            ("drive", 0.2),
        ],
    },
    Preset {
        name: "Mix Bus 2:1",
        tags: &["master", "mix bus", "glue", "subtle"],
        params: &[
            ("threshold", -10.0),
            ("ratio", 0.0),
            ("attack", 5.0),
            ("release", 4.0),
            ("sc_hpf", 1.0),
            ("makeup", 2.0),
        ],
    },
    Preset {
        name: "Piano Smooth",
        tags: &["piano", "keys", "smooth", "subtle"],
        params: &[
            ("threshold", -16.0),
            ("ratio", 0.0),
            ("attack", 5.0),
            ("release", 2.0),
            ("makeup", 2.5),
        ],
    },
    Preset {
        name: "Parallel Smash",
        tags: &["drums", "parallel", "smash", "aggressive"],
        params: &[
            ("threshold", -34.0),
            ("ratio", 2.0),
            ("attack", 0.0),
            ("release", 0.0),
            ("makeup", 14.0),
            ("drive", 0.6),
            ("mix", 0.4),
        ],
    },
    Preset {
        name: "Vocal Bus",
        tags: &["vocal", "bus", "glue", "leveling"],
        params: &[
            ("threshold", -18.0),
            ("ratio", 1.0),
            ("attack", 3.0),
            ("release", 4.0),
            ("sc_hpf", 3.0),
            ("makeup", 4.0),
        ],
    },
    Preset {
        name: "Room Crush",
        tags: &["drums", "room", "smash", "pump"],
        params: &[
            ("threshold", -30.0),
            ("ratio", 2.0),
            ("attack", 1.0),
            ("release", 1.0),
            ("makeup", 12.0),
            ("drive", 0.4),
        ],
    },
    Preset {
        name: "Bass Bus Even",
        tags: &["bass", "bus", "even"],
        params: &[
            ("threshold", -20.0),
            ("ratio", 1.0),
            ("attack", 3.0),
            ("release", 2.0),
            ("makeup", 4.0),
            ("drive", 0.3),
        ],
    },
    Preset {
        name: "Master Pump",
        tags: &["master", "edm", "pump", "punch"],
        params: &[
            ("threshold", -16.0),
            ("ratio", 1.0),
            ("attack", 5.0),
            ("release", 0.0),
            ("makeup", 3.0),
        ],
    },
    Preset {
        name: "Acoustic Glue",
        tags: &["acoustic", "guitar", "glue", "subtle"],
        params: &[
            ("threshold", -14.0),
            ("ratio", 0.0),
            ("attack", 4.0),
            ("release", 1.0),
            ("sc_hpf", 1.0),
            ("makeup", 2.0),
        ],
    },
];

/// Gain-reduction detector (positive dB of reduction), shared by both channels.
#[derive(Clone, Copy, Default)]
struct Detector {
    /// Fast path: attack and the chosen release (or the Auto fast release).
    fast: f32,
    /// Auto's slow path: charges only under sustained reduction, recovers slowly.
    slow: f32,
}

#[derive(Clone, Copy, Default)]
struct Ballistics {
    curve: GainComputer,
    att: f32,
    rel: f32,
    auto: bool,
    charge: f32,
    rel_slow: f32,
}

impl Detector {
    /// Reduction in dB for a detector level (linear).
    #[inline]
    fn step(&mut self, b: &Ballistics, level: f32) -> f32 {
        let target = -b.curve.gain_db(lin_to_db(level));
        let a = if target > self.fast { b.att } else { b.rel };
        self.fast = target + (self.fast - target) * a;
        if !b.auto {
            return self.fast;
        }
        let a = if target > self.slow {
            b.charge
        } else {
            b.rel_slow
        };
        self.slow = target + (self.slow - target) * a;
        self.fast.max(self.slow)
    }

    fn reduction(&self, auto: bool) -> f32 {
        if auto {
            self.fast.max(self.slow)
        } else {
            self.fast
        }
    }
}

/// The VCA colour: blends towards a slightly asymmetric soft saturation.
#[inline]
fn colour(drive: f32, x: f32) -> f32 {
    let k = 1.0 + 2.0 * drive;
    let b = 0.2 * drive;
    let sat = (tanh_fast(k * x + b) - tanh_fast(b)) / k;
    x + drive * (sat - x)
}

struct Channel {
    sc: Svf,
    os: Oversampler,
    dc: OnePole,
    dry: [f32; DRY_LEN],
    pos: usize,
}

impl Channel {
    fn new(sr: f32) -> Self {
        Self {
            sc: Svf::default(),
            os: Oversampler::new(2),
            dc: OnePole::new(5.0, sr),
            dry: [0.0; DRY_LEN],
            pos: 0,
        }
    }

    fn reset(&mut self) {
        self.sc.reset();
        self.os.reset();
        self.dc.reset();
        self.dry = [0.0; DRY_LEN];
        self.pos = 0;
    }
}

pub struct Glue {
    sr: f32,
    threshold: f32,
    ratio: usize,
    attack: usize,
    /// Index into [`RELEASE_MS`], or past it for Auto.
    release: usize,
    sc_hpf: usize,
    /// Linear makeup gain, smoothed per sample so automating it does not step per block.
    makeup: Smoother,
    drive: f32,
    mix: f32,
    ball: Ballistics,
    det: Detector,
    ch: [Channel; 2],
}

impl Glue {
    pub fn new(sample_rate: f32) -> Self {
        let mut g = Self {
            sr: sample_rate,
            threshold: -12.0,
            ratio: 1,
            attack: 4,
            release: 4,
            sc_hpf: 0,
            makeup: Smoother::new(1.0, 10.0, sample_rate),
            drive: 0.0,
            mix: 1.0,
            ball: Ballistics::default(),
            det: Detector::default(),
            ch: [Channel::new(sample_rate), Channel::new(sample_rate)],
        };
        g.update();
        g
    }

    fn update(&mut self) {
        let sr = self.sr;
        let auto = self.release >= RELEASE_MS.len();
        let rel_ms = if auto {
            AUTO_FAST_MS
        } else {
            RELEASE_MS[self.release]
        };
        self.ball = Ballistics {
            curve: GainComputer {
                threshold_db: self.threshold,
                ratio: RATIO_VALUES[self.ratio],
                knee_db: KNEE_DB,
            },
            att: time_coeff(ATTACK_MS[self.attack], sr),
            rel: time_coeff(rel_ms, sr),
            auto,
            charge: time_coeff(AUTO_CHARGE_MS, sr),
            rel_slow: time_coeff(AUTO_SLOW_MS, sr),
        };
        let hz = SC_HPF_HZ[self.sc_hpf];
        if hz > 0.0 {
            for c in &mut self.ch {
                c.sc.set(hz, 0.0, sr);
            }
        }
    }
}

#[inline]
fn index(value: f32, len: usize) -> usize {
    value.round().clamp(0.0, (len - 1) as f32) as usize
}

impl Glue {
    /// The compressor, detecting on `key` when given (a sidechain) or on the input.
    fn run(&mut self, left: &mut [f32], right: &mut [f32], key: Option<(&[f32], &[f32])>) {
        let b = self.ball;
        let (mix, drive) = (self.mix, self.drive);
        let hpf = self.sc_hpf > 0;
        let lat = self.ch[0].os.latency();
        let [cl, cr] = &mut self.ch;
        for (i, (l, r)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
            let (xl, xr) = (*l, *r);
            let (kl, kr) = match key {
                Some((a, b)) => (
                    a.get(i).copied().unwrap_or(0.0),
                    b.get(i).copied().unwrap_or(0.0),
                ),
                None => (xl, xr),
            };
            let (kl, kr) = if hpf {
                (cl.sc.process(kl).high, cr.sc.process(kr).high)
            } else {
                (kl, kr)
            };
            let g = db_to_lin(-self.det.step(&b, kl.abs().max(kr.abs()))) * self.makeup.next();
            for (c, x, out) in [(&mut *cl, xl, &mut *l), (&mut *cr, xr, &mut *r)] {
                c.dry[c.pos] = x;
                let dry = c.dry[(c.pos + DRY_LEN - lat) % DRY_LEN];
                c.pos = (c.pos + 1) % DRY_LEN;
                let wet = c.dc.highpass(c.os.process(x * g, |v| colour(drive, v)));
                *out = dry + (wet - dry) * mix;
            }
        }
    }
}

impl Effect for Glue {
    fn gain_reduction_db(&self) -> f32 {
        let red = self.det.reduction(self.ball.auto);
        if red.is_finite() {
            red.max(0.0)
        } else {
            0.0
        }
    }

    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        match id {
            "threshold" => self.threshold = value.clamp(-40.0, 0.0),
            "ratio" => self.ratio = index(value, RATIOS.len()),
            "attack" => self.attack = index(value, ATTACKS.len()),
            "release" => self.release = index(value, RELEASES.len()),
            "sc_hpf" => self.sc_hpf = index(value, SC_HPF.len()),
            "makeup" => self.makeup.target = db_to_gain(value.clamp(0.0, 24.0)),
            "drive" => self.drive = value.clamp(0.0, 1.0),
            "mix" => self.mix = value.clamp(0.0, 1.0),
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
        self.det = Detector::default();
        self.ch.iter_mut().for_each(Channel::reset);
        self.makeup.snap();
    }

    fn latency(&self) -> usize {
        self.ch[0].os.latency()
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn sine(n: usize, amp: f32) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (studio_dsp::TAU * 1000.0 * i as f32 / SR).sin())
            .collect()
    }

    fn run(g: &mut Glue, input: &[f32]) -> Vec<f32> {
        let (mut l, mut r) = (input.to_vec(), input.to_vec());
        g.reset();
        g.process(&mut l, &mut r);
        assert!(l.iter().chain(r.iter()).all(|x| x.is_finite()));
        l
    }

    /// Output peak relative to input peak in dB, over the last quarter of a 0.5 s sine.
    fn change_db(g: &mut Glue, amp: f32) -> f32 {
        let y = run(g, &sine(24_000, amp));
        let peak = y[18_000..].iter().fold(0f32, |m, x| m.max(x.abs()));
        lin_to_db(peak) - lin_to_db(amp)
    }

    #[test]
    fn four_to_one_reduces_by_ratio_and_quiet_is_untouched() {
        let mut g = Glue::new(SR);
        g.set_param("threshold", -20.0);
        g.set_param("ratio", 1.0);
        g.set_param("attack", 0.0);
        g.set_param("release", 3.0);
        // 12 dB over at 4:1 -> 9 dB of reduction.
        let gr = change_db(&mut g, db_to_lin(-8.0));
        assert!((gr + 9.0).abs() < 1.0, "{gr}");
        // 10:1 bites harder.
        g.set_param("ratio", 2.0);
        let gr10 = change_db(&mut g, db_to_lin(-8.0));
        assert!((gr10 + 10.8).abs() < 1.0, "{gr10}");
        // Well under threshold: untouched.
        g.set_param("ratio", 1.0);
        assert!(change_db(&mut g, db_to_lin(-30.0)).abs() < 0.05);
    }

    #[test]
    fn auto_release_recovers_faster_after_a_short_burst() {
        // Samples, after the burst ends, until the reduction is back under 1 dB.
        let recovery = |burst: usize| {
            let mut g = Glue::new(SR);
            g.set_param("threshold", -30.0);
            g.set_param("ratio", 2.0);
            g.set_param("attack", 2.0);
            g.set_param("release", 4.0);
            let mut x = sine(burst, 0.8);
            x.resize(48_000, 0.0);
            let (mut l, mut r) = (x.clone(), x);
            g.reset();
            let mut n = 0;
            for (i, (a, b)) in l.chunks_mut(64).zip(r.chunks_mut(64)).enumerate() {
                g.process(a, b);
                if i * 64 >= burst && g.det.reduction(g.ball.auto) > 1.0 {
                    n = i * 64 - burst;
                }
            }
            n
        };
        let (short, long) = (recovery(960), recovery(12_000));
        assert!(short * 2 < long, "short {short} long {long}");
    }

    #[test]
    fn bounded_at_extremes_and_mix_zero_is_dry() {
        let x = sine(9_600, 1.0);
        let mut g = Glue::new(SR);
        for ratio in 0..3 {
            for release in 0..5 {
                g.set_param("ratio", ratio as f32);
                g.set_param("release", release as f32);
                g.set_param("attack", 0.0);
                g.set_param("threshold", 0.0);
                g.set_param("makeup", 24.0);
                g.set_param("drive", 1.0);
                g.set_param("sc_hpf", 3.0);
                let y = run(&mut g, &x);
                let peak = y.iter().fold(0f32, |m, v| m.max(v.abs()));
                assert!(peak <= 16.0, "ratio {ratio} release {release}: {peak}");
            }
        }

        // Drive adds harmonics only when asked for.
        let mut g = Glue::new(SR);
        g.set_param("threshold", 0.0);
        g.set_param("drive", 1.0);
        let y = run(&mut g, &sine(9_600, 0.5));
        let lat = g.latency();
        let clean = sine(9_600, 0.5);
        let err = (4_800..9_600).fold(0f32, |m, i| m.max((y[i] - clean[i - lat]).abs()));
        assert!(err > 0.01, "{err}");

        g.set_param("mix", 0.0);
        g.set_param("threshold", -40.0);
        assert!(lat > 0);
        let y = run(&mut g, &x);
        assert!((lat..x.len()).all(|i| (y[i] - x[i - lat]).abs() < 1e-6));
    }

    #[test]
    fn external_key_pumps_the_bus() {
        let mut g = Glue::new(SR);
        assert!(g.accepts_sidechain());
        g.set_param("threshold", -30.0);
        g.set_param("ratio", 2.0); // 10:1
        g.set_param("attack", 0.0);
        let n = 9_600;
        let quiet = sine(n, 0.02); // -34 dB, under the threshold on its own
        let pk = |v: &[f32]| v[n / 2..].iter().fold(0f32, |m, x| m.max(x.abs()));
        let keyed = |g: &mut Glue, key: &[f32]| {
            let (mut l, mut r) = (quiet.clone(), quiet.clone());
            g.reset();
            g.process_sidechain(&mut l, &mut r, key, key);
            20.0 * (pk(&l) / 0.02).log10()
        };
        assert!(keyed(&mut g, &vec![0.0; n]).abs() < 1.0);
        assert!(keyed(&mut g, &sine(n, 0.8)) < -15.0);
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
