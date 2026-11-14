//! Linear-phase EQ: six bands (bell, shelves, low and high cuts, notch) whose combined magnitude
//! response is turned into a symmetric FIR filter. Every frequency is delayed by the same
//! amount, so the EQ moves no transients and bends no phase, at the cost of half the FIR's
//! length in latency, which the effect reports.
//!
//! The band magnitudes come from the same RBJ biquads the minimum-phase EQs use. They are
//! sampled on the FFT grid, inverse transformed to a zero-phase impulse response, shifted to a
//! causal one and tapered with a Blackman window. The FIR is 1024 taps at 48 kHz and grows with
//! the sample rate so its resolution in Hz stays the same. After a parameter changes, the new
//! kernel crossfades in over [`FADE`] samples (the old and new filters are mixed, which is exact
//! for linear filters), so knob moves do not zipper. Processing is direct convolution over a
//! doubled ring buffer and never allocates.

use studio_device::{db_to_gain, DeviceInfo, DeviceRole, Effect, ParamInfo, Preset, Unit};
use studio_dsp::biquad::{Coeffs, Shape};
use studio_dsp::fft::{Complex, FftPlan};
use studio_dsp::onepole::Smoother;

/// FIR length at 48 kHz: 1024 taps resolve about 47 Hz.
const BASE_TAPS: usize = 1024;
const BANDS: usize = 6;
/// Lowest magnitude the kernel design uses, so a cut never produces a non-finite gain.
const FLOOR_DB: f32 = -120.0;
/// Samples over which a changed kernel crossfades in.
const FADE: usize = 256;
/// Smoothing time of the output trim, in ms.
const SMOOTH_MS: f32 = 20.0;

/// Power-up band settings; they match the defaults in [`INFO`].
const DEFAULT_TYPES: [usize; BANDS] = [3, 0, 0, 0, 0, 2];
const DEFAULT_FREQS: [f32; BANDS] = [40.0, 250.0, 1000.0, 4000.0, 8000.0, 12_000.0];
const DEFAULT_Q: [f32; BANDS] = [0.71, 1.0, 1.0, 1.0, 1.0, 0.71];

const TYPES: &[&str] = &[
    "Bell",
    "Low Shelf",
    "High Shelf",
    "Low Cut",
    "High Cut",
    "Notch",
];
const SHAPES: [Shape; 6] = [
    Shape::Peak,
    Shape::LowShelf,
    Shape::HighShelf,
    Shape::HighPass,
    Shape::LowPass,
    Shape::Notch,
];

macro_rules! band_params {
    ($(($n:literal, $ty:literal, $freq:literal, $q:literal)),*) => {
        &[
            $(
                ParamInfo::new(concat!("b", $n, "_on"), "On", 0.0, 1.0, 0.0, Unit::Toggle)
                    .group(concat!("Band ", $n)),
                ParamInfo::choice(concat!("b", $n, "_type"), "Type", TYPES, $ty)
                    .group(concat!("Band ", $n)),
                ParamInfo::new(concat!("b", $n, "_freq"), "Freq", 20.0, 20_000.0, $freq, Unit::Hz)
                    .group(concat!("Band ", $n)),
                ParamInfo::new(concat!("b", $n, "_gain"), "Gain", -24.0, 24.0, 0.0, Unit::Db)
                    .group(concat!("Band ", $n)),
                ParamInfo::new(concat!("b", $n, "_q"), "Q", 0.1, 30.0, $q, Unit::Generic)
                    .group(concat!("Band ", $n)),
            )*
            ParamInfo::new("output", "Output", -24.0, 24.0, 0.0, Unit::Db).group("Output"),
        ]
    };
}

