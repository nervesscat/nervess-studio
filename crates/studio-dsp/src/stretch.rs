//! Offline time-stretch and pitch-shift: renders a whole buffer at once (it allocates, and is
//! meant for a background thread such as a render-ahead cache, never the audio thread).
//!
//! Three modes:
//! - [`StretchMode::Tonal`]: a phase vocoder (Hann frames of ~85 ms, 4x overlap) with
//!   Laroche–Dolson identity phase locking around spectral peaks, so partials stay coherent and
//!   the result is not "phasey". Transients are found with spectral flux and kept sharp: frames
//!   whose window covers an onset are copied with their analysis phases at the onset's own time
//!   (a local ratio of 1, perfect reconstruction), and neighbouring frames are kept from seeing
//!   the onset, so there is neither smear nor pre-echo.
//! - [`StretchMode::Beats`]: WSOLA (30 ms grains, ±10 ms waveform-similarity search), with the
//!   same onset locking, so drum hits are neither doubled nor moved.
//! - [`StretchMode::Repitch`]: varispeed: windowed-sinc resampling along the map; pitch follows
//!   speed, like a turntable.
//!
//! Pitch shifting (Tonal and Beats) stretches by an extra `pitch_ratio` and resamples by it.
//! With `preserve_formants` (Tonal), every frame's bins are reweighted by the ratio of the
//! cepstral spectral envelope at the shifted and the original frequency, so after resampling
//! the envelope (the formants) stays where it was.
//!
//! Time is given as a map from output frame to (fractional) input frame, which covers warping:
//! a constant ratio is `|i| i / ratio`, a warped clip is piecewise linear.

use crate::fft::{Complex, FftPlan};
use std::f64::consts::PI;

const TWO_PI: f64 = 2.0 * PI;

/// How a clip is stretched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StretchMode {
    /// Phase vocoder with phase locking and transient preservation: pads, vocals, full mixes.
    #[default]
    Tonal,
    /// WSOLA: drums and percussive loops; attacks stay tight.
    Beats,
    /// Varispeed resampling: pitch follows speed.
    Repitch,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StretchSettings {
    pub mode: StretchMode,
    /// Pitch factor: 2.0 = octave up. Ignored for Repitch (speed and pitch are tied there).
    pub pitch_ratio: f64,
    pub preserve_formants: bool,
    pub sample_rate: f32,
}

impl Default for StretchSettings {
    fn default() -> Self {
        Self {
            mode: StretchMode::Tonal,
            pitch_ratio: 1.0,
            preserve_formants: false,
            sample_rate: 48_000.0,
        }
    }
}

/// Engine switches beyond [`StretchSettings`]; [`stretch_mapped`] uses the defaults.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StretchOptions {
    /// Detect onsets and keep them sharp (Tonal, Beats). Off gives a plain phase vocoder / WSOLA.
    pub transients: bool,
    /// A 1 ms raised-cosine fade at both ends of the output so a cut never clicks.
    pub edge_fade: bool,
}

impl Default for StretchOptions {
    fn default() -> Self {
        Self {
            transients: true,
            edge_fade: true,
        }
    }
}

/// Renders `out_l.len()` frames (out_l/out_r same length). `map(i)` gives, for output frame i (as
/// f64), the source position in input frames (fractional, non-decreasing in i, may go beyond the
/// input: silence there). Stereo channels share analysis positions and transient decisions so the
/// image stays stable.
pub fn stretch_mapped(
    in_l: &[f32],
    in_r: &[f32],
    map: &dyn Fn(f64) -> f64,
    out_l: &mut [f32],
    out_r: &mut [f32],
    s: &StretchSettings,
) {
    stretch_mapped_with(in_l, in_r, map, out_l, out_r, s, &StretchOptions::default());
}

/// [`stretch_mapped`] with explicit [`StretchOptions`].
pub fn stretch_mapped_with(
    in_l: &[f32],
    in_r: &[f32],
    map: &dyn Fn(f64) -> f64,
    out_l: &mut [f32],
    out_r: &mut [f32],
    s: &StretchSettings,
    opts: &StretchOptions,
) {
    assert_eq!(
        out_l.len(),
        out_r.len(),
        "output channels must be the same length"
    );
    render(&[in_l, in_r], map, &mut [out_l, out_r], s, opts);
}

/// Convenience: constant time ratio (output length = input length * time_ratio), mono.
pub fn stretch(input: &[f32], time_ratio: f64, s: &StretchSettings) -> Vec<f32> {
    stretch_with(input, time_ratio, s, &StretchOptions::default())
}

/// [`stretch`] with explicit [`StretchOptions`].
pub fn stretch_with(
    input: &[f32],
    time_ratio: f64,
    s: &StretchSettings,
    opts: &StretchOptions,
) -> Vec<f32> {
    let ratio = if time_ratio.is_finite() && time_ratio > 0.0 {
        time_ratio.clamp(1e-3, 1e3)
    } else {
        1.0
    };
    let len = (input.len() as f64 * ratio).round() as usize;
    let mut out = vec![0.0; len];
    let map = move |i: f64| i / ratio;
    render(&[input], &map, &mut [&mut out[..]], s, opts);
    out
}

/// Mono or multichannel core: every channel shares the time decisions.
fn render(
    inputs: &[&[f32]],
    map: &dyn Fn(f64) -> f64,
    outs: &mut [&mut [f32]],
    s: &StretchSettings,
    opts: &StretchOptions,
) {
    let len = outs[0].len();
    for o in outs.iter_mut() {
        o.fill(0.0);
    }
    if len == 0 {
        return;
    }
    let sr = if s.sample_rate.is_finite() && s.sample_rate >= 1000.0 {
        s.sample_rate as f64
    } else {
        48_000.0
    };
    let safe_map = |t: f64| sanitize(map(t));

    match s.mode {
        StretchMode::Repitch => varispeed(inputs, &safe_map, outs),
        StretchMode::Tonal | StretchMode::Beats => {
            let p = if s.pitch_ratio.is_finite() && s.pitch_ratio > 0.0 {
                s.pitch_ratio.clamp(0.125, 8.0)
            } else {
                1.0
            };
            let formant = s.preserve_formants && s.mode == StretchMode::Tonal;
            if (p - 1.0).abs() < 1e-9 {
                let tm = TimeMap {
                    map: &safe_map,
                    scale: 1.0,
                    end: (len - 1) as f64,
                };
                stretch_core(inputs, &tm, 0.0, outs, sr, s.mode, None, opts);
            } else {
                // Stretch by an extra p into an intermediate buffer (intermediate frame j is
                // output frame j / p), then read it p times faster.
                let sinc = Sinc::new();
                let fc = (1.0 / p).min(1.0);
                let pad = (sinc.reach(fc).ceil() as usize) + 2;
                let inter_len = ((len - 1) as f64 * p).ceil() as usize + 2 * pad + 2;
                let mut inter = vec![vec![0.0f32; inter_len]; outs.len()];
                let tm = TimeMap {
                    map: &safe_map,
                    scale: p,
                    end: (len - 1) as f64 * p,
                };
                {
                    let mut views: Vec<&mut [f32]> =
                        inter.iter_mut().map(|v| v.as_mut_slice()).collect();
                    stretch_core(
                        inputs,
                        &tm,
                        -(pad as f64),
                        &mut views,
                        sr,
                        s.mode,
                        formant.then_some(p),
                        opts,
                    );
                }
                for (o, y) in outs.iter_mut().zip(&inter) {
                    for (i, v) in o.iter_mut().enumerate() {
                        *v = sinc.sample(y, i as f64 * p + pad as f64, fc);
                    }
                }
            }
        }
    }

    for o in outs.iter_mut() {
        for v in o.iter_mut() {
            *v = if v.is_finite() {
                v.clamp(-16.0, 16.0)
            } else {
                0.0
            };
        }
        if opts.edge_fade {
            let f = ((sr * 0.001).round() as usize).min(len / 2);
            for i in 0..f {
                let g = (0.5 - 0.5 * (PI * (i as f64 + 0.5) / f as f64).cos()) as f32;
                o[i] *= g;
                o[len - 1 - i] *= g;
            }
        }
    }
}

