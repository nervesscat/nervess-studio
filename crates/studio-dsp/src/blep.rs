//! Band-limited steps and ramps (BLEP / BLAMP) with lookahead: an oscillator writes its naive
//! output sample by sample and reports each discontinuity (a jump in level, or a corner where
//! the slope changes) with where it fell between samples; [`Blep`] adds the difference between
//! a band-limited edge and the naive one around it, so the edge keeps its shape but nothing
//! above Nyquist folds back into the audio band.
//!
//! The edge is a windowed sinc (Blackman, cut off at 0.9 of Nyquist: -1 dB at 18 kHz, -3 dB
//! at 20 kHz at 48 kHz) spanning [`BLEP_LATENCY`] samples on either side, so the output is
//! delayed by that many samples (0.17 ms at 48 kHz). What would fold back below 18 kHz is
//! down 70 dB and more, where the two-sample PolyBLEP leaves aliasing of a bright wave near
//! the top of the keyboard at -40 dB. The tables are built once and shared; nothing here
//! allocates per sample.

use std::sync::OnceLock;

/// Samples of lookahead (and so of delay) each side of an edge (twice it must be a power of two).
pub const BLEP_LATENCY: usize = 8;
const HALF: usize = BLEP_LATENCY;
const N: usize = 2 * HALF;
const MASK: usize = N - 1;
/// Table points per sample.
const OVER: usize = 64;
const LEN: usize = N * OVER + 1;
/// The edge's cutoff, as a fraction of Nyquist.
const CUTOFF: f64 = 0.9;

struct Tables {
    /// The band-limited step itself, 0 → 1 over -HALF..HALF (smooth; the naive step is
    /// subtracted at lookup).
    step: [f32; LEN],
    /// Band-limited ramp minus the naive ramp max(t, 0) (continuous).
    ramp: [f32; LEN],
}

fn tables() -> &'static Tables {
    static T: OnceLock<Box<Tables>> = OnceLock::new();
    T.get_or_init(|| {
        let half = HALF as f64;
        let kernel = |t: f64| {
            if t.abs() >= half {
                return 0.0;
            }
            let x = std::f64::consts::PI * t * CUTOFF;
            let sinc = if t == 0.0 { 1.0 } else { x.sin() / x };
            let w = std::f64::consts::PI * t / half;
            sinc * (0.42 + 0.5 * w.cos() + 0.08 * (2.0 * w).cos())
        };
        // Integrate on a fine grid (trapezoid, SUB points per table step), twice.
        const SUB: usize = 16;
        let dt = 1.0 / (OVER * SUB) as f64;
        let mut step = vec![0f64; LEN];
        let (mut acc, mut prev) = (0.0, kernel(-half));
        for (i, s) in step.iter_mut().enumerate().skip(1) {
            for k in 1..=SUB {
                let t = -half + ((i - 1) * SUB + k) as f64 * dt;
                let v = kernel(t);
                acc += 0.5 * (prev + v) * dt;
                prev = v;
            }
            *s = acc;
        }
        let total = step[LEN - 1];
        for s in &mut step {
            *s /= total;
        }
        // Ramp: integral of the step, by trapezoid on the table grid (smooth enough there).
        let h = 1.0 / OVER as f64;
        let mut tab = Box::new(Tables {
            step: [0.0; LEN],
            ramp: [0.0; LEN],
        });
        let mut r = 0.0;
        for i in 0..LEN {
            if i > 0 {
                r += 0.5 * (step[i - 1] + step[i]) * h;
            }
            let t = -half + i as f64 * h;
            tab.step[i] = step[i] as f32;
            tab.ramp[i] = (r - t.max(0.0)) as f32;
        }
        tab
    })
}

/// Band-limits the edges of one naive signal; see the module docs. Output is
/// [`BLEP_LATENCY`] samples late.
#[derive(Clone)]
pub struct Blep {
    tab: &'static Tables,
    /// Naive input and pending corrections, by sample index mod N.
    x: [f32; N],
    c: [f32; N],
    n: usize,
    /// Nothing pushed since construction or `reset`: the first sample fills the history, as
    /// if the signal had been there all along, so starting is not an unfiltered jump from 0
    /// one latency late.
    fresh: bool,
}

impl std::fmt::Debug for Blep {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Blep").field("n", &self.n).finish()
    }
}

impl Default for Blep {
    fn default() -> Self {
        Self {
            tab: tables(),
            x: [0.0; N],
            c: [0.0; N],
            n: 0,
            fresh: true,
        }
    }
}