pub static INFO: DeviceInfo = DeviceInfo {
    kind: "fx.linear_eq",
    name: "Linear EQ",
    role: DeviceRole::Effect,
    category: "EQ",
    description: "Six-band linear-phase EQ: bells, shelves, cuts and a notch with no phase shift, at the cost of a fixed latency (half the FIR length).",
    params: band_params![
        ("1", 3, 40.0, 0.71),
        ("2", 0, 250.0, 1.0),
        ("3", 0, 1000.0, 1.0),
        ("4", 0, 4000.0, 1.0),
        ("5", 0, 8000.0, 1.0),
        ("6", 2, 12_000.0, 0.71)
    ],
};

static PRESETS: &[Preset] = &[
    Preset {
        name: "Linear Rumble Cut",
        tags: &["master", "clean", "low cut", "phase"],
        params: &[
            ("b1_on", 1.0),
            ("b1_type", 3.0),
            ("b1_freq", 40.0),
            ("b1_q", 0.71),
        ],
    },
    Preset {
        name: "Linear Mud Cut",
        tags: &["surgical", "clean", "mud", "phase"],
        params: &[
            ("b3_on", 1.0),
            ("b3_freq", 300.0),
            ("b3_gain", -3.0),
            ("b3_q", 1.4),
        ],
    },
    Preset {
        name: "Linear Presence",
        tags: &["vocal", "clarity", "presence", "phase"],
        params: &[
            ("b4_on", 1.0),
            ("b4_freq", 3200.0),
            ("b4_gain", 2.5),
            ("b4_q", 1.1),
            ("b1_on", 1.0),
            ("b1_type", 3.0),
            ("b1_freq", 90.0),
        ],
    },
    Preset {
        name: "Linear Sub Tame",
        tags: &["low end", "surgical", "phase", "subtle"],
        params: &[
            ("b2_on", 1.0),
            ("b2_freq", 60.0),
            ("b2_gain", -2.0),
            ("b2_q", 0.9),
        ],
    },
    Preset {
        name: "Linear Hiss Filter",
        tags: &["repair", "noise", "high cut", "phase"],
        params: &[
            ("b5_on", 1.0),
            ("b5_type", 4.0),
            ("b5_freq", 12_000.0),
            ("b5_q", 0.71),
        ],
    },
    Preset {
        name: "Linear Air",
        tags: &["master", "air", "polish", "phase"],
        params: &[
            ("b6_on", 1.0),
            ("b6_type", 2.0),
            ("b6_freq", 12_000.0),
            ("b6_gain", 2.0),
            ("b3_on", 1.0),
            ("b3_freq", 2500.0),
            ("b3_gain", -1.5),
            ("b3_q", 0.7),
        ],
    },
];

/// FIR length for a sample rate: `BASE_TAPS` at 48 kHz, doubled per doubling of the rate.
fn taps_for(sample_rate: f32) -> usize {
    let scaled = (BASE_TAPS as f32 * sample_rate / 48_000.0).round() as usize;
    scaled.max(BASE_TAPS).next_power_of_two()
}

#[derive(Clone, Copy)]
struct Band {
    on: bool,
    shape: usize,
    freq: f32,
    gain: f32,
    q: f32,
}

pub struct LinearEq {
    sr: f32,
    taps: usize,
    bands: [Band; BANDS],
    output: Smoother,
    plan: FftPlan,
    /// Scratch spectrum for the design; `taps` complex bins.
    spec: Vec<Complex>,
    /// Scratch zero-phase impulse response, `taps` long.
    ir: Vec<f32>,
    /// The current FIR, stored reversed so `dot(window, kernel)` is one convolution sum.
    kernel: Vec<f32>,
    /// The filter being faded out (equal to `kernel` when no crossfade is running).
    prev: Vec<f32>,
    /// Samples left in the crossfade from `prev` to `kernel`.
    fade_left: usize,
    /// Doubled ring buffers (each sample is written twice) so a window is always contiguous.
    hist_l: Vec<f32>,
    hist_r: Vec<f32>,
    write: usize,
    dirty: bool,
}