fn sanitize(v: f64) -> f64 {
    if v.is_nan() {
        1e12
    } else {
        v.clamp(-1e12, 1e12)
    }
}

/// The caller's map seen from the stretcher's own timeline (intermediate frames when pitch
/// shifting), extended with slope 1 beyond the rendered range.
struct TimeMap<'a> {
    map: &'a dyn Fn(f64) -> f64,
    /// Intermediate frames per output frame.
    scale: f64,
    /// Last rendered intermediate time.
    end: f64,
}

impl TimeMap<'_> {
    fn raw(&self, t: f64) -> f64 {
        (self.map)(t / self.scale)
    }

    fn at(&self, t: f64) -> f64 {
        if t < 0.0 {
            self.raw(0.0) + t
        } else if t > self.end {
            self.raw(self.end) + (t - self.end)
        } else {
            self.raw(t)
        }
    }

    /// The first time at which the map reaches source position `src`.
    fn invert(&self, src: f64) -> f64 {
        let s0 = self.raw(0.0);
        let s1 = self.raw(self.end);
        if src <= s0 {
            return src - s0;
        }
        if src > s1 {
            return self.end + (src - s1);
        }
        let (mut lo, mut hi) = (0.0, self.end);
        for _ in 0..64 {
            if hi - lo < 0.25 {
                break;
            }
            let mid = 0.5 * (lo + hi);
            if self.raw(mid) < src {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        hi
    }
}

/// A detected onset: its input position and the time the map puts it at.
#[derive(Debug, Clone, Copy)]
struct Onset {
    src: f64,
    t: f64,
}

/// Where a frame centred at time `t` reads from.
struct FramePos {
    a: f64,
    /// Inside an onset's lock zone: copy, no phase propagation / search.
    locked: bool,
    lb: f64,
    ub: f64,
}

/// Places a frame of half-length `half`. Frames whose window covers an onset's output time read
/// with slope 1 around it (the onset lands exactly at its mapped time, reconstructed exactly);
/// frames before must not see the onset yet and frames after must not see it again.
fn frame_pos(t: f64, nominal: f64, onsets: &[Onset], half: f64) -> FramePos {
    let idx = onsets.partition_point(|o| o.t <= t);
    let prev = idx.checked_sub(1).map(|i| onsets[i]);
    let next = onsets.get(idx).copied();
    let mut best: Option<(f64, Onset)> = None;
    for o in [prev, next].into_iter().flatten() {
        let d = (t - o.t).abs();
        if d < half && best.is_none_or(|(bd, _)| d < bd) {
            best = Some((d, o));
        }
    }
    if let Some((_, o)) = best {
        let a = o.src + (t - o.t);
        return FramePos {
            a,
            locked: true,
            lb: a,
            ub: a,
        };
    }
    let mut lb = prev.map_or(f64::NEG_INFINITY, |o| o.src + half);
    let mut ub = next.map_or(f64::INFINITY, |o| o.src - half);
    if lb > ub {
        std::mem::swap(&mut lb, &mut ub);
    }
    FramePos {
        a: nominal.clamp(lb, ub),
        locked: false,
        lb,
        ub,
    }
}

#[inline]
fn sample_at(x: &[f32], i: i64) -> f32 {
    if i >= 0 && (i as usize) < x.len() {
        x[i as usize]
    } else {
        0.0
    }
}

#[inline]
fn mix_at(inputs: &[&[f32]], i: i64) -> f32 {
    inputs.iter().map(|x| sample_at(x, i)).sum()
}

fn hann(n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| (0.5 - 0.5 * (TWO_PI * i as f64 / n as f64).cos()) as f32)
        .collect()
}

fn pow2_near(x: f64) -> usize {
    1usize << (x.max(1.0).log2().round() as u32)
}

fn wrap_phase(x: f64) -> f64 {
    x - TWO_PI * (x / TWO_PI).round()
}

/// Phase-vocoder frame size for a sample rate: 4096 at 44.1/48 kHz.
fn pv_size(sr: f64) -> usize {
    pow2_near(4096.0 * sr / 48_000.0).clamp(256, 16384)
}

#[allow(clippy::too_many_arguments)]
fn stretch_core(
    inputs: &[&[f32]],
    tm: &TimeMap,
    t0: f64,
    outs: &mut [&mut [f32]],
    sr: f64,
    mode: StretchMode,
    formant: Option<f64>,
    opts: &StretchOptions,
) {
    let len = outs[0].len();
    let window = match mode {
        StretchMode::Beats => wsola_grain(sr),
        _ => pv_size(sr),
    };
    let reach = window as f64 + 0.02 * sr;
    let in_len = inputs.iter().map(|x| x.len()).max().unwrap_or(0) as f64;
    let lo = (tm.at(t0 - reach) - reach).max(0.0);
    let hi = (tm.at(t0 + len as f64 + reach) + reach).min(in_len);
    let onsets: Vec<Onset> = if opts.transients && hi > lo {
        detect_onsets(inputs, lo as i64, hi as i64, sr)
            .into_iter()
            .map(|src| Onset {
                src,
                t: tm.invert(src),
            })
            .filter(|o| o.t > t0 - reach && o.t < t0 + len as f64 + reach)
            .collect()
    } else {
        Vec::new()
    };
    match mode {
        StretchMode::Beats => wsola(inputs, tm, t0, outs, sr, &onsets),
        _ => phase_vocoder(inputs, tm, t0, outs, sr, formant, &onsets),
    }
}

// ---------------------------------------------------------------------------------------------
// Onset detection

