//! Loudness after ITU-R BS.1770-4 and EBU R128: momentary (400 ms), short-term (3 s),
//! integrated (gated) loudness, loudness range (EBU Tech 3342) and true peak (BS.1770-4
//! Annex 2), measured as a stream.
//!
//! [`LoudnessMeter`] allocates everything in [`LoudnessMeter::new`]; [`LoudnessMeter::process`]
//! never allocates, locks or blocks, so it can run on the audio thread. The gated figures come
//! from fixed-size histograms instead of a growing list of blocks. [`measure`] runs a meter over
//! a whole buffer.

use crate::Stereo;
use serde::Serialize;

/// Blocks are measured every 100 ms.
const HOPS_PER_SECOND: u32 = 10;
/// Momentary loudness: 400 ms.
const MOMENTARY_HOPS: usize = 4;
/// Short-term loudness: 3 s.
const SHORT_TERM_HOPS: usize = 30;
/// Absolute gate, LUFS.
const ABS_GATE: f64 = -70.0;
/// Relative gate for integrated loudness, LU below the abs-gated mean.
const REL_GATE: f64 = -10.0;
/// Relative gate for loudness range, LU below the abs-gated mean of the short-term values.
const LRA_REL_GATE: f64 = -20.0;
/// Histogram range and resolution: -70 to +30 LUFS in 0.05 LU bins.
const HIST_LO: f64 = -70.0;
const HIST_HI: f64 = 30.0;
const HIST_STEP: f64 = 0.05;
const HIST_BINS: usize = ((HIST_HI - HIST_LO) / HIST_STEP) as usize;

/// BS.1770-4 Annex 2: the 48-tap, 4-phase interpolation filter for true-peak measurement.
const TRUE_PEAK_TAPS: usize = 12;
const TRUE_PEAK_FIR: [[f32; TRUE_PEAK_TAPS]; 4] = [
    [
        0.001_708_984_4,
        0.010_986_328,
        -0.019_653_32,
        0.033_203_125,
        -0.059_448_242,
        0.137_329_1,
        0.972_167_97,
        -0.102_294_92,
        0.047_607_422,
        -0.026_611_328,
        0.014_892_578,
        -0.008_300_781,
    ],
    [
        -0.029_174_805,
        0.029_296_875,
        -0.051_757_813,
        0.089_111_33,
        -0.166_503_9,
        0.465_087_9,
        0.779_785_16,
        -0.200_317_38,
        0.101_562_5,
        -0.058_227_54,
        0.033_081_055,
        -0.018_920_898,
    ],
    [
        -0.018_920_898,
        0.033_081_055,
        -0.058_227_54,
        0.101_562_5,
        -0.200_317_38,
        0.779_785_16,
        0.465_087_9,
        -0.166_503_9,
        0.089_111_33,
        -0.051_757_813,
        0.029_296_875,
        -0.029_174_805,
    ],
    [
        -0.008_300_781,
        0.014_892_578,
        -0.026_611_328,
        0.047_607_422,
        -0.102_294_92,
        0.137_329_1,
        0.972_167_97,
        -0.059_448_242,
        0.033_203_125,
        -0.019_653_32,
        0.010_986_328,
        0.001_708_984_4,
    ],
];

/// Loudness in LUFS of a mean square summed over the channels.
fn lufs(energy: f64) -> f64 {
    -0.691 + 10.0 * energy.log10()
}

/// A biquad in double precision (transposed direct form II): the K-weighting's 38 Hz high pass
/// sits so close to DC that single precision drifts.
#[derive(Debug, Clone, Copy, Default)]
struct Biquad64 {
    b: [f64; 3],
    a: [f64; 2],
    z: [f64; 2],
}

