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

/// Taps of a halfband FIR with `N` taps (odd, centre tap on an even index so the latency is
/// whole): windowed sinc (Blackman) with its cutoff at a quarter of the high rate, unity gain
/// at DC.
fn halfband_taps(n: usize) -> Vec<f32> {
    let c = (n - 1) as f64 / 2.0;
    let mut h = vec![0f32; n];
    let mut sum = 0.0;
    for (i, tap) in h.iter_mut().enumerate() {
        let t = i as f64 - c;
        let sinc = if t == 0.0 {
            0.5
        } else {
            (std::f64::consts::PI * t / 2.0).sin() / (std::f64::consts::PI * t)
        };
        let w = i as f64 / (n - 1) as f64 * std::f64::consts::TAU;
        let blackman = 0.42 - 0.5 * w.cos() + 0.08 * (2.0 * w).cos();
        let v = sinc * blackman;
        *tap = v as f32;
        sum += v;
    }
    for tap in &mut h {
        *tap = (*tap as f64 / sum) as f32;
    }
    h
}

/// The last `M` samples, newest first, contiguous: each sample is written twice (`M2` = 2 `M`)
/// so a window never wraps.
#[derive(Clone)]
struct History<const M: usize, const M2: usize> {
    z: [f32; M2],
    pos: usize,
}

impl<const M: usize, const M2: usize> History<M, M2> {
    const SIZE_OK: () = assert!(M2 == 2 * M);

    fn new() -> Self {
        #[allow(clippy::let_unit_value)]
        let () = Self::SIZE_OK;
        Self {
            z: [0.0; M2],
            pos: 0,
        }
    }

    #[inline(always)]
    fn push(&mut self, x: f32) {
        self.pos = if self.pos == 0 { M - 1 } else { self.pos - 1 };
        self.z[self.pos] = x;
        self.z[self.pos + M] = x;
    }

    /// The sample pushed `ago` pushes before the newest.
    #[inline(always)]
    fn get(&self, ago: usize) -> f32 {
        self.z[self.pos + ago]
    }

    #[inline(always)]
    fn window(&self) -> &[f32; M] {
        self.z[self.pos..self.pos + M].try_into().unwrap()
    }

    fn reset(&mut self) {
        self.z = [0.0; M2];
    }
}

/// `h · z`, in eight independent lanes so it vectorises.
#[inline(always)]
fn dot<const M: usize>(h: &[f32; M], z: &[f32; M]) -> f32 {
    let mut acc = [0f32; 8];
    let (hc, zc) = (h.chunks_exact(8), z.chunks_exact(8));
    let (hr, zr) = (hc.remainder(), zc.remainder());
    for (h, z) in hc.zip(zc) {
        for k in 0..8 {
            acc[k] += h[k] * z[k];
        }
    }
    let mut tail = 0.0;
    for (h, z) in hr.iter().zip(zr) {
        tail += h * z;
    }
    ((acc[0] + acc[4]) + (acc[1] + acc[5])) + ((acc[2] + acc[6]) + (acc[3] + acc[7])) + tail
}

/// One factor-of-two stage, an interpolator and a decimator sharing one halfband FIR of
/// `2 M + 1` taps, in polyphase form. Every other tap of a halfband is zero except the centre,
/// and every other sample the interpolator filters is a stuffed zero, so each output needs
/// either the centre tap alone or the `M` odd taps: about a third of the multiplies of the
/// direct form, over contiguous windows.
#[derive(Clone)]
struct Stage<const M: usize, const M2: usize> {
    /// `h[c]`, the centre tap.
    centre: f32,
    /// The odd taps nearest the newest sample first: `h[c - 1], h[c - 3], ...` mirrored, i.e.
    /// `h[1], h[3], ..., h[2M - 1]`.
    odd: [f32; M],
    /// Interpolator input (doubled, for the zero stuffing's gain).
    up: History<M, M2>,
    /// Decimator input, even and odd phase.
    down_even: History<M, M2>,
    down_odd: History<M, M2>,
}

impl<const M: usize, const M2: usize> Stage<M, M2> {
    fn new() -> Self {
        // The centre tap sits on an even index, so the latency is whole.
        const { assert!(M % 2 == 0) };
        let full = halfband_taps(2 * M + 1);
        Self {
            centre: full[M],
            odd: std::array::from_fn(|j| full[2 * j + 1]),
            up: History::new(),
            down_even: History::new(),
            down_odd: History::new(),
        }
    }

    #[inline(always)]
    fn upsample(&mut self, x: f32) -> [f32; 2] {
        self.up.push(2.0 * x);
        // Even output: only the centre tap meets a real sample. Odd output: the odd taps.
        [
            self.centre * self.up.get(M / 2),
            dot(&self.odd, self.up.window()),
        ]
    }