/// Onsets (input positions) in `[lo, hi)` of the channel sum: relative spectral flux over short
/// frames, adaptive threshold, peak picking, then refined to the sample where the attack starts.
fn detect_onsets(inputs: &[&[f32]], lo: i64, hi: i64, sr: f64) -> Vec<f64> {
    let n = pow2_near(512.0 * sr / 48_000.0).clamp(128, 4096);
    let hop = n / 4;
    let nb = n / 2 + 1;
    let plan = FftPlan::new(n);
    let win = hann(n);
    let mut buf = vec![Complex::ZERO; n];
    let mut prev = vec![0.0f32; nb];
    let mut centres = Vec::new();
    let mut flux = Vec::new();
    let mut sums = Vec::new();
    let mut prev_sum = 0.0f32;
    let mut c = lo;
    while c < hi + n as i64 / 2 {
        let start = c - n as i64 / 2;
        for (i, b) in buf.iter_mut().enumerate() {
            *b = Complex::new(mix_at(inputs, start + i as i64) * win[i], 0.0);
        }
        plan.forward(&mut buf);
        let mut f = 0.0f32;
        let mut s = 0.0f32;
        for k in 0..nb {
            let m = buf[k].norm();
            f += (m - prev[k]).max(0.0);
            s += m;
            prev[k] = m;
        }
        centres.push(c);
        flux.push((f, prev_sum));
        sums.push(s);
        prev_sum = s;
        c += hop as i64;
    }
    let gmax = sums.iter().copied().fold(0.0f32, f32::max);
    if gmax <= 1e-9 {
        return Vec::new();
    }
    let floor = gmax * 1e-3;
    let d: Vec<f32> = flux.iter().map(|&(f, ps)| f / (ps + floor)).collect();
    let span = ((0.25 * sr) as usize / hop).max(4);
    let min_gap = 0.04 * sr;
    let mut found: Vec<(f64, f32)> = Vec::new();
    let mut sorted = Vec::new();
    for m in 0..d.len() {
        if sums[m] < gmax * 1e-3 || d[m] < 0.3 {
            continue;
        }
        let is_peak = (m.saturating_sub(3)..m).all(|j| d[j] < d[m])
            && (m + 1..(m + 4).min(d.len())).all(|j| d[j] <= d[m]);
        if !is_peak {
            continue;
        }
        sorted.clear();
        sorted.extend_from_slice(&d[m.saturating_sub(span)..(m + span + 1).min(d.len())]);
        sorted.sort_by(|a, b| a.total_cmp(b));
        let median = sorted[sorted.len() / 2];
        if d[m] < 2.5 * median {
            continue;
        }
        let pos = refine_onset(
            inputs,
            centres[m] - n as i64 / 2,
            centres[m] + (n + hop) as i64 / 2,
        );
        match found.last_mut() {
            Some(last) if pos - last.0 < min_gap => {
                if d[m] > last.1 {
                    *last = (pos, d[m]);
                }
            }
            _ => found.push((pos, d[m])),
        }
    }
    found.into_iter().map(|(p, _)| p).collect()
}

/// The attack inside `[a, b)`: the 32-sample block with the largest energy jump, then the first
/// sample there reaching a quarter of the block's peak.
fn refine_onset(inputs: &[&[f32]], a: i64, b: i64) -> f64 {
    const BLOCK: i64 = 32;
    let energy = |s: i64| -> f32 {
        (s..s + BLOCK)
            .map(|i| {
                let v = mix_at(inputs, i);
                v * v
            })
            .sum()
    };
    let mut best = a;
    let mut best_jump = f32::NEG_INFINITY;
    let mut prev = energy(a - BLOCK);
    let mut s = a;
    while s < b {
        let e = energy(s);
        if e - prev > best_jump {
            best_jump = e - prev;
            best = s;
        }
        prev = e;
        s += BLOCK;
    }
    let range = best - BLOCK / 2..best + BLOCK;
    let peak = range
        .clone()
        .map(|i| mix_at(inputs, i).abs())
        .fold(0.0f32, f32::max);
    range
        .into_iter()
        .find(|&i| mix_at(inputs, i).abs() >= 0.25 * peak)
        .unwrap_or(best) as f64
}

// ---------------------------------------------------------------------------------------------
// Phase vocoder (Tonal)

fn phase_vocoder(
    inputs: &[&[f32]],
    tm: &TimeMap,
    t0: f64,
    outs: &mut [&mut [f32]],
    sr: f64,
    formant: Option<f64>,
    onsets: &[Onset],
) {
    let n = pv_size(sr);
    let hs = n / 4;
    let half = n / 2;
    let nb = n / 2 + 1;
    let nch = inputs.len();
    let len = outs[0].len() as i64;
    let plan = FftPlan::new(n);
    let win = hann(n);
    // Hann analysis * Hann synthesis at 4x overlap sums to 1.5.
    let norm = 1.0 / 1.5f32;
    // Cepstral cutoff 1.5 ms (the taper runs 1 ms to 2 ms): below the pitch period of almost
    // any voice, above the detail of its formants.
    let lifter = ((0.002 * sr).round() as usize).clamp(4, n / 4);

    let mut spec = vec![vec![Complex::ZERO; n]; nch];
    let mut aux = vec![Complex::ZERO; n];
    let mut mag = vec![0.0f32; nb];
    let mut ph = vec![0.0f64; nb];
    let mut ref_ph = vec![0.0f64; nb];
    let mut syn = vec![0.0f64; nb];
    let mut rot = vec![Complex::ONE; nb];
    let mut gain = vec![1.0f32; nb];
    let mut env = vec![0.0f32; nb];
    let mut envelope = Envelope::new(n, lifter);
    let mut peaks: Vec<usize> = Vec::new();
    let mut thetas: Vec<f64> = Vec::new();
    let mut prev_a: Option<i64> = None;

    let mut k = -((n / hs) as i64 - 1);
    loop {
        let b = k * hs as i64;
        k += 1;
        if b - half as i64 >= len {
            break;
        }
        let t = b as f64 + t0;
        let pos = frame_pos(t, tm.at(t), onsets, half as f64);
        let a = pos.a.round() as i64;
        let start = a - half as i64;

        let mut energy = 0.0f32;
        for (c, sp) in spec.iter_mut().enumerate() {
            for (i, v) in sp.iter_mut().enumerate() {
                let x = sample_at(inputs[c], start + i as i64) * win[i];
                energy += x * x;
                *v = Complex::new(x, 0.0);
            }
            plan.forward(sp);
        }
        if energy < 1e-18 {
            prev_a = None;
            continue;
        }
        let mut maxmag = 0.0f32;
        for kb in 0..nb {
            let mut m = Complex::ZERO;
            for sp in &spec {
                m += sp[kb];
            }
            mag[kb] = m.norm();
            ph[kb] = (m.im as f64).atan2(m.re as f64);
            maxmag = maxmag.max(mag[kb]);
        }

        let mut reset = pos.locked || maxmag <= 1e-12;
        if let (false, Some(pa)) = (reset, prev_a) {
            // Instantaneous frequency of each peak from a reference frame `h` samples earlier:
            // the previous frame (the actual analysis hop) when that hop is unambiguous, else an
            // extra frame a fixed eighth of a window back.
            let ha = a - pa;
            let h = if (1..=hs as i64).contains(&ha) {
                // `ref_ph` still holds the previous frame's analysis phases.
                ha as f64
            } else {
                let s2 = start - (hs / 2) as i64;
                for (i, v) in aux.iter_mut().enumerate() {
                    *v = Complex::new(mix_at(inputs, s2 + i as i64) * win[i], 0.0);
                }
                plan.forward(&mut aux);
                for kb in 0..nb {
                    ref_ph[kb] = (aux[kb].im as f64).atan2(aux[kb].re as f64);
                }
                (hs / 2) as f64
            };
            find_peaks(&mag, maxmag, &mut peaks);
            thetas.clear();
            for &p in &peaks {
                let omega = TWO_PI * p as f64 / n as f64;
                let dphi = wrap_phase(ph[p] - ref_ph[p] - omega * h);
                let inst = omega + dphi / h;
                let sp = syn[p] + inst * hs as f64;
                thetas.push(wrap_phase(sp - ph[p]));
            }
            // Identity phase locking: every bin in a peak's region of influence (up to the
            // magnitude minimum towards the next peak) turns by the peak's rotation.
            let mut lo = 0;
            for (i, &p) in peaks.iter().enumerate() {
                let hi = match peaks.get(i + 1) {
                    Some(&q) => (p..q)
                        .min_by(|&x, &y| mag[x].total_cmp(&mag[y]))
                        .unwrap_or(p),
                    None => nb - 1,
                };
                let th = thetas[i];
                let r = Complex::from_polar(1.0, th as f32);
                for kb in lo..=hi {
                    syn[kb] = ph[kb] + th;
                    rot[kb] = r;
                }
                lo = hi + 1;
            }
        } else {
            reset = true;
        }
        if reset {
            syn.copy_from_slice(&ph);
            rot.fill(Complex::ONE);
        }
        // `ref_ph` holds this frame's analysis phases for the next frame's hop.
        ref_ph.copy_from_slice(&ph);
        prev_a = Some(a);

        if let Some(p) = formant {
            envelope.compute(&mag, maxmag, &mut env);
            for kb in 0..nb {
                let x = kb as f64 * p;
                let e = if x >= (nb - 1) as f64 {
                    env[nb - 1]
                } else {
                    let i = x as usize;
                    let f = (x - i as f64) as f32;
                    env[i] + (env[i + 1] - env[i]) * f
                };
                gain[kb] = (e - env[kb]).clamp(-4.6, 4.6).exp();
            }
        }

        for (c, sp) in spec.iter_mut().enumerate() {
            for kb in 0..nb {
                sp[kb] = (sp[kb] * rot[kb]).scale(gain[kb]);
            }
            plan.inverse_hermitian(sp);
            let o = &mut *outs[c];
            for (i, v) in sp.iter().enumerate() {
                let u = b - half as i64 + i as i64;
                if u >= 0 && u < len {
                    o[u as usize] += v.re * win[i] * norm;
                }
            }
        }
    }
}

