//! Opto Compressor: an optical leveling amplifier in the spirit of the LA-2A. The detector
//! (the input, or an external key) drives a light element whose glow a photocell reads: the
//! cell grabs in about 10 ms, gives back about half of the reduction within 100 ms and the
//! rest slowly, over half a second to several seconds, the longer and harder it was
//! squeezed (cell memory). The curve is a wide soft knee whose ratio rises with level; Limit
//! mode bites harder. Emphasis (R37) tilts the detector towards the highs, and a tube output
//! stage, oversampled 2x, adds a little colour. One knob for how much, one for how loud.

use studio_device::{db_to_gain, DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::follower::{
    db_to_lin, lin_to_db, time_coeff, Detect, EnvelopeFollower, GainComputer,
};
use studio_dsp::oversample::Oversampler;
use studio_dsp::saturate::{tanh_fast, tube};
use studio_dsp::{Biquad, OnePole, Smoother};

const MODES: &[&str] = &["Compress", "Limit"];
/// The 2x oversampler's latency plus room: the dry path's delay buffer.
const DRY_LEN: usize = 32;
/// Bias of the output tube (uneven halves, so even harmonics).
const TUBE_BIAS: f32 = 0.2;
/// Where the output stage runs out of swing (about +18 dBFS).
const RAIL: f32 = 8.0;
/// Share of the reduction the cell gives back quickly; the rest it gives back slowly.
const FAST_SHARE: f32 = 0.6;
/// Release of the fast share.
const FAST_RELEASE_MS: f32 = 60.0;
/// Release of the slow share: fresh cell, and fully "remembering" cell.
const SLOW_RELEASE_MS: (f32, f32) = (500.0, 5000.0);

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.opto",
    name: "Opto Compressor",
    role: DeviceRole::Effect,
    category: "Dynamics",
    description: "LA-2A-style optical leveler: smooth program-dependent two-stage release, gentle rising ratio, Limit mode, HF emphasis and a tube output stage.",
    params: &[
        ParamInfo::new("peak_reduction", "Peak Reduction", 0.0, 100.0, 40.0, Unit::Generic)
            .group("Compressor"),
        ParamInfo::choice("mode", "Mode", MODES, 0).group("Compressor"),
        ParamInfo::new("emphasis", "Emphasis", 0.0, 1.0, 0.0, Unit::Normal).group("Sidechain"),
        ParamInfo::new("gain", "Gain", 0.0, 40.0, 6.0, Unit::Db).group("Output"),
        ParamInfo::new("color", "Tube Color", 0.0, 1.0, 0.3, Unit::Normal).group("Output"),
        ParamInfo::new("mix", "Mix", 0.0, 1.0, 1.0, Unit::Normal).group("Output"),
    ],
};

static PRESETS: &[Preset] = &[
    Preset {
        name: "Vocal Leveling",
        tags: &["vocal", "leveling", "smooth", "la-2a"],
        params: &[
            ("peak_reduction", 50.0),
            ("mode", 0.0),
            ("emphasis", 0.3),
            ("gain", 8.0),
            ("color", 0.3),
        ],
    },
    Preset {
        name: "Limit Mode Vocals",
        tags: &["vocal", "limit", "upfront", "rock"],
        params: &[
            ("peak_reduction", 55.0),
            ("mode", 1.0),
            ("emphasis", 0.4),
            ("gain", 10.0),
            ("color", 0.4),
        ],
    },
    Preset {
        name: "Bass Smooth",
        tags: &["bass", "smooth", "even", "warm"],
        params: &[
            ("peak_reduction", 55.0),
            ("mode", 0.0),
            ("emphasis", 0.0),
            ("gain", 9.0),
            ("color", 0.5),
        ],
    },
    Preset {
        name: "Acoustic Guitar",
        tags: &["acoustic", "guitar", "leveling", "natural"],
        params: &[
            ("peak_reduction", 40.0),
            ("mode", 0.0),
            ("emphasis", 0.5),
            ("gain", 5.0),
            ("color", 0.2),
        ],
    },
    Preset {
        name: "Room Mic Squash",
        tags: &["drums", "room", "squash", "parallel"],
        params: &[
            ("peak_reduction", 85.0),
            ("mode", 1.0),
            ("emphasis", 0.2),
            ("gain", 18.0),
            ("color", 0.6),
            ("mix", 0.6),
        ],
    },
    Preset {
        name: "Bus Gentle",
        tags: &["bus", "glue", "gentle", "subtle", "master"],
        params: &[
            ("peak_reduction", 30.0),
            ("mode", 0.0),
            ("emphasis", 0.2),
            ("gain", 2.0),
            ("color", 0.15),
        ],
    },
    Preset {
        name: "Piano Leveler",
        tags: &["piano", "keys", "leveling", "smooth"],
        params: &[
            ("peak_reduction", 42.0),
            ("mode", 0.0),
            ("emphasis", 0.3),
            ("gain", 5.0),
            ("color", 0.25),
        ],
    },
    Preset {
        name: "Warm Tube Glow",
        tags: &["warm", "tube", "color", "saturation", "subtle"],
        params: &[
            ("peak_reduction", 25.0),
            ("mode", 0.0),
            ("gain", 6.0),
            ("color", 1.0),
        ],
    },
];

