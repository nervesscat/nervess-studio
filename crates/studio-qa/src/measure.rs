//! Signal measurements: each takes rendered audio and returns a number with a unit.

use crate::spectrum::{band_power, bin_hz, power_spectrum, ratio_db};

/// Power that is not on the harmonic grid of `f0` (multiples of `f0 / 2`, so a sub-oscillator
/// an octave down counts as harmonic), relative to the power on it, in dB, over 30 Hz ..
/// min(20 kHz, 0.95 Nyquist). For a steady pitched tone this is the aliasing (plus noise).
///
/// A grid line owns the bins within ±max(4 bins, 1.5 %) of it, which covers the window's main
/// lobe and gentle detune or vibrato.
pub fn off_grid_db(x: &[f32], sr: f32, f0: f32) -> f32 {
    let n = x.len();
    let spec = power_spectrum(x);
    let top = (20_000.0f32).min(0.475 * sr);
    let step = f0 / 2.0;
    let (mut on, mut off) = (0.0f64, 0.0f64);
    for (k, p) in spec.iter().enumerate() {
        let f = bin_hz(k, n, sr);
        if !(30.0..=top).contains(&f) {
            continue;
        }
        let h = (f / step).round().max(1.0) * step;
        let tol = (4.0 * sr / n as f32).max(0.015 * h);
        if (f - h).abs() <= tol {
            on += p;
        } else {
            off += p;
        }
    }
    ratio_db(off, on)
}

/// Mean, the DC offset.
pub fn mean(x: &[f32]) -> f32 {
    (x.iter().map(|v| *v as f64).sum::<f64>() / x.len().max(1) as f64) as f32
}

pub fn rms(x: &[f32]) -> f32 {
    ((x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len().max(1) as f64).sqrt()) as f32
}

pub fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
}

/// Pearson correlation of left and right: +1 mono, 0 unrelated, -1 out of phase.
pub fn correlation(l: &[f32], r: &[f32]) -> f32 {
    let (ml, mr) = (mean(l) as f64, mean(r) as f64);
    let (mut lr, mut ll, mut rr) = (0.0f64, 0.0f64, 0.0f64);
    for (a, b) in l.iter().zip(r) {
        let (a, b) = (*a as f64 - ml, *b as f64 - mr);
        lr += a * b;
        ll += a * a;
        rr += b * b;
    }
    if ll < 1e-20 || rr < 1e-20 {
        return 1.0;
    }
    (lr / (ll * rr).sqrt()) as f32
}

/// Level of the mono sum relative to the louder channel, in dB: about 0 for mono content,
/// -3 for unrelated channels, very negative when the channels cancel.
pub fn mono_loss_db(l: &[f32], r: &[f32]) -> f32 {
    let m: Vec<f32> = l.iter().zip(r).map(|(a, b)| 0.5 * (a + b)).collect();
    let side = rms(l).max(rms(r));
    20.0 * (rms(&m).max(1e-12) / side.max(1e-12)).log10()
}

/// Short-time RMS envelope over windows of `win` samples, one value per sample (centred).
pub fn envelope(x: &[f32], win: usize) -> Vec<f32> {
    let n = x.len();
    let mut acc = vec![0.0f64; n + 1];
    for i in 0..n {
        acc[i + 1] = acc[i] + (x[i] as f64).powi(2);
    }
    (0..n)
        .map(|i| {
            let a = i.saturating_sub(win / 2);
            let b = (i + win / 2 + 1).min(n);
            ((acc[b] - acc[a]) / (b - a) as f64).sqrt() as f32
        })
        .collect()
}

/// Butterworth-ish high pass: four cascaded RBJ biquads at `hz` (48 dB/oct), for isolating the
/// broadband energy of clicks above a tone's own harmonics.
pub fn high_pass(x: &[f32], hz: f32, sr: f32) -> Vec<f32> {
    let w = 2.0 * std::f64::consts::PI * hz as f64 / sr as f64;
    let (s, c) = w.sin_cos();
    let mut y: Vec<f64> = x.iter().map(|v| *v as f64).collect();
    for q in [0.541f64, 1.307, 0.541, 1.307] {
        let alpha = s / (2.0 * q);
        let a0 = 1.0 + alpha;
        let b0 = (1.0 + c) / 2.0 / a0;
        let b1 = -(1.0 + c) / a0;
        let a1 = -2.0 * c / a0;
        let a2 = (1.0 - alpha) / a0;
        let (mut x1, mut x2, mut y1, mut y2) = (0.0, 0.0, 0.0, 0.0);
        for v in y.iter_mut() {
            let x0 = *v;
            let out = b0 * x0 + b1 * x1 + b0 * x2 - a1 * y1 - a2 * y2;
            x2 = x1;
            x1 = x0;
            y2 = y1;
            y1 = out;
            *v = out;
        }
    }
    y.into_iter().map(|v| v as f32).collect()
}

/// How far a click stands out: the peak of the signal's > `hp_hz` content in `[at, at + 3 ms)`
/// relative to the peak of that content anywhere in `steady` (a stretch of the same sound held
/// still), in dB. A declicked fade reads ≤ 0 dB; a hard cut reads +10 dB and more.
///
/// `floor` is added to both sides so an event out of near-silence (a smooth tone with almost no
/// high content) does not read as a huge ratio of two tiny numbers.
pub fn click_db(
    x: &[f32],
    sr: f32,
    at: usize,
    steady: std::ops::Range<usize>,
    hp_hz: f32,
    floor: f32,
) -> f32 {
    let hf = high_pass(x, hp_hz, sr);
    let w = (0.003 * sr) as usize;
    let a = at.min(hf.len());
    let b = (at + w).min(hf.len());
    let ev = crate::measure::peak(&hf[a..b]);
    let st = crate::measure::peak(&hf[steady.start.min(hf.len())..steady.end.min(hf.len())]);
    20.0 * ((ev + floor) / (st + floor)).log10()
}

