//! In-place radix-2 complex FFT with a precomputed plan (twiddles and bit-reversal table).
//!
//! Building a plan allocates; transforms do not, so a plan can be reused on any thread that owns
//! it. Used by the offline time-stretch engine (`stretch`) and anything else that needs spectra.
//! The forward transform is unnormalised; the inverse divides by `n`, so a round trip is exact.

use std::ops::{Add, AddAssign, Mul, Sub};

/// A complex number in `f32`, laid out as `re, im`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Complex {
    pub re: f32,
    pub im: f32,
}

impl Complex {
    pub const ZERO: Complex = Complex { re: 0.0, im: 0.0 };
    pub const ONE: Complex = Complex { re: 1.0, im: 0.0 };

    #[inline]
    pub const fn new(re: f32, im: f32) -> Self {
        Self { re, im }
    }

    /// `r * e^(i theta)`.
    #[inline]
    pub fn from_polar(r: f32, theta: f32) -> Self {
        let (s, c) = theta.sin_cos();
        Self::new(r * c, r * s)
    }

    #[inline]
    pub fn norm(self) -> f32 {
        self.re.hypot(self.im)
    }

    #[inline]
    pub fn norm_sqr(self) -> f32 {
        self.re * self.re + self.im * self.im
    }

    /// Phase angle in `-pi..=pi`.
    #[inline]
    pub fn arg(self) -> f32 {
        self.im.atan2(self.re)
    }

    #[inline]
    pub fn conj(self) -> Self {
        Self::new(self.re, -self.im)
    }

    #[inline]
    pub fn scale(self, k: f32) -> Self {
        Self::new(self.re * k, self.im * k)
    }
}

impl Add for Complex {
    type Output = Complex;
    #[inline]
    fn add(self, o: Complex) -> Complex {
        Complex::new(self.re + o.re, self.im + o.im)
    }
}

impl AddAssign for Complex {
    #[inline]
    fn add_assign(&mut self, o: Complex) {
        self.re += o.re;
        self.im += o.im;
    }
}

impl Sub for Complex {
    type Output = Complex;
    #[inline]
    fn sub(self, o: Complex) -> Complex {
        Complex::new(self.re - o.re, self.im - o.im)
    }
}

impl Mul for Complex {
    type Output = Complex;
    #[inline]
    fn mul(self, o: Complex) -> Complex {
        Complex::new(
            self.re * o.re - self.im * o.im,
            self.re * o.im + self.im * o.re,
        )
    }
}

/// A transform size and everything precomputed for it.
#[derive(Debug, Clone)]
pub struct FftPlan {
    n: usize,
    /// `e^(-2 pi i k / n)` for `k < n / 2`, computed in `f64`.
    twiddles: Vec<Complex>,
    /// Bit-reversed index of every position.
    bitrev: Vec<u32>,
}