impl LinearEq {
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate.max(1.0);
        let taps = taps_for(sr);
        let mut fx = Self {
            sr,
            taps,
            bands: std::array::from_fn(|i| Band {
                on: false,
                shape: DEFAULT_TYPES[i],
                freq: DEFAULT_FREQS[i],
                gain: 0.0,
                q: DEFAULT_Q[i],
            }),
            output: Smoother::new(1.0, SMOOTH_MS, sr),
            plan: FftPlan::new(taps),
            spec: vec![Complex::new(0.0, 0.0); taps],
            ir: vec![0.0; taps],
            kernel: vec![0.0; taps],
            prev: vec![0.0; taps],
            fade_left: 0,
            hist_l: vec![0.0; 2 * taps],
            hist_r: vec![0.0; 2 * taps],
            write: 0,
            dirty: true,
        };
        fx.design();
        fx.prev.copy_from_slice(&fx.kernel);
        fx
    }

    /// Makes the kernel for the current bands. The filter being heard (mixed with any crossfade
    /// still running) becomes `prev`, and the crossfade restarts, so a run of small changes is
    /// heard as one smooth move. Works in preallocated buffers.
    fn redesign(&mut self) {
        if self.fade_left > 0 {
            let a = self.fade_left as f32 / FADE as f32;
            for (p, k) in self.prev.iter_mut().zip(&self.kernel) {
                *p = a * *p + (1.0 - a) * k;
            }
        } else {
            self.prev.copy_from_slice(&self.kernel);
        }
        self.design();
        self.fade_left = FADE;
    }

    fn design(&mut self) {
        let sr = self.sr;
        let taps = self.taps;
        let half = taps / 2;
        let coeffs: [Option<Coeffs>; BANDS] = std::array::from_fn(|i| {
            let b = self.bands[i];
            b.on.then(|| Coeffs::new(SHAPES[b.shape], b.freq, b.q, b.gain, sr))
        });
        for k in 0..=half {
            let f = k as f32 * sr / taps as f32;
            let db: f32 = coeffs.iter().flatten().map(|c| c.magnitude_db(f, sr)).sum();
            self.spec[k] = Complex::new(db_to_gain(db.max(FLOOR_DB)), 0.0);
        }
        self.plan.inverse_real(&mut self.spec, &mut self.ir);
        // The zero-phase response is centred on sample 0; shift it to the middle of the FIR
        // (linear phase) and taper it so the kernel has no hard edges.
        let span = (taps - 1) as f32;
        for n in 0..taps {
            let centred = self.ir[(n + taps - half) % taps];
            let x = n as f32 / span;
            let w = 0.42 - 0.5 * (std::f32::consts::TAU * x).cos()
                + 0.08 * (2.0 * std::f32::consts::TAU * x).cos();
            self.kernel[taps - 1 - n] = centred * w;
        }
        self.dirty = false;
    }

    /// Dot product of the last `taps` samples (oldest first) with a reversed kernel.
    #[inline]
    fn convolve(hist: &[f32], w: usize, taps: usize, kernel: &[f32]) -> f32 {
        // Eight running sums side by side: a single running sum waits on its last add every
        // tap, eight independent ones vectorise (the taps are a multiple of 8).
        let x = &hist[w + 1..w + taps + 1];
        let k = &kernel[..taps];
        let mut acc = [0f32; 8];
        for (xs, ks) in x.chunks_exact(8).zip(k.chunks_exact(8)) {
            for j in 0..8 {
                acc[j] += xs[j] * ks[j];
            }
        }
        let tail: f32 = x
            .chunks_exact(8)
            .remainder()
            .iter()
            .zip(k.chunks_exact(8).remainder())
            .map(|(x, h)| x * h)
            .sum();
        ((acc[0] + acc[4]) + (acc[1] + acc[5])) + ((acc[2] + acc[6]) + (acc[3] + acc[7])) + tail
    }
}