/// Local maxima over ±2 bins above -120 dB of the frame's peak; never empty.
fn find_peaks(mag: &[f32], maxmag: f32, out: &mut Vec<usize>) {
    out.clear();
    let floor = maxmag * 1e-6;
    let n = mag.len();
    let at = |i: isize| -> f32 {
        if i < 0 || i as usize >= n {
            0.0
        } else {
            mag[i as usize]
        }
    };
    for (k, &m) in mag.iter().enumerate() {
        let ki = k as isize;
        if m > floor && m > at(ki - 1) && m > at(ki - 2) && m >= at(ki + 1) && m >= at(ki + 2) {
            out.push(k);
        }
    }
    if out.is_empty() {
        let best = (0..n)
            .max_by(|&a, &b| mag[a].total_cmp(&mag[b]))
            .unwrap_or(0);
        out.push(best);
    }
}

/// Spectral envelope (natural log of magnitude) by the "true envelope" method: the real cepstrum
/// low-pass liftered (flat to `lifter / 2` samples of quefrency, raised-cosine taper to
/// `lifter`), iterated with the spectrum raised to the envelope wherever it dips below, so the
/// envelope rides on the harmonic peaks instead of averaging them with the valleys between.
///
/// The envelope holds no detail finer than the lifter, so it is computed on a peak-held,
/// decimated copy of the spectrum (a few hundred bins) and interpolated back: the iterations
/// cost a fraction of one full-size FFT each.
struct Envelope {
    plan: FftPlan,
    /// Full-size bins per coarse bin.
    decim: usize,
    lifter: usize,
    cep: Vec<Complex>,
    work: Vec<f32>,
    coarse: Vec<f32>,
}

impl Envelope {
    fn new(n: usize, lifter: usize) -> Self {
        let m = (4 * lifter)
            .next_power_of_two()
            .clamp(64, n)
            .max(512.min(n));
        Self {
            plan: FftPlan::new(m),
            decim: n / m,
            lifter: lifter.min(m / 2 - 1),
            cep: vec![Complex::ZERO; m],
            work: vec![0.0; m / 2 + 1],
            coarse: vec![0.0; m / 2 + 1],
        }
    }

    /// `env[k]` = log envelope at bin `k` of `mag` (bins `0..=n/2` of an `n`-point spectrum).
    fn compute(&mut self, mag: &[f32], maxmag: f32, env: &mut [f32]) {
        const ITERATIONS: usize = 40;
        let m = self.plan.len();
        let mb = m / 2 + 1;
        let d = self.decim;
        let floor = (maxmag * 1e-5).max(1e-20);
        for (j, w) in self.work.iter_mut().enumerate() {
            let lo = (j * d).saturating_sub(d / 2);
            let hi = (j * d + d.div_ceil(2)).min(mag.len());
            let peak = mag[lo..hi.max(lo + 1).min(mag.len())]
                .iter()
                .copied()
                .fold(0.0f32, f32::max);
            *w = peak.max(floor).ln();
        }
        let lifter = self.lifter;
        let flat = lifter / 2;
        for it in 0..ITERATIONS {
            for (k, c) in self.cep.iter_mut().enumerate() {
                *c = Complex::new(self.work[if k < mb { k } else { m - k }], 0.0);
            }
            self.plan.inverse(&mut self.cep);
            for (q, c) in self.cep.iter_mut().enumerate() {
                let qq = q.min(m - q);
                let w = if qq <= flat {
                    1.0
                } else if qq < lifter {
                    let x = (qq - flat) as f64 / (lifter - flat) as f64;
                    (0.5 + 0.5 * (PI * x).cos()) as f32
                } else {
                    0.0
                };
                *c = c.scale(w);
            }
            self.plan.forward(&mut self.cep);
            let mut worst = 0.0f32;
            for ((e, w), c) in self
                .coarse
                .iter_mut()
                .zip(self.work.iter_mut())
                .zip(&self.cep)
            {
                *e = c.re;
                worst = worst.max(*w - *e);
                *w = w.max(*e);
            }
            // Within ~1 dB of every peak: good enough.
            if it > 0 && worst < 0.115 {
                break;
            }
        }
        for (k, e) in env.iter_mut().enumerate() {
            let x = k as f64 / d as f64;
            let i = (x as usize).min(mb - 1);
            let f = (x - i as f64) as f32;
            let next = self.coarse[(i + 1).min(mb - 1)];
            *e = self.coarse[i] + (next - self.coarse[i]) * f;
        }
    }
}