impl Biquad64 {
    #[inline]
    fn process(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

/// The two K-weighting stages for `sample_rate`: the head's high shelf (+4 dB above ~1.7 kHz)
/// and the RLB high pass (38 Hz). At 48 kHz these are the coefficients in BS.1770-4; at other
/// rates the same analog prototypes, bilinear-transformed.
fn k_weighting(sample_rate: f64) -> [Biquad64; 2] {
    let pi = std::f64::consts::PI;
    let (f0, g, q) = (
        1681.974_450_955_533,
        3.999_843_853_973_347,
        0.707_175_236_955_419_6,
    );
    let k = (pi * f0 / sample_rate).tan();
    let vh = 10f64.powf(g / 20.0);
    let vb = vh.powf(0.499_666_774_154_541_6);
    let a0 = 1.0 + k / q + k * k;
    let shelf = Biquad64 {
        b: [
            (vh + vb * k / q + k * k) / a0,
            2.0 * (k * k - vh) / a0,
            (vh - vb * k / q + k * k) / a0,
        ],
        a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
        z: [0.0; 2],
    };
    let (f0, q) = (38.135_470_876_024_44, 0.500_327_037_323_877_3);
    let k = (pi * f0 / sample_rate).tan();
    let a0 = 1.0 + k / q + k * k;
    let hp = Biquad64 {
        b: [1.0, -2.0, 1.0],
        a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
        z: [0.0; 2],
    };
    [shelf, hp]
}

/// Blocks of loudness binned by level, with their energies summed per bin so a gated mean is
/// exact. Fixed size: it never grows, however long the stream.
#[derive(Debug, Clone)]
struct Histogram {
    counts: Box<[u64]>,
    energy: Box<[f64]>,
}

impl Histogram {
    fn new() -> Self {
        Self {
            counts: vec![0; HIST_BINS].into_boxed_slice(),
            energy: vec![0.0; HIST_BINS].into_boxed_slice(),
        }
    }

    fn clear(&mut self) {
        self.counts.fill(0);
        self.energy.fill(0.0);
    }

    fn center(i: usize) -> f64 {
        HIST_LO + (i as f64 + 0.5) * HIST_STEP
    }

    /// Adds a block of `energy` (louder than the absolute gate).
    fn add(&mut self, energy: f64) {
        let l = lufs(energy);
        let i = (((l - HIST_LO) / HIST_STEP) as isize).clamp(0, HIST_BINS as isize - 1) as usize;
        self.counts[i] += 1;
        self.energy[i] += energy;
    }

    /// Bins at or above `threshold` LUFS.
    fn from(&self, threshold: f64) -> std::ops::Range<usize> {
        let first = ((threshold - HIST_LO) / HIST_STEP).floor().max(0.0) as usize;
        // A bin counts when its centre passes the gate.
        let first = if first < HIST_BINS && Self::center(first) < threshold {
            first + 1
        } else {
            first
        };
        first.min(HIST_BINS)..HIST_BINS
    }

    /// Mean energy of the blocks at or above `threshold`, and how many there are.
    fn mean_from(&self, threshold: f64) -> Option<(f64, u64)> {
        let r = self.from(threshold);
        let n: u64 = self.counts[r.clone()].iter().sum();
        let e: f64 = self.energy[r].iter().sum();
        (n > 0).then(|| (e / n as f64, n))
    }

    /// The loudness `p` (0..1) of the way up the blocks at or above `threshold`
    /// (nearest rank, as EBU Tech 3342's reference code).
    fn percentile_from(&self, threshold: f64, n: u64, p: f64) -> f64 {
        let r = self.from(threshold);
        let rank = ((n - 1) as f64 * p).round() as u64;
        let mut seen = 0;
        for i in r.clone() {
            seen += self.counts[i];
            if seen > rank {
                return Self::center(i);
            }
        }
        Self::center(r.end.saturating_sub(1))
    }
}

/// True-peak detector for one channel: the last [`TRUE_PEAK_TAPS`] samples, written twice so a
/// window is always one contiguous slice.
#[derive(Debug, Clone, Copy)]
struct TruePeak {
    hist: [f32; 2 * TRUE_PEAK_TAPS],
    pos: usize,
}

impl TruePeak {
    const fn new() -> Self {
        Self {
            hist: [0.0; 2 * TRUE_PEAK_TAPS],
            pos: 0,
        }
    }

    /// Pushes `x` and returns the largest absolute value among it and the interpolated points
    /// (the `phases` of the 4x filter, stepping by `stride`).
    #[inline]
    fn push(&mut self, x: f32, stride: usize) -> f32 {
        self.hist[self.pos] = x;
        self.hist[self.pos + TRUE_PEAK_TAPS] = x;
        self.pos = (self.pos + 1) % TRUE_PEAK_TAPS;
        // Oldest to newest: hist[pos..pos + TAPS]; the filter taps run newest first.
        let w = &self.hist[self.pos..self.pos + TRUE_PEAK_TAPS];
        let mut peak = x.abs();
        if stride < 4 {
            for phase in TRUE_PEAK_FIR.iter().step_by(stride) {
                let y: f32 = phase.iter().zip(w.iter().rev()).map(|(c, s)| c * s).sum();
                peak = peak.max(y.abs());
            }
        }
        peak
    }
}

/// A streaming BS.1770-4 / EBU R128 loudness meter for a stereo signal.
#[derive(Debug, Clone)]
pub struct LoudnessMeter {
    sample_rate: u32,
    /// Samples per 100 ms block.
    hop: usize,
    /// Every 4th phase for 4x oversampling (<= 48 kHz), every 2nd for 2x (<= 96 kHz), none (4)
    /// at 192 kHz and up.
    tp_stride: usize,
    filters: [[Biquad64; 2]; 2],
    /// Weighted energy of the hop being filled (both channels summed), and how many frames.
    acc: f64,
    acc_frames: usize,
    /// Energies of the last [`SHORT_TERM_HOPS`] completed hops, a ring.
    hops: [f64; SHORT_TERM_HOPS],
    hop_pos: usize,
    hops_done: u64,
    momentary_hist: Histogram,
    short_term_hist: Histogram,
    max_momentary: f64,
    max_short_term: f64,
    true_peak: [TruePeak; 2],
    peak: f32,
}

impl LoudnessMeter {
    pub fn new(sample_rate: u32) -> Self {
        let sample_rate = sample_rate.max(HOPS_PER_SECOND);
        let k = k_weighting(sample_rate as f64);
        Self {
            sample_rate,
            hop: (sample_rate / HOPS_PER_SECOND) as usize,
            tp_stride: match sample_rate {
                0..=48_000 => 1,
                48_001..=96_000 => 2,
                _ => 4,
            },
            filters: [k, k],
            acc: 0.0,
            acc_frames: 0,
            hops: [0.0; SHORT_TERM_HOPS],
            hop_pos: 0,
            hops_done: 0,
            momentary_hist: Histogram::new(),
            short_term_hist: Histogram::new(),
            max_momentary: f64::NEG_INFINITY,
            max_short_term: f64::NEG_INFINITY,
            true_peak: [TruePeak::new(); 2],
            peak: 0.0,
        }
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Forgets everything measured, as if new.
    pub fn reset(&mut self) {
        let k = k_weighting(self.sample_rate as f64);
        self.filters = [k, k];
        self.acc = 0.0;
        self.acc_frames = 0;
        self.hops = [0.0; SHORT_TERM_HOPS];
        self.hop_pos = 0;
        self.hops_done = 0;
        self.momentary_hist.clear();
        self.short_term_hist.clear();
        self.max_momentary = f64::NEG_INFINITY;
        self.max_short_term = f64::NEG_INFINITY;
        self.true_peak = [TruePeak::new(); 2];
        self.peak = 0.0;
    }

    /// Measures the next frames. `left` and `right` should be the same length; extra frames in
    /// the longer one are ignored. Never allocates.
    pub fn process(&mut self, left: &[f32], right: &[f32]) {
        let [fl, fr] = &mut self.filters;
        let [tl, tr] = &mut self.true_peak;
        for (&l, &r) in left.iter().zip(right) {
            let p = tl.push(l, self.tp_stride).max(tr.push(r, self.tp_stride));
            if p > self.peak {
                self.peak = p;
            }
            let wl = fl[0].process(l as f64);
            let wl = fl[1].process(wl);
            let wr = fr[0].process(r as f64);
            let wr = fr[1].process(wr);
            self.acc += wl * wl + wr * wr;
            self.acc_frames += 1;
            if self.acc_frames == self.hop {
                self.hops[self.hop_pos] = self.acc / self.hop as f64;
                self.hop_pos = (self.hop_pos + 1) % SHORT_TERM_HOPS;
                self.hops_done += 1;
                self.acc = 0.0;
                self.acc_frames = 0;
                Self::on_hop(
                    &self.hops,
                    self.hop_pos,
                    self.hops_done,
                    &mut self.momentary_hist,
                    &mut self.short_term_hist,
                    &mut self.max_momentary,
                    &mut self.max_short_term,
                );
            }
        }
    }

    /// A hop finished: score the 400 ms and 3 s blocks that end with it.
    fn on_hop(
        hops: &[f64; SHORT_TERM_HOPS],
        hop_pos: usize,
        hops_done: u64,
        momentary_hist: &mut Histogram,
        short_term_hist: &mut Histogram,
        max_momentary: &mut f64,
        max_short_term: &mut f64,
    ) {
        if hops_done >= MOMENTARY_HOPS as u64 {
            let e = Self::window(hops, hop_pos, MOMENTARY_HOPS);
            let l = lufs(e);
            if l > ABS_GATE {
                momentary_hist.add(e);
            }
            *max_momentary = max_momentary.max(l);
        }
        if hops_done >= SHORT_TERM_HOPS as u64 {
            let e = Self::window(hops, hop_pos, SHORT_TERM_HOPS);
            let l = lufs(e);
            if l > ABS_GATE {
                short_term_hist.add(e);
            }
            *max_short_term = max_short_term.max(l);
        }
    }

    /// Sum of the energies of the last `n` completed hops.
    fn hop_sum(hops: &[f64; SHORT_TERM_HOPS], hop_pos: usize, n: usize) -> f64 {
        (1..=n)
            .map(|i| hops[(hop_pos + SHORT_TERM_HOPS - i) % SHORT_TERM_HOPS])
            .sum()
    }

    /// Mean energy of the last `n` completed hops.
    fn window(hops: &[f64; SHORT_TERM_HOPS], hop_pos: usize, n: usize) -> f64 {
        Self::hop_sum(hops, hop_pos, n) / n as f64
    }

    /// Energy of the last `n` hops, or of everything so far (completed hops and the partial
    /// one) while fewer than `n` hops have been measured. `None` before any data.
    fn recent(&self, n: usize) -> Option<f64> {
        if self.hops_done >= n as u64 {
            return Some(Self::window(&self.hops, self.hop_pos, n));
        }
        let done = self.hops_done as usize;
        let frames = done * self.hop + self.acc_frames;
        let sum = Self::hop_sum(&self.hops, self.hop_pos, done) * self.hop as f64 + self.acc;
        (frames > 0).then(|| sum / frames as f64)
    }

    fn gated(l: f64) -> Option<f32> {
        (l > ABS_GATE).then_some(l as f32)
    }

    /// Momentary loudness (the last 400 ms) in LUFS, `None` before any data or below -70 LUFS.
    /// Until 400 ms have been measured, it is the loudness of everything so far.
    pub fn momentary(&self) -> Option<f32> {
        self.recent(MOMENTARY_HOPS).map(lufs).and_then(Self::gated)
    }

    /// Short-term loudness (the last 3 s) in LUFS, `None` before any data or below -70 LUFS.
    /// Until 3 s have been measured, it is the loudness of everything so far.
    pub fn short_term(&self) -> Option<f32> {
        self.recent(SHORT_TERM_HOPS).map(lufs).and_then(Self::gated)
    }

    /// Integrated loudness in LUFS: 400 ms blocks every 100 ms, gated at -70 LUFS and then 10 LU
    /// below their mean. Under 400 ms of data, everything so far counts as one block. `None` when
    /// nothing passes the gates.
    pub fn integrated(&self) -> Option<f32> {
        if self.hops_done < MOMENTARY_HOPS as u64 {
            return self.momentary();
        }
        let (mean, _) = self.momentary_hist.mean_from(ABS_GATE)?;
        let rel = (lufs(mean) + REL_GATE).max(ABS_GATE);
        let (mean, _) = self.momentary_hist.mean_from(rel)?;
        Self::gated(lufs(mean))
    }

    /// Loudness range in LU after EBU Tech 3342: the spread between the 10th and 95th
    /// percentiles of the short-term loudness (3 s blocks every 100 ms), gated at -70 LUFS and
    /// 20 LU below their mean. `None` until a full 3 s block passes the gates.
    pub fn loudness_range(&self) -> Option<f32> {
        let (mean, _) = self.short_term_hist.mean_from(ABS_GATE)?;
        let rel = (lufs(mean) + LRA_REL_GATE).max(ABS_GATE);
        let (_, n) = self.short_term_hist.mean_from(rel)?;
        let lo = self.short_term_hist.percentile_from(rel, n, 0.10);
        let hi = self.short_term_hist.percentile_from(rel, n, 0.95);
        Some((hi - lo).max(0.0) as f32)
    }

    /// The highest true peak so far in dBTP (4x oversampled up to 48 kHz, 2x up to 96 kHz,
    /// sample peak above), -180 for silence.
    pub fn true_peak(&self) -> f32 {
        crate::analysis::to_db(self.peak)
    }

    /// The loudest momentary loudness so far (LUFS). Under 400 ms of data, the loudness so far.
    pub fn max_momentary(&self) -> Option<f32> {
        if self.hops_done < MOMENTARY_HOPS as u64 {
            return self.momentary();
        }
        Self::gated(self.max_momentary)
    }

    /// The loudest short-term loudness so far (LUFS). Under 3 s of data, the loudness so far.
    pub fn max_short_term(&self) -> Option<f32> {
        if self.hops_done < SHORT_TERM_HOPS as u64 {
            return self.short_term();
        }
        Self::gated(self.max_short_term)
    }

    /// Everything measured so far.
    pub fn report(&self) -> LoudnessReport {
        LoudnessReport {
            integrated: self.integrated(),
            short_term_max: self.max_short_term(),
            momentary_max: self.max_momentary(),
            lra: self.loudness_range(),
            true_peak_dbtp: self.true_peak(),
        }
    }
}

/// The loudness of a whole buffer.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct LoudnessReport {
    /// Integrated loudness, LUFS (`None` for silence).
    pub integrated: Option<f32>,
    /// The loudest 3 s, LUFS.
    pub short_term_max: Option<f32>,
    /// The loudest 400 ms, LUFS.
    pub momentary_max: Option<f32>,
    /// Loudness range, LU (`None` under 3 s).
    pub lra: Option<f32>,
    /// The highest true peak, dBTP.
    pub true_peak_dbtp: f32,
}

/// Measures a whole buffer offline.
pub fn measure(a: &Stereo) -> LoudnessReport {
    // Filters ringing down after the last sound would otherwise run on slow denormals.
    let _ftz = studio_dsp::FlushDenormals::new();
    let mut m = LoudnessMeter::new(a.sample_rate);
    m.process(&a.left, &a.right);
    m.report()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    /// A sine at `amp` in both channels.
    fn sine(sr: u32, freq: f64, amp: f64, phase: f64, seconds: f64) -> Stereo {
        let n = (seconds * sr as f64) as usize;
        let s: Vec<f32> = (0..n)
            .map(|i| (amp * (TAU * freq * i as f64 / sr as f64 + phase).sin()) as f32)
            .collect();
        Stereo {
            sample_rate: sr,
            left: s.clone(),
            right: s,
        }
    }

    fn db(x: f64) -> f64 {
        10f64.powf(x / 20.0)
    }

    #[test]
    fn full_scale_997_hz_reads_0_lufs_and_levels_track() {
        // -3.01 dB mean square per channel, +3.01 for two channels, +0.69 of K-weighting near
        // 1 kHz cancels the -0.691: 0 LUFS.
        let r = measure(&sine(48_000, 997.0, 1.0, 0.0, 1.0));
        let i = r.integrated.unwrap();
        assert!(i.abs() < 0.1, "{i}");
        assert!((r.momentary_max.unwrap() - i).abs() < 0.1);
        let q = measure(&sine(48_000, 997.0, db(-20.0), 0.0, 1.0));
        assert!((i - q.integrated.unwrap() - 20.0).abs() < 0.05, "{q:?}");
        assert!((q.true_peak_dbtp + 20.0).abs() < 0.2, "{q:?}");
    }

    #[test]
    fn ebu_3341_minus_23_dbfs_reads_minus_23_lufs() {
        // EBU Tech 3341 case 1: a 1 kHz sine at -23 dBFS in both channels reads -23 LUFS.
        let r = measure(&sine(48_000, 1_000.0, db(-23.0), 0.0, 1.0));
        let i = r.integrated.unwrap();
        assert!((i + 23.0).abs() < 0.1, "{i}");
        // The same at 44.1 kHz (coefficients computed for that rate).
        let r = measure(&sine(44_100, 1_000.0, db(-23.0), 0.0, 1.0));
        assert!((r.integrated.unwrap() + 23.0).abs() < 0.1, "{r:?}");
    }

    #[test]
    fn true_peak_finds_the_peak_between_samples() {
        // A sine at fs/4 shifted 45 degrees: every sample is at +-0.707 of the true peak.
        let a = sine(48_000, 12_000.0, 1.0, std::f64::consts::FRAC_PI_4, 0.5);
        let sample_peak = a.left.iter().fold(0f32, |m, x| m.max(x.abs()));
        assert!((crate::analysis::to_db(sample_peak) + 3.01).abs() < 0.05);
        let tp = measure(&a).true_peak_dbtp;
        assert!(tp.abs() < 0.3, "{tp}");
        // At 192 kHz the sample peak is the true peak.
        let a = sine(192_000, 48_000.0, 1.0, std::f64::consts::FRAC_PI_4, 0.05);
        assert!((measure(&a).true_peak_dbtp + 3.01).abs() < 0.05);
    }

    #[test]
    fn silence_and_gating() {
        let r = measure(&sine(48_000, 997.0, 0.0, 0.0, 0.5));
        assert_eq!(r.integrated, None);
        assert_eq!(r.momentary_max, None);
        assert_eq!(LoudnessMeter::new(48_000).momentary(), None);
        // A second of silence after the tone would pull a plain mean down by 3 dB; gated, only
        // the three blocks straddling the edge count (-0.7 dB).
        let mut a = sine(48_000, 997.0, db(-20.0), 0.0, 1.0);
        a.left.extend(vec![0.0; 48_000]);
        a.right.extend(vec![0.0; 48_000]);
        let i = measure(&a).integrated.unwrap();
        assert!(i < -20.4 && i > -21.0, "{i}");
    }

    #[test]
    fn streaming_in_odd_blocks_matches_offline_and_reset_forgets() {
        let a = sine(48_000, 440.0, 0.3, 0.0, 1.0);
        let mut m = LoudnessMeter::new(48_000);
        for (l, r) in a.left.chunks(77).zip(a.right.chunks(77)) {
            m.process(l, r);
        }
        assert_eq!(m.report(), measure(&a));
        m.reset();
        assert_eq!(m.integrated(), None);
        assert_eq!(m.true_peak(), -180.0);
    }

    #[test]
    fn ebu_3342_case_1_loudness_range_is_10_lu() {
        // EBU Tech 3342 case 1: 20 s at -20 LUFS then 20 s at -30 LUFS reads LRA 10 LU. At 8 kHz
        // to keep it quick; levels are relative, so the K-weighting at that rate does not matter.
        let sr = 8_000;
        let mut a = sine(sr, 1_000.0, db(-20.0), 0.0, 20.0);
        let b = sine(sr, 1_000.0, db(-30.0), 0.0, 20.0);
        a.left.extend(&b.left);
        a.right.extend(&b.right);
        let r = measure(&a);
        let lra = r.lra.unwrap();
        assert!((lra - 10.0).abs() < 1.0, "{lra}");
        assert!((r.short_term_max.unwrap() - r.momentary_max.unwrap()).abs() < 0.2);
        // A steady tone has no range.
        let steady = measure(&sine(sr, 1_000.0, 0.5, 0.0, 4.0)).lra.unwrap();
        assert!(steady < 0.2, "{steady}");
        // Under 3 s there is no range yet.
        assert_eq!(measure(&sine(sr, 1_000.0, 0.5, 0.0, 1.0)).lra, None);
    }
}