impl Effect for LinearEq {
    fn info(&self) -> &'static DeviceInfo {
        &INFO
    }

    fn set_param(&mut self, id: &str, value: f32) {
        if id == "output" {
            self.output.target = db_to_gain(value.clamp(-24.0, 24.0));
            return;
        }
        let Some((index, field)) = id
            .strip_prefix('b')
            .and_then(|rest| rest.split_once('_'))
            .and_then(|(n, f)| n.parse::<usize>().ok().map(|n| (n, f)))
        else {
            return;
        };
        if !(1..=BANDS).contains(&index) {
            return;
        }
        let band = &mut self.bands[index - 1];
        match field {
            "on" => band.on = value >= 0.5,
            "type" => band.shape = (value.round().max(0.0) as usize).min(TYPES.len() - 1),
            "freq" => band.freq = value.clamp(20.0, 20_000.0),
            "gain" => band.gain = value.clamp(-24.0, 24.0),
            "q" => band.q = value.clamp(0.1, 30.0),
            _ => return,
        }
        self.dirty = true;
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if self.dirty {
            self.redesign();
        }
        let taps = self.taps;
        let n = left.len().min(right.len());
        for i in 0..n {
            let w = self.write;
            let (xl, xr) = (left[i], right[i]);
            self.hist_l[w] = xl;
            self.hist_l[w + taps] = xl;
            self.hist_r[w] = xr;
            self.hist_r[w + taps] = xr;
            let (yl, yr) = if self.fade_left > 0 {
                let a = self.fade_left as f32 / FADE as f32;
                self.fade_left -= 1;
                let old_l = Self::convolve(&self.hist_l, w, taps, &self.prev);
                let old_r = Self::convolve(&self.hist_r, w, taps, &self.prev);
                let new_l = Self::convolve(&self.hist_l, w, taps, &self.kernel);
                let new_r = Self::convolve(&self.hist_r, w, taps, &self.kernel);
                (a * old_l + (1.0 - a) * new_l, a * old_r + (1.0 - a) * new_r)
            } else {
                (
                    Self::convolve(&self.hist_l, w, taps, &self.kernel),
                    Self::convolve(&self.hist_r, w, taps, &self.kernel),
                )
            };
            let g = self.output.next();
            left[i] = yl * g;
            right[i] = yr * g;
            self.write = if w + 1 == taps { 0 } else { w + 1 };
        }
    }

    fn reset(&mut self) {
        self.hist_l.iter_mut().for_each(|x| *x = 0.0);
        self.hist_r.iter_mut().for_each(|x| *x = 0.0);
        self.write = 0;
        self.fade_left = 0;
        self.output.snap();
    }

    fn latency(&self) -> usize {
        self.taps / 2
    }

    fn presets(&self) -> &'static [Preset] {
        PRESETS
    }
}