// ---------------------------------------------------------------------------------------------
// WSOLA (Beats)

fn wsola_grain(sr: f64) -> usize {
    (((0.03 * sr).round() as usize) / 2 * 2).max(64)
}

fn wsola(
    inputs: &[&[f32]],
    tm: &TimeMap,
    t0: f64,
    outs: &mut [&mut [f32]],
    sr: f64,
    onsets: &[Onset],
) {
    let l = wsola_grain(sr);
    let hs = l / 2;
    let half = (l / 2) as i64;
    let delta = ((0.010 * sr).round() as i64).max(1);
    let win = hann(l);
    let len = outs[0].len() as i64;
    let mut reference = vec![0.0f32; hs];
    let mut prev: Option<i64> = None;
    let mut k: i64 = 0;
    loop {
        let b = k * hs as i64;
        k += 1;
        if b - half >= len {
            break;
        }
        let t = b as f64 + t0;
        let fp = frame_pos(t, tm.at(t), onsets, half as f64);
        let c0 = fp.a.round() as i64;
        let pos = match prev {
            Some(pp) if !fp.locked => {
                // The input that would naturally follow the previous grain over the overlap.
                let natural = pp + hs as i64 - half;
                for (n, r) in reference.iter_mut().enumerate() {
                    *r = mix_at(inputs, natural + n as i64);
                }
                best_match(inputs, &reference, c0, delta, fp.lb, fp.ub, half)
            }
            _ => c0,
        };
        prev = Some(pos);
        for (n, &w) in win.iter().enumerate() {
            let u = b - half + n as i64;
            if u < 0 || u >= len {
                continue;
            }
            let src = pos - half + n as i64;
            for (c, o) in outs.iter_mut().enumerate() {
                o[u as usize] += w * sample_at(inputs[c], src);
            }
        }
    }
}

/// The grain centre within `c0 ± delta` (and `[lb, ub]`) whose first half best matches
/// `reference` (normalised cross-correlation): coarse search in steps of 2, then refined.
fn best_match(
    inputs: &[&[f32]],
    reference: &[f32],
    c0: i64,
    delta: i64,
    lb: f64,
    ub: f64,
    half: i64,
) -> i64 {
    let ref_energy: f32 = reference.iter().map(|v| v * v).sum();
    if ref_energy < 1e-12 {
        return c0;
    }
    let lo = (c0 - delta).max(if lb.is_finite() {
        lb.ceil() as i64
    } else {
        i64::MIN
    });
    let hi = (c0 + delta).min(if ub.is_finite() {
        ub.floor() as i64
    } else {
        i64::MAX
    });
    if lo > hi {
        return c0;
    }
    let score = |c: i64| -> f32 {
        let s = c - half;
        let mut xy = 0.0f32;
        let mut yy = 0.0f32;
        for (n, &r) in reference.iter().enumerate() {
            let y = mix_at(inputs, s + n as i64);
            xy += r * y;
            yy += y * y;
        }
        xy / (yy + 1e-9).sqrt()
    };
    let mut best = c0.clamp(lo, hi);
    let mut best_score = score(best);
    let mut d = 2;
    while d <= delta {
        for c in [c0 - d, c0 + d] {
            if c >= lo && c <= hi {
                let sc = score(c);
                if sc > best_score {
                    best_score = sc;
                    best = c;
                }
            }
        }
        d += 2;
    }
    let centre = best;
    for c in [centre - 1, centre + 1] {
        if c >= lo && c <= hi {
            let sc = score(c);
            if sc > best_score {
                best_score = sc;
                best = c;
            }
        }
    }
    best
}

// ---------------------------------------------------------------------------------------------
// Resampling (Repitch and the pitch-shift read-out)

/// Kaiser-windowed sinc, tabulated; the cutoff scales the kernel so downsampling is anti-aliased.
struct Sinc {
    table: Vec<f32>,
}

const SINC_ZEROS: usize = 16;
const SINC_OVERSAMPLE: usize = 512;

impl Sinc {
    fn new() -> Self {
        let beta = 9.0;
        let i0b = bessel_i0(beta);
        let size = SINC_ZEROS * SINC_OVERSAMPLE + 2;
        let table = (0..size)
            .map(|i| {
                let u = i as f64 / SINC_OVERSAMPLE as f64;
                if u >= SINC_ZEROS as f64 {
                    return 0.0;
                }
                let s = if u == 0.0 {
                    1.0
                } else {
                    (PI * u).sin() / (PI * u)
                };
                let r = u / SINC_ZEROS as f64;
                let w = bessel_i0(beta * (1.0 - r * r).max(0.0).sqrt()) / i0b;
                (s * w) as f32
            })
            .collect();
        Self { table }
    }

    /// Half-width of the kernel in input samples at cutoff `fc` (relative to Nyquist).
    fn reach(&self, fc: f64) -> f64 {
        SINC_ZEROS as f64 / fc.clamp(0.01, 1.0)
    }

    #[inline]
    fn kernel(&self, u: f64) -> f32 {
        let x = u * SINC_OVERSAMPLE as f64;
        let i = x as usize;
        if i + 1 >= self.table.len() {
            return 0.0;
        }
        let f = (x - i as f64) as f32;
        self.table[i] + (self.table[i + 1] - self.table[i]) * f
    }

    /// `x` at fractional position `pos`, band-limited to `fc` (1 = full band), DC gain 1.
    fn sample(&self, x: &[f32], pos: f64, fc: f64) -> f32 {
        let fc = fc.clamp(0.01, 1.0);
        let reach = self.reach(fc);
        if !pos.is_finite() || pos + reach < 0.0 || pos - reach > x.len() as f64 {
            return 0.0;
        }
        let first = (pos - reach).floor() as i64 + 1;
        let last = (pos + reach).ceil() as i64 - 1;
        let mut acc = 0.0f32;
        let mut wsum = 0.0f32;
        for i in first..=last {
            let w = self.kernel(((i as f64 - pos) * fc).abs());
            wsum += w;
            acc += w * sample_at(x, i);
        }
        if wsum.abs() < 1e-9 {
            0.0
        } else {
            acc / wsum
        }
    }
}

fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    let q = x * x / 4.0;
    for k in 1..64 {
        term *= q / (k * k) as f64;
        sum += term;
        if term < 1e-12 * sum {
            break;
        }
    }
    sum
}