/// The photocell's state: the gain reduction (dB, positive) as a fast and a slow share, and
/// its memory of recent work (0..1), which slows the slow share's release.
#[derive(Clone, Copy, Default)]
struct Cell {
    fast: f32,
    slow: f32,
    memory: f32,
}

/// Per-channel filters and buffers.
struct Channel {
    emphasis: Biquad,
    os: Oversampler,
    dc: OnePole,
    dry: [f32; DRY_LEN],
}

impl Channel {
    fn new(sr: f32) -> Self {
        Self {
            emphasis: Biquad::new(),
            os: Oversampler::new(2),
            dc: OnePole::new(8.0, sr),
            dry: [0.0; DRY_LEN],
        }
    }

    fn reset(&mut self) {
        self.emphasis.reset();
        self.os.reset();
        self.dc.reset();
        self.dry = [0.0; DRY_LEN];
    }
}

pub struct Opto {
    sr: f32,
    peak_reduction: f32,
    limit: bool,
    emphasis: f32,
    gain_db: f32,
    color: f32,
    mix: f32,
    // Derived.
    /// The two stages of the static curve, in series: the ratio rises with level.
    curve: [GainComputer; 2],
    /// Linear output gain, smoothed per sample so automating it does not step per block.
    makeup: Smoother,
    /// Tube drive and its small-signal slope, so the colour does not change the level.
    drive: f32,
    norm: f32,
    att: f32,
    att_quick: f32,
    rel_fast: f32,
    mem_charge: f32,
    mem_discharge: f32,
    // State.
    /// The light element: how brightly the detector makes it glow.
    light: EnvelopeFollower,
    cell: Cell,
    ch: [Channel; 2],
    pos: usize,
}