pub fn create(sample_rate: f32) -> Box<dyn Effect> {
    Box::new(LinearEq::new(sample_rate))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn sine(freq: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| 0.5 * (studio_dsp::TAU * freq * i as f32 / SR).sin())
            .collect()
    }

    /// Gain in dB the effect applies to a sine at `freq`, measured on the settled second half.
    fn gain_db(fx: &mut LinearEq, freq: f32) -> f32 {
        let n = 16_000;
        let input = sine(freq, n);
        let (mut l, mut r) = (input.clone(), input.clone());
        fx.reset();
        fx.process(&mut l, &mut r);
        assert!(l.iter().chain(&r).all(|x| x.is_finite()));
        let e = |v: &[f32]| v[n / 2..].iter().map(|x| x * x).sum::<f32>();
        10.0 * (e(&l) / e(&input)).log10()
    }

    #[test]
    fn flat_by_default_and_delayed_by_its_latency() {
        let mut fx = LinearEq::new(SR);
        let lat = fx.latency();
        assert_eq!(lat, BASE_TAPS / 2);
        let mut l = vec![0.0; 2 * BASE_TAPS];
        let mut r = l.clone();
        l[0] = 1.0;
        r[0] = 1.0;
        fx.process(&mut l, &mut r);
        assert!((l[lat] - 1.0).abs() < 1e-3, "peak {}", l[lat]);
        let stray = l
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != lat)
            .map(|(_, x)| x.abs())
            .fold(0.0, f32::max);
        assert!(stray < 1e-3, "stray {stray}");
    }

    #[test]
    fn taps_scale_with_the_sample_rate() {
        assert_eq!(taps_for(44_100.0), BASE_TAPS);
        assert_eq!(taps_for(96_000.0), 2 * BASE_TAPS);
        assert_eq!(taps_for(192_000.0), 4 * BASE_TAPS);
    }

    #[test]
    fn bell_boosts_its_centre_and_leaves_the_rest() {
        let mut fx = LinearEq::new(SR);
        fx.set_param("b2_on", 1.0);
        fx.set_param("b2_type", 0.0);
        fx.set_param("b2_freq", 1000.0);
        fx.set_param("b2_gain", 6.0);
        fx.set_param("b2_q", 1.0);
        let at_centre = gain_db(&mut fx, 1000.0);
        assert!((at_centre - 6.0).abs() < 1.0, "{at_centre}");
        assert!(gain_db(&mut fx, 100.0).abs() < 0.5);
    }

    #[test]
    fn low_cut_removes_rumble_and_keeps_the_top() {
        let mut fx = LinearEq::new(SR);
        fx.set_param("b1_on", 1.0);
        fx.set_param("b1_type", 3.0);
        fx.set_param("b1_freq", 1000.0);
        assert!(gain_db(&mut fx, 100.0) < -30.0);
        assert!(gain_db(&mut fx, 6000.0).abs() < 0.5);
    }

    #[test]
    fn output_trim_and_out_of_range_values_stay_sane() {
        let mut fx = LinearEq::new(SR);
        fx.set_param("output", -6.0);
        assert!((gain_db(&mut fx, 1000.0) + 6.0).abs() < 0.2);
        fx.set_param("output", 0.0);
        fx.set_param("b3_on", 1.0);
        fx.set_param("b3_gain", 400.0);
        fx.set_param("b3_q", -4.0);
        fx.set_param("b3_freq", 1.0);
        assert!(gain_db(&mut fx, 1000.0).is_finite());
    }

    #[test]
    fn reset_clears_the_tail() {
        let mut fx = LinearEq::new(SR);
        let mut l = sine(440.0, 2000);
        let mut r = l.clone();
        fx.process(&mut l, &mut r);
        fx.reset();
        let mut l = vec![0.0; 1024];
        let mut r = l.clone();
        fx.process(&mut l, &mut r);
        assert!(l.iter().all(|x| *x == 0.0));
    }

    #[test]
    fn eight_way_sum_matches_the_serial_sum() {
        let taps = BASE_TAPS;
        let hist: Vec<f32> = (0..2 * taps)
            .map(|i| ((i * 7919) % 613) as f32 / 613.0 - 0.5)
            .collect();
        let kernel: Vec<f32> = (0..taps)
            .map(|i| ((i * 104_729) % 379) as f32 / 379.0 - 0.5)
            .collect();
        let w = 300;
        let serial: f32 = hist[w + 1..w + taps + 1]
            .iter()
            .zip(&kernel)
            .map(|(x, h)| x * h)
            .sum();
        let fast = LinearEq::convolve(&hist, w, taps, &kernel);
        assert!((fast - serial).abs() < 1e-3, "fast {fast} serial {serial}");
    }

    #[test]
    fn presets_set_only_declared_params() {
        for p in PRESETS {
            for (id, _) in p.params {
                assert!(INFO.params.iter().any(|q| q.id == *id), "{id}");
            }
        }
    }
}