impl FftPlan {
    /// A plan for size `n`, which must be a power of two (at least 1).
    pub fn new(n: usize) -> Self {
        assert!(
            n.is_power_of_two(),
            "FFT size must be a power of two, got {n}"
        );
        let bits = n.trailing_zeros();
        let twiddles = (0..n / 2)
            .map(|k| {
                let a = -2.0 * std::f64::consts::PI * k as f64 / n as f64;
                Complex::new(a.cos() as f32, a.sin() as f32)
            })
            .collect();
        let bitrev = (0..n as u32)
            .map(|i| {
                if bits == 0 {
                    0
                } else {
                    i.reverse_bits() >> (32 - bits)
                }
            })
            .collect();
        Self {
            n,
            twiddles,
            bitrev,
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.n
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.n == 0
    }

    /// Forward transform in place (unnormalised). `buf.len()` must equal the plan size.
    pub fn forward(&self, buf: &mut [Complex]) {
        self.transform(buf, false);
    }

    /// Inverse transform in place, scaled by `1 / n`.
    pub fn inverse(&self, buf: &mut [Complex]) {
        self.transform(buf, true);
        let k = 1.0 / self.n as f32;
        for x in buf.iter_mut() {
            *x = x.scale(k);
        }
    }

    /// Forward transform of a real signal: `input` (zero-padded or truncated to the plan size)
    /// into the full complex spectrum `out` (length `n`; bins above `n / 2` mirror the lower half).
    pub fn forward_real(&self, input: &[f32], out: &mut [Complex]) {
        for (i, o) in out.iter_mut().enumerate() {
            *o = Complex::new(input.get(i).copied().unwrap_or(0.0), 0.0);
        }
        self.forward(out);
    }

    /// Inverse of a Hermitian spectrum in place: bins `0..=n/2` of `spec` are read, the upper half
    /// is rebuilt from them, and the real signal ends up in the `re` parts.
    pub fn inverse_hermitian(&self, spec: &mut [Complex]) {
        let n = self.n;
        if n >= 2 {
            spec[0].im = 0.0;
            spec[n / 2].im = 0.0;
            for k in 1..n / 2 {
                spec[n - k] = spec[k].conj();
            }
        }
        self.inverse(spec);
    }

    /// Inverse of a Hermitian spectrum: only bins `0..=n/2` of `spec` are read (the upper half is
    /// rebuilt from them), the real part of the result is written to `out`. `spec` is clobbered.
    pub fn inverse_real(&self, spec: &mut [Complex], out: &mut [f32]) {
        self.inverse_hermitian(spec);
        for (o, s) in out.iter_mut().zip(spec.iter()) {
            *o = s.re;
        }
    }

    fn transform(&self, buf: &mut [Complex], inverse: bool) {
        let n = self.n;
        assert_eq!(buf.len(), n, "buffer length must equal the FFT size");
        for i in 0..n {
            let j = self.bitrev[i] as usize;
            if j > i {
                buf.swap(i, j);
            }
        }
        let mut size = 2;
        while size <= n {
            let half = size / 2;
            let step = n / size;
            for start in (0..n).step_by(size) {
                for j in 0..half {
                    let mut w = self.twiddles[j * step];
                    if inverse {
                        w = w.conj();
                    }
                    let a = buf[start + j];
                    let b = buf[start + j + half] * w;
                    buf[start + j] = a + b;
                    buf[start + j + half] = a - b;
                }
            }
            size *= 2;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn naive_dft(x: &[Complex]) -> Vec<Complex> {
        let n = x.len();
        (0..n)
            .map(|k| {
                let mut re = 0.0f64;
                let mut im = 0.0f64;
                for (t, v) in x.iter().enumerate() {
                    let a = -2.0 * std::f64::consts::PI * (k * t) as f64 / n as f64;
                    re += v.re as f64 * a.cos() - v.im as f64 * a.sin();
                    im += v.re as f64 * a.sin() + v.im as f64 * a.cos();
                }
                Complex::new(re as f32, im as f32)
            })
            .collect()
    }

    #[test]
    fn matches_naive_dft() {
        for &n in &[1usize, 2, 8, 64] {
            let x: Vec<Complex> = (0..n)
                .map(|i| Complex::new((i as f32 * 0.37).sin(), (i as f32 * 1.3).cos() * 0.5))
                .collect();
            let want = naive_dft(&x);
            let mut got = x.clone();
            FftPlan::new(n).forward(&mut got);
            for (a, b) in got.iter().zip(&want) {
                assert!((*a - *b).norm() < 1e-3, "n={n}: {a:?} vs {b:?}");
            }
        }
    }

    #[test]
    fn round_trip_is_exact() {
        let n = 4096;
        let plan = FftPlan::new(n);
        let x: Vec<f32> = (0..n)
            .map(|i| ((i * 7919) % 1000) as f32 / 500.0 - 1.0)
            .collect();
        let mut spec = vec![Complex::ZERO; n];
        plan.forward_real(&x, &mut spec);
        let mut back = vec![0.0; n];
        plan.inverse_real(&mut spec, &mut back);
        let err = x
            .iter()
            .zip(&back)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max);
        assert!(err < 1e-4, "round-trip error {err}");
    }

    #[test]
    fn sine_lands_in_its_bin() {
        let n = 256;
        let plan = FftPlan::new(n);
        let x: Vec<f32> = (0..n)
            .map(|i| (2.0 * std::f32::consts::PI * 10.0 * i as f32 / n as f32).cos())
            .collect();
        let mut spec = vec![Complex::ZERO; n];
        plan.forward_real(&x, &mut spec);
        assert!((spec[10].norm() - n as f32 / 2.0).abs() < 1e-2);
        assert!(spec[11].norm() < 1e-2 && spec[9].norm() < 1e-2);
    }
}