/// Seconds from `from` until the envelope first reaches `frac` of `target`.
pub fn time_to(env: &[f32], from: usize, target: f32, frac: f32, sr: f32) -> Option<f32> {
    env[from..]
        .iter()
        .position(|v| *v >= frac * target)
        .map(|i| i as f32 / sr)
}

/// Seconds from `from` until the envelope first falls to `frac` of `level`.
pub fn time_below(env: &[f32], from: usize, level: f32, frac: f32, sr: f32) -> Option<f32> {
    env[from..]
        .iter()
        .position(|v| *v <= frac * level)
        .map(|i| i as f32 / sr)
}

/// Peakiness of a decaying tail's spectrum: how far the strongest narrow peak stands above the
/// local median of the spectrum around it (±1/3 octave), in dB, between 200 Hz and 8 kHz.
/// Dense, smooth reverb tails read ~10-15 dB; a metallic, ringing tail with a few strong modes
/// reads 25 dB and more.
pub fn ringing_db(x: &[f32], sr: f32) -> f32 {
    let n = x.len();
    let spec = power_spectrum(x);
    // Smooth over 3 bins so a single noisy bin is not a "mode".
    let sm: Vec<f64> = (0..spec.len())
        .map(|k| {
            let a = k.saturating_sub(1);
            let b = (k + 2).min(spec.len());
            spec[a..b].iter().sum::<f64>() / (b - a) as f64
        })
        .collect();
    let lo = crate::spectrum::hz_bin(200.0, n, sr);
    let hi = crate::spectrum::hz_bin(8000.0, n, sr).min(sm.len() - 1);
    let mut worst = f32::MIN;
    let mut k = lo;
    while k <= hi {
        let f = bin_hz(k, n, sr);
        let a = crate::spectrum::hz_bin(f / 1.26, n, sr);
        let b = crate::spectrum::hz_bin(f * 1.26, n, sr).min(sm.len() - 1);
        let mut local: Vec<f64> = sm[a..=b].to_vec();
        local.sort_by(|x, y| x.partial_cmp(y).unwrap());
        let med = local[local.len() / 2];
        worst = worst.max(ratio_db(sm[k], med));
        k += 1;
    }
    worst
}

/// Magnitude response of a device from its input and output (both white noise driven), in dB at
/// `hz`, averaged over ±1/6 octave.
pub fn response_db(input: &[f32], output: &[f32], sr: f32, hz: f32) -> f32 {
    let n = input.len();
    let si = power_spectrum(input);
    let so = power_spectrum(output);
    let (lo, hi) = (hz / 1.12, hz * 1.12);
    ratio_db(
        band_power(&so, n, sr, lo, hi),
        band_power(&si, n, sr, lo, hi),
    )
}

/// Count of subnormal, non-zero samples.
pub fn subnormals(x: &[f32]) -> usize {
    x.iter().filter(|v| v.is_subnormal()).count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::PI;

    fn naive_saw(f: f32, n: usize, sr: f32) -> Vec<f32> {
        (0..n)
            .map(|i| 2.0 * (f * i as f32 / sr).fract() - 1.0)
            .collect()
    }

    #[test]
    fn a_naive_saw_aliases_and_a_sine_does_not() {
        let sr = 48_000.0;
        let saw = naive_saw(2093.0, 16384, sr);
        let sine: Vec<f32> = (0..16384)
            .map(|i| (2.0 * PI * 2093.0 * i as f32 / sr).sin())
            .collect();
        let a = off_grid_db(&saw, sr, 2093.0);
        let b = off_grid_db(&sine, sr, 2093.0);
        assert!(a > -30.0, "naive saw {a}");
        assert!(b < -80.0, "sine {b}");
    }

    #[test]
    fn a_hard_cut_clicks_and_a_fade_does_not() {
        let sr = 48_000.0;
        let n = 24_000;
        let tone = |i: usize| 0.5 * (2.0 * PI * 110.0 * i as f32 / sr).sin();
        let cut: Vec<f32> = (0..n)
            .map(|i| if i < 12_011 { tone(i) } else { 0.0 })
            .collect();
        let fade: Vec<f32> = (0..n)
            .map(|i| tone(i) * (1.0 - (i as f32 - 12_000.0) / 480.0).clamp(0.0, 1.0))
            .collect();
        let c = click_db(&cut, sr, 12_000, 2000..10_000, 8000.0, 1e-4);
        let f = click_db(&fade, sr, 12_000, 2000..10_000, 8000.0, 1e-4);
        assert!(c > 20.0, "cut {c}");
        assert!(f < 6.0, "fade {f}");
    }

    #[test]
    fn correlation_reads_phase() {
        let a: Vec<f32> = (0..4800).map(|i| (i as f32 * 0.05).sin()).collect();
        let b: Vec<f32> = a.iter().map(|v| -v).collect();
        assert!((correlation(&a, &a) - 1.0).abs() < 1e-4);
        assert!((correlation(&a, &b) + 1.0).abs() < 1e-4);
        assert!(mono_loss_db(&a, &b) < -60.0);
    }
}
