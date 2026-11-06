//! 1x / 2x / 4x oversampling for nonlinear processing (saturation, distortion), so the
//! harmonics a shaper adds above Nyquist are filtered out instead of folding back as
//! aliasing. Linear-phase halfband FIRs (windowed sinc, Blackman), fixed-size state.
//!
//! ```
//! # use studio_dsp::oversample::Oversampler;
//! let mut os = Oversampler::new(2);
//! let y = os.process(0.5, |s| s.tanh());
//! # let _ = (y, os.latency());
//! ```

/// Halfband FIR with `N` taps (odd, centre tap on an even index so the latency is whole).
#[derive(Clone)]
struct Halfband<const N: usize> {
    h: [f32; N],
    z: [f32; N],
    pos: usize,
}

impl<const N: usize> Halfband<N> {
    fn new() -> Self {
        let c = (N - 1) as f64 / 2.0;
        let mut h = [0f32; N];
        let mut sum = 0.0;
        for (i, tap) in h.iter_mut().enumerate() {
            let t = i as f64 - c;
            // Ideal halfband: sinc with its cutoff at a quarter of the (high) rate.
            let sinc = if t == 0.0 {
                0.5
            } else {
                (std::f64::consts::PI * t / 2.0).sin() / (std::f64::consts::PI * t)
            };
            let w = i as f64 / (N - 1) as f64 * std::f64::consts::TAU;
            let blackman = 0.42 - 0.5 * w.cos() + 0.08 * (2.0 * w).cos();
            let v = sinc * blackman;
            *tap = v as f32;
            sum += v;
        }
        // Unity gain at DC.
        for tap in &mut h {
            *tap = (*tap as f64 / sum) as f32;
        }
        Self {
            h,
            z: [0.0; N],
            pos: 0,
        }
    }

    /// Group delay in samples of this filter's rate.
    const DELAY: usize = (N - 1) / 2;

    #[inline]
    fn push(&mut self, x: f32) {
        self.pos = if self.pos == 0 { N - 1 } else { self.pos - 1 };
        self.z[self.pos] = x;
    }

    #[inline]
    fn out(&self) -> f32 {
        // z[pos] is the newest sample: taps run over z[pos..] then wrap to z[..pos].
        let (wrapped, recent) = self.z.split_at(self.pos);
        let mut acc = 0.0;
        for (h, z) in self.h.iter().zip(recent.iter().chain(wrapped.iter())) {
            acc += h * z;
        }
        acc
    }

    fn reset(&mut self) {
        self.z = [0.0; N];
    }
}

/// One factor-of-two stage: an interpolator and a decimator.
#[derive(Clone)]
struct Stage<const N: usize> {
    up: Halfband<N>,
    down: Halfband<N>,
}

impl<const N: usize> Stage<N> {
    fn new() -> Self {
        Self {
            up: Halfband::new(),
            down: Halfband::new(),
        }
    }

    #[inline]
    fn upsample(&mut self, x: f32) -> [f32; 2] {
        self.up.push(2.0 * x);
        let a = self.up.out();
        self.up.push(0.0);
        [a, self.up.out()]
    }

    #[inline]
    fn downsample(&mut self, [a, b]: [f32; 2]) -> f32 {
        self.down.push(a);
        let y = self.down.out();
        self.down.push(b);
        y
    }

    fn reset(&mut self) {
        self.up.reset();
        self.down.reset();
    }

    /// Latency in samples of the lower rate (both filters).
    const LATENCY: usize = Halfband::<N>::DELAY;
}

/// Oversampler with a factor of 1, 2 or 4. The first 2x stage uses a long filter; the
/// second (2x to 4x) a short one, since the first already removed most of the top octave.
#[derive(Clone)]
pub struct Oversampler {
    factor: usize,
    s1: Stage<33>,
    s2: Stage<17>,
}

impl Oversampler {
    pub fn new(factor: usize) -> Self {
        let mut os = Self {
            factor: 1,
            s1: Stage::new(),
            s2: Stage::new(),
        };
        os.set_factor(factor);
        os
    }

    /// 1, 2 or 4 (other values round down to one of those). Clears the state on a change.
    pub fn set_factor(&mut self, factor: usize) {
        let f = match factor {
            0 | 1 => 1,
            2 | 3 => 2,
            _ => 4,
        };
        if f != self.factor {
            self.factor = f;
            self.reset();
        }
    }

    pub fn factor(&self) -> usize {
        self.factor
    }

    /// Delay in base-rate samples added by the filters at the current factor.
    pub fn latency(&self) -> usize {
        match self.factor {
            1 => 0,
            2 => Stage::<33>::LATENCY,
            _ => Stage::<33>::LATENCY + Stage::<17>::LATENCY / 2,
        }
    }

    pub fn reset(&mut self) {
        self.s1.reset();
        self.s2.reset();
    }

    /// Runs `f` on `x` at the oversampled rate and returns the band-limited result.
    #[inline]
    pub fn process(&mut self, x: f32, mut f: impl FnMut(f32) -> f32) -> f32 {
        match self.factor {
            1 => f(x),
            2 => {
                let [a, b] = self.s1.upsample(x);
                self.s1.downsample([f(a), f(b)])
            }
            _ => {
                let [a, b] = self.s1.upsample(x);
                let [a0, a1] = self.s2.upsample(a);
                let ya = self.s2.downsample([f(a0), f(a1)]);
                let [b0, b1] = self.s2.upsample(b);
                let yb = self.s2.downsample([f(b0), f(b1)]);
                self.s1.downsample([ya, yb])
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passes_a_low_sine_with_unity_gain_at_its_latency() {
        let sr = 48_000.0;
        for factor in [1, 2, 4] {
            let mut os = Oversampler::new(factor);
            let lat = os.latency();
            let x: Vec<f32> = (0..4800)
                .map(|i| (crate::TAU * 1000.0 * i as f32 / sr).sin())
                .collect();
            let y: Vec<f32> = x.iter().map(|&s| os.process(s, |v| v)).collect();
            let err = (200..4800)
                .map(|i| (y[i] - x[i - lat]).abs())
                .fold(0f32, f32::max);
            assert!(err < 0.01, "factor {factor} latency {lat}: error {err}");
        }
        assert_eq!(Oversampler::new(2).latency(), 16);
        assert_eq!(Oversampler::new(4).latency(), 20);
    }

    #[test]
    fn removes_content_above_nyquist() {
        // A hard clipper on a high sine makes harmonics above Nyquist; oversampled, far less
        // of that folds back (measured as energy away from the odd harmonics below Nyquist).
        let sr = 48_000.0;
        let f0 = 7_000.0;
        let alias_energy = |factor: usize| {
            let mut os = Oversampler::new(factor);
            let y: Vec<f32> = (0..9600)
                .map(|i| {
                    let x = 3.0 * (crate::TAU * f0 * i as f32 / sr).sin();
                    os.process(x, |v| v.clamp(-1.0, 1.0))
                })
                .collect();
            // 5 kHz is not a harmonic of 7 kHz, but the 11th (77 kHz) aliases to 19 kHz... and
            // the 9th (63 kHz) to 15 kHz, the 7th (49 kHz) to 1 kHz. Use the 1 kHz alias.
            let (mut re, mut im) = (0.0f32, 0.0f32);
            for (i, v) in y[4800..].iter().enumerate() {
                let p = crate::TAU * 1000.0 * i as f32 / sr;
                re += v * p.cos();
                im += v * p.sin();
            }
            (re * re + im * im).sqrt()
        };
        assert!(alias_energy(4) < alias_energy(1) * 0.1);
    }
}