impl Opto {
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate;
        let mut o = Self {
            sr,
            peak_reduction: 40.0,
            limit: false,
            emphasis: 0.0,
            gain_db: 6.0,
            color: 0.3,
            mix: 1.0,
            curve: [GainComputer::default(); 2],
            makeup: Smoother::new(1.0, 10.0, sr),
            drive: 1.0,
            norm: 1.0,
            att: time_coeff(10.0, sr),
            att_quick: time_coeff(3.0, sr),
            rel_fast: time_coeff(FAST_RELEASE_MS, sr),
            mem_charge: time_coeff(1500.0, sr),
            mem_discharge: time_coeff(6000.0, sr),
            light: EnvelopeFollower::new(1.0, 5.0, Detect::Rms, sr),
            cell: Cell::default(),
            ch: [Channel::new(sr), Channel::new(sr)],
            pos: 0,
        };
        o.update();
        o.makeup.snap();
        o
    }

    fn update(&mut self) {
        // Peak Reduction is the detector's gain: at 0 nothing reaches the knee, at 100 the
        // knee sits at -44 dB (RMS).
        let threshold = 6.0 - 0.5 * self.peak_reduction;
        self.curve = if self.limit {
            [
                GainComputer {
                    threshold_db: threshold,
                    ratio: 4.0,
                    knee_db: 10.0,
                },
                GainComputer {
                    threshold_db: threshold + 6.0,
                    ratio: 3.0,
                    knee_db: 8.0,
                },
            ]
        } else {
            [
                GainComputer {
                    threshold_db: threshold,
                    ratio: 2.5,
                    knee_db: 16.0,
                },
                GainComputer {
                    threshold_db: threshold + 10.0,
                    ratio: 1.6,
                    knee_db: 12.0,
                },
            ]
        };
        self.makeup.target = db_to_gain(self.gain_db);
        self.drive = 1.0 + 0.5 * self.color;
        let d = 1e-3;
        let slope =
            (tube(d * self.drive, TUBE_BIAS) - tube(-d * self.drive, TUBE_BIAS)) / (2.0 * d);
        self.norm = 1.0 / slope.max(1e-3);
        let shelf = 12.0 * self.emphasis;
        for c in &mut self.ch {
            c.emphasis.set_high_shelf(2500.0, 0.707, shelf, self.sr);
        }
    }

    /// Target reduction (dB, positive) for a detector level.
    #[inline]
    fn target(&self, level_db: f32) -> f32 {
        let g1 = self.curve[0].gain_db(level_db);
        let g2 = self.curve[1].gain_db(level_db + g1);
        -(g1 + g2)
    }

    /// Moves the photocell one sample towards `target` and returns the reduction in dB.
    #[inline]
    fn cell_step(&mut self, target: f32) -> f32 {
        let (fast, slow) = (FAST_SHARE * target, (1.0 - FAST_SHARE) * target);
        let c = &mut self.cell;
        // A bigger jump lights the panel harder and the cell grabs faster.
        let jump = ((fast - c.fast) / 4.0).clamp(0.0, 1.0);
        let att = self.att + (self.att_quick - self.att) * jump;
        let slow_ms = SLOW_RELEASE_MS.0 + (SLOW_RELEASE_MS.1 - SLOW_RELEASE_MS.0) * c.memory;
        let rel_slow = (-1000.0 / (slow_ms * self.sr)).exp();
        let a = if fast > c.fast { att } else { self.rel_fast };
        c.fast = fast + (c.fast - fast) * a;
        let a = if slow > c.slow { att } else { rel_slow };
        c.slow = slow + (c.slow - slow) * a;
        // The memory charges while the cell works (harder work, higher charge) and fades slowly.
        let m = (slow / 5.0).clamp(0.0, 1.0);
        let a = if m > c.memory {
            self.mem_charge
        } else {
            self.mem_discharge
        };
        c.memory = m + (c.memory - m) * a;
        c.fast + c.slow
    }

    /// The output stage: a biased tube blended in by `color`, inside rails that bound it.
    #[inline]
    fn stage(color: f32, drive: f32, norm: f32, v: f32) -> f32 {
        let t = tube(v * drive, TUBE_BIAS) * norm / drive;
        let y = v + color * (t - v);
        RAIL * tanh_fast(y / RAIL)
    }

    /// The compressor, detecting on `key` when given (a sidechain) or on the input.
    fn run(&mut self, left: &mut [f32], right: &mut [f32], key: Option<(&[f32], &[f32])>) {
        let (mix, color, drive, norm) = (self.mix, self.color, self.drive, self.norm);
        let lat = self.ch[0].os.latency();
        for (i, (l, r)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
            let (kl, kr) = match key {
                Some((a, b)) => (
                    a.get(i).copied().unwrap_or(0.0),
                    b.get(i).copied().unwrap_or(0.0),
                ),
                None => (*l, *r),
            };
            let kl = self.ch[0].emphasis.process(kl);
            let kr = self.ch[1].emphasis.process(kr);
            let k = if kl.abs() > kr.abs() { kl } else { kr };
            let level = lin_to_db(self.light.process(k));
            let red = self.cell_step(self.target(level));
            let g = db_to_lin(-red) * self.makeup.next();

            let (pos, back) = (self.pos, (self.pos + DRY_LEN - lat) % DRY_LEN);
            self.pos = (pos + 1) % DRY_LEN;
            for (c, s) in self.ch.iter_mut().zip([&mut *l, &mut *r]) {
                c.dry[pos] = *s;
                let dry = c.dry[back];
                let y = c.os.process(*s * g, |v| Self::stage(color, drive, norm, v));
                let y = c.dc.highpass(y);
                *s = dry + (y - dry) * mix;
            }
        }
    }
}