    #[inline(always)]
    fn downsample(&mut self, [a, b]: [f32; 2]) -> f32 {
        self.down_even.push(a);
        let y = self.centre * self.down_even.get(M / 2) + dot(&self.odd, self.down_odd.window());
        self.down_odd.push(b);
        y
    }

    fn reset(&mut self) {
        self.up.reset();
        self.down_even.reset();
        self.down_odd.reset();
    }

    /// Latency in samples of the lower rate (both filters).
    const LATENCY: usize = M;
}

/// Oversampler with a factor of 1, 2 or 4. The first 2x stage uses a long filter; the
/// second (2x to 4x) a short one, since the first already removed most of the top octave.
#[derive(Clone)]
pub struct Oversampler {
    /// The factor running now: the requested one, or the cap if that is lower.
    factor: usize,
    /// The factor asked for (see [`Oversampler::set_factor`]).
    requested: usize,
    /// The highest factor allowed (see [`Oversampler::set_cap`]); 4 when there is no cap.
    cap: usize,
    s1: Stage<16, 32>,
    s2: Stage<8, 16>,
}

/// Rounds a factor down to 1, 2 or 4.
fn round_factor(factor: usize) -> usize {
    match factor {
        0 | 1 => 1,
        2 | 3 => 2,
        _ => 4,
    }
}

impl Oversampler {
    pub fn new(factor: usize) -> Self {
        let mut os = Self {
            factor: 1,
            requested: 1,
            cap: 4,
            s1: Stage::new(),
            s2: Stage::new(),
        };
        os.set_factor(factor);
        os
    }

    /// 1, 2 or 4 (other values round down to one of those), capped by [`Oversampler::set_cap`].
    /// Clears the state on a change.
    pub fn set_factor(&mut self, factor: usize) {
        self.requested = round_factor(factor);
        self.apply();
    }

    /// The highest factor the oversampler may run at, 1, 2 or 4: a live performance cap that
    /// does not change what was asked for (see [`Oversampler::set_factor`]). Clears the state on
    /// a change. Does not allocate.
    pub fn set_cap(&mut self, cap: usize) {
        self.cap = round_factor(cap);
        self.apply();
    }

    fn apply(&mut self) {
        let f = self.requested.min(self.cap);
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
            2 => Stage::<16, 32>::LATENCY,
            _ => Stage::<16, 32>::LATENCY + Stage::<8, 16>::LATENCY / 2,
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
    fn a_cap_lowers_the_factor_and_is_lifted_back_to_the_request() {
        let mut os = Oversampler::new(4);
        assert_eq!(os.factor(), 4);
        os.set_cap(2);
        assert_eq!(os.factor(), 2);
        assert_eq!(os.latency(), Oversampler::new(2).latency());
        os.set_cap(1);
        assert_eq!(os.factor(), 1);
        assert_eq!(os.latency(), 0);
        os.set_cap(4);
        assert_eq!(
            os.factor(),
            4,
            "the request is kept, not overwritten by the cap"
        );
        os.set_factor(2);
        os.set_cap(1);
        os.set_cap(4);
        assert_eq!(os.factor(), 2);
    }

    /// The direct form this replaced: every tap, zero stuffing included.
    struct Direct {
        h: Vec<f32>,
        z: Vec<f32>,
    }

    impl Direct {
        fn new(n: usize) -> Self {
            Self {
                h: halfband_taps(n),
                z: vec![0.0; n],
            }
        }
        fn push(&mut self, x: f32) {
            self.z.rotate_right(1);
            self.z[0] = x;
        }
        fn out(&self) -> f32 {
            self.h.iter().zip(&self.z).map(|(h, z)| h * z).sum()
        }
    }

    #[test]
    fn polyphase_matches_the_direct_form() {
        let (mut up, mut down) = (Direct::new(33), Direct::new(33));
        let mut stage = Stage::<16, 32>::new();
        let mut s = 1u32;
        let mut worst = 0f32;
        for _ in 0..5_000 {
            s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let x = (s >> 8) as f32 / (1 << 24) as f32 - 0.5;
            up.push(2.0 * x);
            let a = up.out();
            up.push(0.0);
            let b = up.out();
            let shaped = [a.tanh(), (b * 3.0).clamp(-1.0, 1.0)];
            down.push(shaped[0]);
            let want = down.out();
            down.push(shaped[1]);

            let [pa, pb] = stage.upsample(x);
            worst = worst.max((pa - a).abs()).max((pb - b).abs());
            let got = stage.downsample([pa.tanh(), (pb * 3.0).clamp(-1.0, 1.0)]);
            worst = worst.max((got - want).abs());
        }
        assert!(worst < 1e-5, "{worst}");
    }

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
