//! Offline sample-rate conversion: a polyphase Kaiser-windowed sinc, exact for every rational
//! ratio between the rates the studio exports at (44.1 to 48 kHz is 147/160).
//!
//! The pass band is flat to 95% of the lower Nyquist frequency and the stop band is about
//! 100 dB down, with 48 zero crossings each side of the lower rate's kernel.

/// Zero crossings each side, at the lower of the two rates.
const ZERO_CROSSINGS: f64 = 48.0;
/// Kaiser window beta: about -100 dB side lobes.
const BETA: f64 = 10.0;
/// The cutoff, as a fraction of the lower Nyquist frequency.
const CUTOFF: f64 = 0.95;
/// More phases than this (an odd ratio such as 48000 to 44101) interpolate between phases.
const MAX_PHASES: usize = 4096;

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

/// The zeroth-order modified Bessel function of the first kind, by its series.
fn bessel_i0(x: f64) -> f64 {
    let (mut sum, mut term) = (1.0, 1.0);
    let q = x * x / 4.0;
    for k in 1..64 {
        term *= q / (k * k) as f64;
        sum += term;
        if term < sum * 1e-17 {
            break;
        }
    }
    sum
}

/// A converter from one rate to another, its kernel computed once.
pub struct Resampler {
    /// Output samples per `down` input samples: the reduced ratio `up / down`.
    up: u64,
    down: u64,
    /// Kernel taps per phase.
    taps: usize,
    /// Taps before the input sample at or before an output time.
    left: isize,
    phases: usize,
    /// `phases + 1` rows of `taps` (the extra row closes the interpolation), each summing to 1.
    kernel: Vec<f32>,
}

impl Resampler {
    pub fn new(from: u32, to: u32) -> Self {
        let g = gcd(from as u64, to as u64).max(1);
        let (up, down) = (to as u64 / g, from as u64 / g);
        // The cutoff relative to the input's Nyquist frequency.
        let c = CUTOFF * (up as f64 / down as f64).min(1.0);
        let half = (ZERO_CROSSINGS / c).ceil();
        let taps = 2 * half as usize;
        let left = half as isize - 1;
        let phases = (up as usize).min(MAX_PHASES);
        let mut kernel = Vec::with_capacity((phases + 1) * taps);
        for p in 0..=phases {
            let frac = p as f64 / phases as f64;
            let start = kernel.len();
            for j in 0..taps {
                // Distance from the output time to input sample `floor + j - left`.
                let d = frac - (j as isize - left) as f64;
                let sinc = if d.abs() < 1e-12 {
                    1.0
                } else {
                    let x = std::f64::consts::PI * c * d;
                    x.sin() / x
                };
                let w = (d / half).abs();
                let win = if w >= 1.0 {
                    0.0
                } else {
                    bessel_i0(BETA * (1.0 - w * w).sqrt()) / bessel_i0(BETA)
                };
                kernel.push(sinc * win);
            }
            let sum: f64 = kernel[start..].iter().sum();
            for k in &mut kernel[start..] {
                *k /= sum;
            }
        }
        let kernel = kernel.into_iter().map(|k| k as f32).collect();
        Self {
            up,
            down,
            taps,
            left,
            phases,
            kernel,
        }
    }

    /// The output length for `n` input samples.
    pub fn output_len(&self, n: usize) -> usize {
        ((n as u128 * self.up as u128).div_ceil(self.down as u128)) as usize
    }

    /// Converts one channel. The input is taken as silent outside its ends.
    pub fn process(&self, x: &[f32]) -> Vec<f32> {
        if self.up == self.down {
            return x.to_vec();
        }
        let n_out = self.output_len(x.len());
        let mut out = Vec::with_capacity(n_out);
        let exact = self.phases as u64 == self.up;
        for n in 0..n_out as u64 {
            let pos = n * self.down;
            let i = (pos / self.up) as isize;
            let rem = pos % self.up;
            let first = i - self.left;
            let dot = |row: usize| -> f32 {
                let k = &self.kernel[row * self.taps..(row + 1) * self.taps];
                if first >= 0 && first as usize + self.taps <= x.len() {
                    let s = &x[first as usize..first as usize + self.taps];
                    s.iter().zip(k).map(|(a, b)| a * b).sum()
                } else {
                    k.iter()
                        .enumerate()
                        .map(|(j, kv)| {
                            let at = first + j as isize;
                            if at >= 0 && (at as usize) < x.len() {
                                x[at as usize] * kv
                            } else {
                                0.0
                            }
                        })
                        .sum()
                }
            };
            if exact {
                out.push(dot(rem as usize));
            } else {
                let f = rem as f64 * self.phases as f64 / self.up as f64;
                let p = f as usize;
                let t = (f - p as f64) as f32;
                let a = dot(p);
                out.push(if t > 0.0 { a + (dot(p + 1) - a) * t } else { a });
            }
        }
        out
    }
}

/// Converts `x` from `from` Hz to `to` Hz.
pub fn resample(x: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to {
        return x.to_vec();
    }
    Resampler::new(from, to).process(x)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    fn sine(sr: u32, freq: f64, seconds: f64) -> Vec<f32> {
        (0..(sr as f64 * seconds) as usize)
            .map(|i| (0.5 * (TAU * freq * i as f64 / sr as f64).sin()) as f32)
            .collect()
    }

    /// The level of `freq` in `x` (a single-bin DFT over the middle, away from the edges).
    fn level(x: &[f32], sr: u32, freq: f64) -> f64 {
        let mid = &x[x.len() / 4..x.len() * 3 / 4];
        let (mut re, mut im) = (0.0, 0.0);
        for (i, &v) in mid.iter().enumerate() {
            let w = TAU * freq * i as f64 / sr as f64;
            re += v as f64 * w.cos();
            im += v as f64 * w.sin();
        }
        2.0 * (re * re + im * im).sqrt() / mid.len() as f64
    }

    #[test]
    fn lengths_follow_the_ratio() {
        assert_eq!(Resampler::new(48_000, 44_100).output_len(48_000), 44_100);
        assert_eq!(Resampler::new(44_100, 96_000).output_len(44_100), 96_000);
        assert_eq!(resample(&[1.0; 10], 48_000, 48_000), vec![1.0; 10]);
    }

    #[test]
    fn a_tone_in_the_pass_band_keeps_its_level_and_frequency() {
        for (from, to) in [(48_000, 44_100), (44_100, 48_000), (48_000, 96_000)] {
            let y = resample(&sine(from, 1_000.0, 0.5), from, to);
            let l = level(&y, to, 1_000.0);
            assert!((l - 0.5).abs() < 0.005, "{from}->{to}: {l}");
            let y = resample(&sine(from, 18_000.0, 0.5), from, to);
            let l = level(&y, to, 18_000.0);
            assert!((l - 0.5).abs() < 0.01, "{from}->{to} 18k: {l}");
        }
    }

    #[test]
    fn content_above_the_new_nyquist_is_removed() {
        // 23 kHz at 48 kHz would alias to 21.1 kHz at 44.1 kHz.
        let y = resample(&sine(48_000, 23_000.0, 0.5), 48_000, 44_100);
        let alias = level(&y, 44_100, 44_100.0 - 23_000.0);
        assert!(
            alias < 0.5 * 1e-4,
            "alias at {:.1} dB",
            20.0 * alias.log10()
        );
        // An odd ratio (interpolated phases) still converts cleanly.
        let y = resample(&sine(48_000, 1_000.0, 0.25), 48_000, 44_101);
        assert!((level(&y, 44_101, 1_000.0) - 0.5).abs() < 0.005);
    }
}