impl Effect for Opto {
    fn gain_reduction_db(&self) -> f32 {
        let red = self.cell.fast + self.cell.slow;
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
            "peak_reduction" => self.peak_reduction = value.clamp(0.0, 100.0),
            "mode" => self.limit = value >= 0.5,
            "emphasis" => self.emphasis = value.clamp(0.0, 1.0),
            "gain" => self.gain_db = value.clamp(0.0, 40.0),
            "color" => self.color = value.clamp(0.0, 1.0),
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
        self.light.reset();
        self.cell = Cell::default();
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

    fn tone(amp: f32, freq: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (studio_dsp::TAU * freq * i as f32 / SR).sin())
            .collect()
    }

    fn peak(v: &[f32]) -> f32 {
        v.iter().fold(0f32, |m, x| m.max(x.abs()))
    }

    /// A clean, unity-gain opto at the given settings.
    fn opto(pr: f32, mode: f32) -> Opto {
        let mut o = Opto::new(SR);
        o.set_param("peak_reduction", pr);
        o.set_param("mode", mode);
        o.set_param("gain", 0.0);
        o.set_param("color", 0.0);
        o
    }

    /// Gain change in dB over the last quarter of half a second of a 1 kHz tone at `amp`.
    fn change_db(o: &mut Opto, amp: f32) -> f32 {
        let x = tone(amp, 1000.0, 24_000);
        let (mut l, mut r) = (x.clone(), x.clone());
        o.reset();
        o.process(&mut l, &mut r);
        assert!(l.iter().chain(&r).all(|v| v.is_finite()));
        lin_to_db(peak(&l[18_000..])) - lin_to_db(amp)
    }

    /// Reduction (dB) at the end of `on` samples of a loud tone, then its value after each
    /// of `probes` samples of silence.
    fn release(o: &mut Opto, on: usize, probes: &[usize]) -> (f32, Vec<f32>) {
        o.reset();
        let (mut l, mut r) = (tone(0.5, 1000.0, on), tone(0.5, 1000.0, on));
        o.process(&mut l, &mut r);
        let red0 = o.cell.fast + o.cell.slow;
        let mut out = Vec::new();
        let mut done = 0;
        for &p in probes {
            let (mut l, mut r) = (vec![0.0; p - done], vec![0.0; p - done]);
            o.process(&mut l, &mut r);
            done = p;
            out.push((o.cell.fast + o.cell.slow) / red0);
        }
        (red0, out)
    }

    #[test]
    fn more_peak_reduction_reduces_more_and_limit_beats_compress() {
        let amp = 0.5;
        let reds: Vec<f32> = [0.0, 30.0, 60.0, 90.0]
            .iter()
            .map(|&pr| -change_db(&mut opto(pr, 0.0), amp))
            .collect();
        eprintln!("reduction by peak_reduction 0/30/60/90: {reds:?}");
        assert!(reds[0].abs() < 0.5, "{reds:?}");
        assert!(reds.windows(2).all(|w| w[1] > w[0] + 1.0), "{reds:?}");

        let comp = -change_db(&mut opto(60.0, 0.0), amp);
        let lim = -change_db(&mut opto(60.0, 1.0), amp);
        eprintln!("compress {comp} dB vs limit {lim} dB");
        assert!(lim > comp + 2.0, "{comp} {lim}");

        // A quiet signal passes untouched.
        let quiet = change_db(&mut opto(40.0, 0.0), 0.01);
        assert!(quiet.abs() < 0.3, "{quiet}");
    }