fn varispeed(inputs: &[&[f32]], map: &dyn Fn(f64) -> f64, outs: &mut [&mut [f32]]) {
    let sinc = Sinc::new();
    let len = outs[0].len();
    let mut pos = map(0.0);
    let mut speed = 1.0;
    for i in 0..len {
        let next = if i + 1 < len {
            map((i + 1) as f64)
        } else {
            pos + speed
        };
        speed = next - pos;
        let fc = 1.0 / speed.abs().max(1.0);
        for (c, o) in outs.iter_mut().enumerate() {
            o[i] = sinc.sample(inputs[c], pos, fc);
        }
        pos = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn settings(mode: StretchMode) -> StretchSettings {
        StretchSettings {
            mode,
            ..StretchSettings::default()
        }
    }

    fn sine(freq: f64, len: usize, amp: f32) -> Vec<f32> {
        (0..len)
            .map(|i| amp * (TWO_PI * freq * i as f64 / SR as f64).sin() as f32)
            .collect()
    }

    /// Frequency from interpolated rising zero crossings over `x[from..to]`.
    fn zc_freq(x: &[f32], from: usize, to: usize) -> f64 {
        let mut first = None;
        let mut last = 0.0;
        let mut count = 0;
        for i in from.max(1)..to {
            let (a, b) = (x[i - 1] as f64, x[i] as f64);
            if a < 0.0 && b >= 0.0 {
                let t = (i - 1) as f64 + a / (a - b);
                if first.is_none() {
                    first = Some(t);
                }
                last = t;
                count += 1;
            }
        }
        (count - 1) as f64 / (last - first.unwrap()) * SR as f64
    }

    fn cents(f: f64, want: f64) -> f64 {
        1200.0 * (f / want).log2()
    }

    fn rms(x: &[f32]) -> f64 {
        (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len() as f64).sqrt()
    }

    fn db(x: f64) -> f64 {
        20.0 * x.log10()
    }

    /// Width (ms) between 10% and 90% of the cumulative energy in `centre ± 30 ms`, and the share
    /// of that energy arriving more than 1 ms before `centre` (pre-echo).
    fn spread(x: &[f32], centre: usize) -> (f64, f64) {
        let w = (0.03 * SR) as usize;
        let seg = &x[centre - w..(centre + w).min(x.len())];
        let total: f64 = seg.iter().map(|v| (*v as f64).powi(2)).sum();
        let mut acc = 0.0;
        let (mut t10, mut t90) = (None, None);
        for (i, v) in seg.iter().enumerate() {
            acc += (*v as f64).powi(2);
            if t10.is_none() && acc >= 0.1 * total {
                t10 = Some(i);
            }
            if t90.is_none() && acc >= 0.9 * total {
                t90 = Some(i);
            }
        }
        let pre: f64 = seg[..w - (0.001 * SR) as usize]
            .iter()
            .map(|v| (*v as f64).powi(2))
            .sum();
        let width = (t90.unwrap() - t10.unwrap()) as f64 / SR as f64 * 1000.0;
        (width, pre / total)
    }

    fn click_train(len: usize, first: usize, period: usize) -> (Vec<f32>, Vec<usize>) {
        let mut x = vec![0.0f32; len];
        let mut at = Vec::new();
        let mut i = first;
        while i < len {
            // A short decaying burst: a realistic click with a sharp attack.
            for j in 0..96 {
                if i + j < len {
                    let d = (-(j as f32) / 16.0).exp();
                    x[i + j] += d * if j % 2 == 0 { 0.9 } else { -0.7 };
                }
            }
            at.push(i);
            i += period;
        }
        (x, at)
    }

    #[test]
    fn stretch_keeps_pitch_and_sets_duration() {
        let x = sine(440.0, 48_000, 0.5);
        for mode in [StretchMode::Tonal, StretchMode::Beats] {
            for ratio in [1.5, 0.75] {
                let y = stretch(&x, ratio, &settings(mode));
                assert_eq!(y.len(), (48_000.0 * ratio).round() as usize);
                let f = zc_freq(&y, 4800, y.len() - 4800);
                let c = cents(f, 440.0);
                eprintln!("{mode:?} x{ratio}: {f:.3} Hz ({c:+.3} cents)");
                assert!(c.abs() < 3.0, "{mode:?} x{ratio}: {f} Hz");
            }
        }
    }

    #[test]
    fn pitch_shift_a_fifth() {
        let x = sine(440.0, 48_000, 0.5);
        let p = 2f64.powf(7.0 / 12.0);
        let want = 440.0 * p;
        for mode in [StretchMode::Tonal, StretchMode::Beats] {
            for ratio in [1.0, 1.25] {
                let s = StretchSettings {
                    pitch_ratio: p,
                    ..settings(mode)
                };
                let y = stretch(&x, ratio, &s);
                assert_eq!(y.len(), (48_000.0 * ratio).round() as usize);
                let f = zc_freq(&y, 4800, y.len() - 4800);
                let c = cents(f, want);
                let level = db(rms(&y[4800..y.len() - 4800]) / rms(&x));
                eprintln!(
                    "{mode:?} +7st x{ratio}: {f:.3} Hz ({c:+.3} cents), level {level:+.2} dB"
                );
                assert!(c.abs() < 5.0, "{mode:?}: {f} Hz, want {want}");
                assert!(level.abs() < 1.0, "{mode:?}: level {level} dB");
            }
        }
        // Repitch ignores pitch_ratio: half speed is an octave down.
        let s = StretchSettings {
            pitch_ratio: p,
            ..settings(StretchMode::Repitch)
        };
        let y = stretch(&x, 2.0, &s);
        let f = zc_freq(&y, 4800, y.len() - 4800);
        assert!(cents(f, 220.0).abs() < 1.0, "repitch: {f}");
    }

    #[test]
    fn steady_sine_keeps_its_level() {
        let x = sine(440.0, 48_000, 0.5);
        let r0 = rms(&x);
        for mode in [StretchMode::Tonal, StretchMode::Beats] {
            for ratio in [1.5, 0.75, 1.33] {
                let y = stretch(&x, ratio, &settings(mode));
                let body = &y[4800..y.len() - 4800];
                let lv: Vec<f64> = body.chunks(1024).map(|c| db(rms(c) / r0)).collect();
                let lo = lv.iter().copied().fold(f64::INFINITY, f64::min);
                let hi = lv.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                let mean = db(rms(body) / r0);
                eprintln!(
                    "{mode:?} x{ratio}: level {mean:+.3} dB, AM {:.3} dB",
                    hi - lo
                );
                assert!(mean.abs() < 1.0, "{mode:?} x{ratio}: level {mean} dB");
                assert!(
                    hi - lo < 0.5,
                    "{mode:?} x{ratio}: modulation {} dB",
                    hi - lo
                );
            }
        }
    }

    #[test]
    fn transients_stay_sharp() {
        let (x, at) = click_train(48_000, 6000, 12_000);
        let ratio = 1.5;
        let measure = |y: &[f32]| {
            at.iter()
                .map(|&i| spread(y, (i as f64 * ratio).round() as usize))
                .fold((0.0f64, 0.0f64), |(w, p), (w2, p2)| (w.max(w2), p.max(p2)))
        };
        let plain = StretchOptions {
            transients: false,
            ..StretchOptions::default()
        };
        let pv_plain = stretch_with(&x, ratio, &settings(StretchMode::Tonal), &plain);
        let pv = stretch(&x, ratio, &settings(StretchMode::Tonal));
        let ws = stretch(&x, ratio, &settings(StretchMode::Beats));
        let (w_plain, pre_plain) = measure(&pv_plain);
        let (w_pv, pre_pv) = measure(&pv);
        let (w_ws, pre_ws) = measure(&ws);
        let w_src = spread(&x, at[1]).0;
        eprintln!(
            "10-90% energy width: source {w_src:.3} ms, plain PV {w_plain:.3} ms (pre-echo {pre_plain:.4}), \
             Tonal {w_pv:.3} ms (pre {pre_pv:.4}), Beats {w_ws:.3} ms (pre {pre_ws:.4})"
        );
        assert!(w_pv < 0.5 * w_plain, "tonal {w_pv} vs plain {w_plain}");
        assert!(pre_pv < 0.01 && pre_pv < pre_plain);
        assert!(w_pv < w_src + 1.0, "tonal {w_pv} ms");
        assert!(
            w_ws < w_src + 2.0 && pre_ws < 0.01,
            "beats {w_ws} ms, pre {pre_ws}"
        );
    }

    #[test]
    fn no_clicks_on_a_stretched_sine() {
        let x = sine(440.0, 48_000, 0.5);
        let own = x
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max);
        for mode in [StretchMode::Tonal, StretchMode::Beats, StretchMode::Repitch] {
            for ratio in [1.5, 0.75] {
                let y = stretch(&x, ratio, &settings(mode));
                let d = y
                    .windows(2)
                    .map(|w| (w[1] - w[0]).abs())
                    .fold(0.0, f32::max);
                eprintln!("{mode:?} x{ratio}: max step {d:.4} (source {own:.4})");
                // Repitch moves the pitch (x0.75 is 587 Hz), so its bound scales with speed.
                let bound = own
                    * 1.15
                    * if mode == StretchMode::Repitch {
                        1.0 / ratio as f32
                    } else {
                        1.0
                    };
                assert!(d < bound, "{mode:?} x{ratio}: step {d} vs {own}");
                assert!(
                    y[0].abs() < 1e-3 && y[y.len() - 1].abs() < 1e-3,
                    "edges fade"
                );
            }
        }
    }

    #[test]
    fn formants_stay_put() {
        // A 125 Hz pulse train through a 1 kHz band-pass resonance (bandwidth 500 Hz).
        let len = 48_000;
        let w0 = TWO_PI * 1000.0 / SR as f64;
        let r = (-PI * 500.0 / SR as f64).exp();
        let (a1, a2) = (2.0 * r * w0.cos(), -r * r);
        let (mut y1, mut y2, mut x2) = (0.0f64, 0.0f64, 0.0f64);
        let mut x1 = 0.0f64;
        let x: Vec<f32> = (0..len)
            .map(|i| {
                let e = if i % 384 == 0 { 1.0 } else { 0.0 };
                let y = (e - x2) * 0.05 + a1 * y1 + a2 * y2;
                x2 = x1;
                x1 = e;
                y2 = y1;
                y1 = y;
                y as f32
            })
            .collect();
        // Envelope peak: the strongest harmonic of `f0` in 400..2500 Hz and its two neighbours,
        // a parabola through their levels (dB) over frequency.
        let peak = |y: &[f32], f0: f64| -> f64 {
            let n = 32768;
            let plan = FftPlan::new(n);
            let win = hann(n);
            let off = (y.len() - n) / 2;
            let mut buf: Vec<Complex> = (0..n)
                .map(|i| Complex::new(y[off + i] * win[i], 0.0))
                .collect();
            plan.forward(&mut buf);
            let hz = SR as f64 / n as f64;
            let level = |f: f64| -> f64 {
                let (a, b) = (
                    ((f - f0 / 3.0) / hz) as usize,
                    ((f + f0 / 3.0) / hz) as usize,
                );
                let m = (a..b).map(|k| buf[k].norm()).fold(0.0f32, f32::max);
                db(m as f64 + 1e-12)
            };
            let harmonics: Vec<f64> = (1..)
                .map(|h| h as f64 * f0)
                .skip_while(|&f| f < 400.0)
                .take_while(|&f| f < 2500.0)
                .collect();
            let i = (1..harmonics.len() - 1)
                .max_by(|&a, &b| level(harmonics[a]).total_cmp(&level(harmonics[b])))
                .unwrap();
            let (l, c, r) = (
                level(harmonics[i - 1]),
                level(harmonics[i]),
                level(harmonics[i + 1]),
            );
            let d = 0.5 * (l - r) / (l - 2.0 * c + r);
            harmonics[i] + d.clamp(-1.0, 1.0) * f0
        };
        let p = 2f64.powf(5.0 / 12.0);
        let shifted = |preserve: bool| {
            let s = StretchSettings {
                pitch_ratio: p,
                preserve_formants: preserve,
                ..settings(StretchMode::Tonal)
            };
            peak(&stretch(&x, 1.0, &s), 125.0 * p)
        };
        let f_src = peak(&x, 125.0);
        let f_keep = shifted(true);
        let f_move = shifted(false);
        eprintln!("formant peak: source {f_src:.1} Hz, preserved {f_keep:.1} Hz, plain shift {f_move:.1} Hz");
        // The peak is read off the harmonics nearest the formant, so it moves in steps of the
        // harmonic spacing: this checks the direction only. `formant_envelope_is_kept_across_voices`
        // measures the whole envelope.
        assert!((f_src - 1000.0).abs() < 100.0, "source formant at {f_src}");
        assert!((f_move - f_src * p).abs() < 60.0, "moved to {f_move}");
        assert!(
            (f_keep - f_src).abs() < 0.4 * (f_move - f_src).abs(),
            "preserved at {f_keep}, source {f_src}, plain {f_move}"
        );
    }

    /// A pulse train at `f0` through a two-pole resonance at `f` (bandwidth `bw`), and the
    /// resonance's level (dB) at any frequency.
    fn voice(f0: f64, f: f64, bw: f64, len: usize) -> (Vec<f32>, impl Fn(f64) -> f64) {
        let sr = SR as f64;
        let w0 = TWO_PI * f / sr;
        let r = (-PI * bw / sr).exp();
        let (a1, a2) = (2.0 * r * w0.cos(), -r * r);
        let period = sr / f0;
        let (mut y1, mut y2, mut x1, mut x2) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
        let mut next = 0.0;
        let x = (0..len)
            .map(|i| {
                let e = if i as f64 >= next {
                    next += period;
                    1.0
                } else {
                    0.0
                };
                let y = (e - x2) * 0.05 + a1 * y1 + a2 * y2;
                x2 = x1;
                x1 = e;
                y2 = y1;
                y1 = y;
                y as f32
            })
            .collect();
        let response = move |hz: f64| {
            let w = TWO_PI * hz / sr;
            let z1 = Complex::new(w.cos() as f32, -w.sin() as f32);
            let z2 = z1 * z1;
            let num = (Complex::ONE - z2).scale(0.05);
            let den = Complex::ONE - z1.scale(a1 as f32) - z2.scale(a2 as f32);
            db((num.norm() / den.norm()) as f64 + 1e-12)
        };
        (x, response)
    }

    /// RMS (dB) of how far the harmonics of `f0` in 200..4000 Hz sit from `target` (levels
    /// relative to their own mean, so overall gain does not count).
    fn envelope_error(y: &[f32], f0: f64, target: &dyn Fn(f64) -> f64) -> f64 {
        let n = 32768;
        let plan = FftPlan::new(n);
        let win = hann(n);
        let off = (y.len() - n) / 2;
        let mut buf: Vec<Complex> = (0..n)
            .map(|i| Complex::new(y[off + i] * win[i], 0.0))
            .collect();
        plan.forward(&mut buf);
        let hz = SR as f64 / n as f64;
        let d: Vec<f64> = (1..)
            .map(|h| h as f64 * f0)
            .skip_while(|&f| f < 200.0)
            .take_while(|&f| f < 4000.0)
            .map(|f| {
                let (a, b) = (
                    ((f - f0 / 3.0) / hz) as usize,
                    ((f + f0 / 3.0) / hz) as usize,
                );
                let m = (a..b).map(|k| buf[k].norm()).fold(0.0f32, f32::max);
                db(m as f64 + 1e-12) - target(f)
            })
            .collect();
        let mean = d.iter().sum::<f64>() / d.len() as f64;
        (d.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / d.len() as f64).sqrt()
    }

    #[test]
    fn formant_envelope_is_kept_across_voices() {
        let len = 48_000;
        let (mut kept, mut moved) = (Vec::new(), Vec::new());
        for &(f0, f, bw) in &[
            (110.0, 700.0, 150.0),
            (110.0, 1500.0, 300.0),
            (220.0, 900.0, 200.0),
            (220.0, 2000.0, 400.0),
        ] {
            let (x, response) = voice(f0, f, bw, len);
            for &st in &[-5.0f64, 5.0, 12.0] {
                let p = 2f64.powf(st / 12.0);
                let run = |preserve: bool| {
                    let s = StretchSettings {
                        pitch_ratio: p,
                        preserve_formants: preserve,
                        ..settings(StretchMode::Tonal)
                    };
                    envelope_error(&stretch(&x, 1.0, &s), f0 * p, &response)
                };
                let (k, m) = (run(true), run(false));
                eprintln!(
                    "f0 {f0} formant {f} bw {bw} shift {st:+}: kept {k:.1} dB, moved {m:.1} dB"
                );
                assert!(
                    k < m,
                    "f0 {f0} formant {f} shift {st}: kept {k:.1} dB, moved {m:.1} dB"
                );
                kept.push(k);
                moved.push(m);
            }
        }
        let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
        let (k, m) = (mean(&kept), mean(&moved));
        eprintln!("envelope error: kept {k:.2} dB, moved {m:.2} dB");
        // Measured: 1.6 dB kept against 6.8 dB moved, worst for narrow formants (the envelope's
        // resolution is the 2 ms lifter, ~500 Hz).
        assert!(k < 2.5 && k < 0.4 * m, "kept {k:.2} dB vs moved {m:.2} dB");
    }

    #[test]
    fn piecewise_map_places_events() {
        // Output 0..24000 plays input 0..12000 (x2 slower), then input runs 1.5x fast: a click at
        // input 36000 belongs at output 24000 + 24000 / 1.5 = 40000.
        let len = 48_000;
        let mut x = sine(220.0, len, 0.2);
        let (clicks, _) = click_train(len, 36_000, len);
        for (v, c) in x.iter_mut().zip(&clicks) {
            *v += c;
        }
        let map = |i: f64| {
            if i < 24_000.0 {
                i / 2.0
            } else {
                12_000.0 + (i - 24_000.0) * 1.5
            }
        };
        for mode in [StretchMode::Tonal, StretchMode::Beats, StretchMode::Repitch] {
            let mut l = vec![0.0; len];
            let mut r = vec![0.0; len];
            stretch_mapped(&x, &x, &map, &mut l, &mut r, &settings(mode));
            let k = (30_000..46_000)
                .max_by(|&a, &b| l[a].abs().total_cmp(&l[b].abs()))
                .unwrap();
            let err_ms = (k as f64 - 40_000.0) / SR as f64 * 1000.0;
            eprintln!("{mode:?}: click at output {k} ({err_ms:+.3} ms)");
            assert!(err_ms.abs() < 1.0, "{mode:?}: click at {k}");
            assert_eq!(l, r);
        }
    }

    #[test]
    fn unity_is_transparent() {
        let len = 48_000;
        let (clicks, _) = click_train(len, 10_000, 9_000);
        let x: Vec<f32> = sine(330.0, len, 0.3)
            .iter()
            .zip(sine(1234.5, len, 0.1))
            .zip(&clicks)
            .map(|((a, b), c)| a + b + 0.5 * c)
            .collect();
        for mode in [StretchMode::Tonal, StretchMode::Beats, StretchMode::Repitch] {
            let y = stretch(&x, 1.0, &settings(mode));
            let body = 100..len - 100;
            let err: Vec<f32> = body.clone().map(|i| y[i] - x[i]).collect();
            let snr = db(rms(&x[body]) / rms(&err).max(1e-12));
            eprintln!("{mode:?} unity SNR {snr:.1} dB");
            assert!(snr > 60.0, "{mode:?}: SNR {snr} dB");
        }
    }

    #[test]
    fn stereo_image_and_garbage_input() {
        let len = 24_000;
        let l = sine(440.0, len, 0.5);
        let r: Vec<f32> = sine(440.0, len, 0.25);
        for mode in [StretchMode::Tonal, StretchMode::Beats, StretchMode::Repitch] {
            let out = 36_000;
            let (mut ol, mut or) = (vec![0.0; out], vec![0.0; out]);
            stretch_mapped(&l, &r, &|i| i / 1.5, &mut ol, &mut or, &settings(mode));
            let ratio = rms(&ol[4800..31_000]) / rms(&or[4800..31_000]);
            assert!((db(ratio) - db(2.0)).abs() < 0.2, "{mode:?}: L/R {ratio}");
            // A map that misbehaves and inputs that are empty never produce NaNs.
            let s = StretchSettings {
                pitch_ratio: f64::NAN,
                ..settings(mode)
            };
            stretch_mapped(
                &[],
                &l,
                &|i| if i > 100.0 { f64::NAN } else { i * 3.0 },
                &mut ol,
                &mut or,
                &s,
            );
            assert!(ol
                .iter()
                .chain(&or)
                .all(|v| v.is_finite() && v.abs() <= 16.0));
            assert!(stretch(&[], 2.0, &s).is_empty());
        }
    }
}