impl Blep {
    #[inline]
    fn add(&mut self, past: f32, d: f32, ramp: bool) {
        let past = past.clamp(0.0, 0.999);
        for j in 0..N {
            let pos = (j as f32 + past) * OVER as f32;
            let i = (pos as usize).min(LEN - 2);
            let fr = pos - i as f32;
            let r = if ramp {
                let t = &self.tab.ramp;
                t[i] + (t[i + 1] - t[i]) * fr
            } else {
                let t = &self.tab.step;
                let b = t[i] + (t[i + 1] - t[i]) * fr;
                // The naive step is 1 from the edge on (t = j - HALF + past >= 0).
                if j >= HALF {
                    b - 1.0
                } else {
                    b
                }
            };
            self.c[(self.n + j + HALF) & MASK] += d * r;
        }
    }

    /// A jump by `d` that happened `past` (0..1) of a sample before the sample about to be
    /// pushed (that sample already has the new level).
    #[inline]
    pub fn step(&mut self, past: f32, d: f32) {
        if d != 0.0 {
            self.add(past, d, false);
        }
    }

    /// A corner: the slope changed by `d` per sample, `past` (0..1) of a sample before the
    /// sample about to be pushed.
    #[inline]
    pub fn ramp(&mut self, past: f32, d: f32) {
        if d != 0.0 {
            self.add(past, d, true);
        }
    }

    /// Takes the next naive sample, returns the band-limited one [`BLEP_LATENCY`] samples ago.
    #[inline]
    pub fn push(&mut self, x: f32) -> f32 {
        if self.fresh {
            self.fresh = false;
            self.x = [x; N];
        }
        self.x[self.n & MASK] = x;
        let k = (self.n + HALF) & MASK;
        let y = self.x[k] + self.c[k];
        self.c[k] = 0.0;
        self.n = self.n.wrapping_add(1);
        y
    }

    pub fn reset(&mut self) {
        self.x = [0.0; N];
        self.c = [0.0; N];
        self.fresh = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A naive square with BLEP edges at an arbitrary frequency.
    fn square(hz: f32, sr: f32, n: usize) -> Vec<f32> {
        let (mut b, mut ph, inc) = (Blep::default(), 0.0f32, hz / sr);
        (0..n)
            .map(|_| {
                ph += inc;
                if ph >= 1.0 {
                    ph -= 1.0;
                    b.step(ph / inc, 2.0);
                } else if ph >= 0.5 && ph - inc < 0.5 {
                    b.step((ph - 0.5) / inc, -2.0);
                }
                b.push(if ph < 0.5 { 1.0 } else { -1.0 })
            })
            .collect()
    }

    #[test]
    fn a_step_settles_on_both_sides_and_rings_only_a_little() {
        let mut b = Blep::default();
        let mut out = vec![];
        for i in 0..64 {
            if i == 20 {
                b.step(0.3, 1.0);
            }
            out.push(b.push(if i >= 20 { 1.0 } else { 0.0 }));
        }
        assert!(out[..4].iter().all(|x| x.abs() < 1e-6));
        assert!(out[60..].iter().all(|x| (x - 1.0).abs() < 1e-5));
        // The first sample fills the history: no jump from silence a latency late.
        let mut b = Blep::default();
        assert_eq!(b.push(-1.0), -1.0);
        assert!(out.iter().all(|x| (-0.12..=1.12).contains(x)));
        // The edge is centred BLEP_LATENCY late: half way up just before sample 20 + latency.
        let (a, b) = (out[19 + HALF], out[20 + HALF]);
        assert!(a < 0.5 && b > 0.5, "{a} {b}");
    }

    #[test]
    fn a_ramp_correction_vanishes_away_from_the_corner() {
        let mut b = Blep::default();
        let mut out = vec![];
        for i in 0..80 {
            if i == 20 {
                b.ramp(0.5, 0.1);
            }
            let naive = if i >= 20 {
                (i as f32 - 19.5) * 0.1
            } else {
                0.0
            };
            out.push(b.push(naive));
        }
        assert!(out[..4].iter().all(|x| x.abs() < 1e-6));
        for (i, y) in out.iter().enumerate().skip(60) {
            let want = (i as f32 - HALF as f32 - 19.5) * 0.1;
            assert!((y - want).abs() < 1e-4, "{i}: {y} vs {want}");
        }
    }

    #[test]
    fn a_high_square_stays_bounded_and_keeps_its_level() {
        let s = square(3_000.0, 48_000.0, 4_800);
        assert!(s.iter().all(|x| x.abs() < 1.25));
        let rms = (s[100..].iter().map(|x| x * x).sum::<f32>() / 4_700.0).sqrt();
        assert!(rms > 0.85 && rms < 1.05, "rms {rms}");
    }
}