    #[test]
    fn release_is_two_stage_and_remembers() {
        let mut o = opto(80.0, 0.0);
        let (red0, left) = release(&mut o, 14_400, &[2_400, 4_800, 9_600, 28_800]);
        eprintln!("two-stage: {red0} dB, remaining at 50/100/200/600 ms: {left:?}");
        assert!(red0 > 8.0, "{red0}");
        // Half comes back quickly...
        assert!(left[2] < 0.5, "{left:?}");
        // ...the rest slowly.
        assert!(left[3] > 0.2, "{left:?}");
        let fast_rate = (1.0 - left[2]) / 0.2;
        let slow_rate = (left[2] - left[3]) / 0.4;
        assert!(fast_rate > 4.0 * slow_rate, "{fast_rate} {slow_rate}");

        // Longer compression, slower recovery.
        let probes = [19_200];
        let (_, short) = release(&mut o, 2_400, &probes);
        let (_, long) = release(&mut o, 28_800, &probes);
        eprintln!("remaining 400 ms after 50 ms: {short:?}, after 600 ms: {long:?}");
        assert!(long[0] > short[0] * 1.3, "{short:?} {long:?}");
    }

    #[test]
    fn sidechain_key_ducks() {
        let n = 24_000;
        let x = tone(0.05, 220.0, n);
        let key = tone(0.7, 1000.0, n);
        let mut o = opto(60.0, 0.0);
        let (mut l, mut r) = (x.clone(), x.clone());
        o.process(&mut l, &mut r);
        let plain = peak(&l[18_000..]);
        o.reset();
        let (mut l, mut r) = (x.clone(), x.clone());
        o.process_sidechain(&mut l, &mut r, &key, &key);
        let keyed = peak(&l[18_000..]);
        let duck = lin_to_db(plain) - lin_to_db(keyed);
        eprintln!("key ducks by {duck} dB");
        assert!(o.accepts_sidechain());
        assert!(duck > 6.0, "{duck}");
    }

    #[test]
    fn mix_zero_is_dry_delayed_and_color_adds_harmonics() {
        let x = tone(0.5, 220.0, 9_600);
        let mut o = Opto::new(SR);
        o.set_param("mix", 0.0);
        let lat = o.latency();
        assert_eq!(lat, 16);
        let (mut l, mut r) = (x.clone(), x.clone());
        o.process(&mut l, &mut r);
        assert!((lat..x.len()).all(|i| (l[i] - x[i - lat]).abs() < 1e-6));

        // Second harmonic relative to the fundamental, with and without the tube.
        let bin = |v: &[f32], f: f32| {
            let (mut re, mut im) = (0.0f32, 0.0f32);
            let half = &v[v.len() / 2..];
            for (i, s) in half.iter().enumerate() {
                let p = studio_dsp::TAU * f * i as f32 / SR;
                re += s * p.cos();
                im += s * p.sin();
            }
            (re * re + im * im).sqrt()
        };
        let mut h2 = Vec::new();
        for c in [0.0, 1.0] {
            let mut o = opto(0.0, 0.0);
            o.set_param("gain", 6.0);
            o.set_param("color", c);
            let (mut l, mut r) = (x.clone(), x.clone());
            o.process(&mut l, &mut r);
            h2.push(bin(&l, 440.0) / bin(&l, 220.0));
        }
        eprintln!("2nd harmonic ratio, color 0 vs 1: {h2:?}");
        assert!(h2[1] > 10.0 * h2[0] && h2[1] > 0.01, "{h2:?}");
    }

    #[test]
    fn finite_and_bounded_at_extremes() {
        let x = tone(0.9, 110.0, 24_000);
        for mode in [0.0, 1.0] {
            for color in [0.0, 1.0] {
                for pr in [0.0, 100.0] {
                    let mut o = Opto::new(SR);
                    o.set_param("mode", mode);
                    o.set_param("color", color);
                    o.set_param("peak_reduction", pr);
                    o.set_param("gain", 40.0);
                    o.set_param("emphasis", 1.0);
                    let (mut l, mut r) = (x.clone(), x.clone());
                    o.process(&mut l, &mut r);
                    let p = peak(&l);
                    assert!(p.is_finite() && p <= 1.5 * RAIL, "{mode} {color} {pr}: {p}");
                    let (mut l, mut r) = (vec![0.0; 4800], vec![0.0; 4800]);
                    o.reset();
                    o.process(&mut l, &mut r);
                    assert!(peak(&l) < 1e-6);
                }
            }
        }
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
