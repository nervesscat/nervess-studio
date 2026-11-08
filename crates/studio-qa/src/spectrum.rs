//! A small FFT and the spectrum helpers the measurements need (no dependencies).

use std::f64::consts::PI;

/// In-place iterative radix-2 FFT. `re.len()` must be a power of two.
pub fn fft(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    assert!(n.is_power_of_two() && im.len() == n);
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = -2.0 * PI / len as f64;
        let (wr, wi) = (ang.cos(), ang.sin());
        for start in (0..n).step_by(len) {
            let (mut cr, mut ci) = (1.0f64, 0.0f64);
            for k in 0..len / 2 {
                let (a, b) = (start + k, start + k + len / 2);
                let tr = re[b] * cr - im[b] * ci;
                let ti = re[b] * ci + im[b] * cr;
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
                let nr = cr * wr - ci * wi;
                ci = cr * wi + ci * wr;
                cr = nr;
            }
        }
        len <<= 1;
    }
}

/// Power spectrum (|X|², bins 0..=n/2) of `x` under a 4-term Blackman-Harris window, whose
/// sidelobes (-92 dB) sit below anything measured here. `x.len()` must be a power of two.
pub fn power_spectrum(x: &[f32]) -> Vec<f64> {
    let n = x.len();
    let mut re: Vec<f64> = x
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let t = 2.0 * PI * i as f64 / n as f64;
            let w =
                0.35875 - 0.48829 * t.cos() + 0.14128 * (2.0 * t).cos() - 0.01168 * (3.0 * t).cos();
            *v as f64 * w
        })
        .collect();
    let mut im = vec![0.0; n];
    fft(&mut re, &mut im);
    (0..=n / 2).map(|k| re[k] * re[k] + im[k] * im[k]).collect()
}

/// Frequency of bin `k` of an `n`-point spectrum.
pub fn bin_hz(k: usize, n: usize, sr: f32) -> f32 {
    k as f32 * sr / n as f32
}

/// The bin nearest `hz`.
pub fn hz_bin(hz: f32, n: usize, sr: f32) -> usize {
    (hz * n as f32 / sr).round().max(0.0) as usize
}

/// The frequency of the strongest bin between `lo` and `hi` Hz, refined by parabolic
/// interpolation of the log magnitudes around it.
pub fn peak_hz(spec: &[f64], n: usize, sr: f32, lo: f32, hi: f32) -> f32 {
    let a = hz_bin(lo, n, sr).max(1);
    let b = hz_bin(hi, n, sr).min(spec.len() - 2);
    let mut best = a;
    for k in a..=b {
        if spec[k] > spec[best] {
            best = k;
        }
    }
    let l = (spec[best - 1] + 1e-30).ln();
    let c = (spec[best] + 1e-30).ln();
    let r = (spec[best + 1] + 1e-30).ln();
    let d = l - 2.0 * c + r;
    let off = if d.abs() > 1e-12 {
        0.5 * (l - r) / d
    } else {
        0.0
    };
    (best as f64 + off.clamp(-0.5, 0.5)) as f32 * sr / n as f32
}

/// Sum of power between `lo` and `hi` Hz.
pub fn band_power(spec: &[f64], n: usize, sr: f32, lo: f32, hi: f32) -> f64 {
    let a = hz_bin(lo, n, sr);
    let b = hz_bin(hi, n, sr).min(spec.len() - 1);
    spec[a.min(b)..=b].iter().sum()
}

/// `10 log10(a / b)`, floored so silence reads as a number.
pub fn ratio_db(a: f64, b: f64) -> f32 {
    (10.0 * ((a + 1e-24) / (b + 1e-24)).log10()) as f32
}

/// Peak in dBFS.
pub fn to_db(x: f32) -> f32 {
    20.0 * x.max(1e-12).log10()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sine_peaks_at_its_frequency() {
        let n = 8192;
        let x: Vec<f32> = (0..n)
            .map(|i| (2.0 * std::f32::consts::PI * 1000.0 * i as f32 / 48_000.0).sin())
            .collect();
        let s = power_spectrum(&x);
        let f = peak_hz(&s, n, 48_000.0, 100.0, 10_000.0);
        assert!((f - 1000.0).abs() < 1.0, "{f}");
        let leak = band_power(&s, n, 48_000.0, 2000.0, 24_000.0);
        assert!(ratio_db(leak, band_power(&s, n, 48_000.0, 0.0, 24_000.0)) < -90.0);
    }
}
