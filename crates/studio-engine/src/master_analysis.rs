//! Live analysis of the master output: stereo correlation, balance and width, and a coarse
//! spectrum in 31 third-octave bands.
//!
//! [`Analyzer`] runs on the audio thread (fixed-size state, no allocation, no locks): each block
//! feeds left and right through a bank of band-pass biquads and into running energy sums. The
//! result is published through [`crate::Meters`] as atomics, like the level meters.
//!
//! The bank's 62 filters (31 bands, two channels) run side by side, one sample at a time
//! across all of them, from flat arrays of coefficients and state ([`Bank`]): each filter's
//! recurrence waits on its previous sample, so running them one after another left the CPU
//! idle most of the time, while side by side they pipeline and vectorise. Every filter
//! computes exactly what a [`Biquad`] would.

use serde::Serialize;
use studio_dsp::biquad::{Coeffs, Shape};

/// Number of spectrum bands.
pub const BANDS: usize = 31;

/// Centre frequencies of the spectrum bands (ISO third octaves, 20 Hz to 20 kHz).
pub const BAND_HZ: [f32; BANDS] = [
    20.0, 25.0, 31.5, 40.0, 50.0, 63.0, 80.0, 100.0, 125.0, 160.0, 200.0, 250.0, 315.0, 400.0,
    500.0, 630.0, 800.0, 1000.0, 1250.0, 1600.0, 2000.0, 2500.0, 3150.0, 4000.0, 5000.0, 6300.0,
    8000.0, 10000.0, 12500.0, 16000.0, 20000.0,
];

/// Q of a third-octave band-pass.
const BAND_Q: f32 = 4.32;
/// Window of the correlation, balance and width figures (exponential, seconds).
const STEREO_SECONDS: f32 = 0.3;
/// Spectrum ballistics (exponential, seconds).
const BAND_ATTACK_SECONDS: f32 = 0.03;
const BAND_RELEASE_SECONDS: f32 = 0.3;
/// Mean energy below this (-80 dBFS) counts as silence for the stereo figures.
const SILENT_ENERGY: f32 = 1e-8;

/// The master's stereo picture and spectrum right now.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct MasterAnalysis {
    /// Correlation of left and right over ~300 ms: +1 mono, 0 unrelated, -1 out of phase.
    /// 0 when silent.
    pub correlation: f32,
    /// Where the energy sits: -1 all left, 0 centred, +1 all right.
    pub balance: f32,
    /// Side energy over total energy: 0 mono, 0.5 wide (unrelated channels), 1 out of phase.
    pub width: f32,
    /// Level per band of [`BAND_HZ`], linear: a full-scale sine at a band's centre reads 1.0.
    /// Bands above the stream's Nyquist range read 0.
    pub bands: [f32; BANDS],
}

impl Default for MasterAnalysis {
    fn default() -> Self {
        Self {
            correlation: 0.0,
            balance: 0.0,
            width: 0.0,
            bands: [0.0; BANDS],
        }
    }
}

/// Filters per channel in [`Bank`]: the bands, padded to a multiple of the vector width.
const LANES_PER_CHANNEL: usize = 32;
const LANES: usize = 2 * LANES_PER_CHANNEL;

/// The band filters as flat arrays, lane `ch * LANES_PER_CHANNEL + band`, each a transposed
/// direct form II biquad as in [`studio_dsp::biquad::Biquad`]. Padding lanes and bands the
/// sample rate cannot hold have zero coefficients, so they output zero.
#[derive(Clone)]
struct Bank {
    b0: [f32; LANES],
    b1: [f32; LANES],
    b2: [f32; LANES],
    a1: [f32; LANES],
    a2: [f32; LANES],
    z1: [f32; LANES],
    z2: [f32; LANES],
}

impl Bank {
    fn new(sr: f32) -> Self {
        let mut bank = Self {
            b0: [0.0; LANES],
            b1: [0.0; LANES],
            b2: [0.0; LANES],
            a1: [0.0; LANES],
            a2: [0.0; LANES],
            z1: [0.0; LANES],
            z2: [0.0; LANES],
        };
        for (b, &hz) in BAND_HZ.iter().enumerate() {
            if hz >= sr * 0.45 {
                continue;
            }
            let c = Coeffs::new(Shape::BandPass, hz, BAND_Q, 0.0, sr);
            for ch in 0..2 {
                let i = ch * LANES_PER_CHANNEL + b;
                bank.b0[i] = c.b0;
                bank.b1[i] = c.b1;
                bank.b2[i] = c.b2;
                bank.a1[i] = c.a1;
                bank.a2[i] = c.a2;
            }
        }
        bank
    }

    fn reset(&mut self) {
        self.z1 = [0.0; LANES];
        self.z2 = [0.0; LANES];
    }

    /// Runs the block through every filter; adds each lane's squared output to `energy`.
    #[inline(never)]
    fn run(&mut self, left: &[f32], right: &[f32], energy: &mut [f32; LANES]) {
        let mut x = [0f32; LANES];
        for (&l, &r) in left.iter().zip(right) {
            x[..LANES_PER_CHANNEL].fill(l);
            x[LANES_PER_CHANNEL..].fill(r);
            for i in 0..LANES {
                let y = self.b0[i] * x[i] + self.z1[i];
                self.z1[i] = self.b1[i] * x[i] - self.a1[i] * y + self.z2[i];
                self.z2[i] = self.b2[i] * x[i] - self.a2[i] * y;
                energy[i] += y * y;
            }
        }
    }
}

/// Audio-thread state of the master analysis.
pub struct Analyzer {
    sample_rate: f32,
    /// The band filters of both channels.
    bank: Bank,
    /// Smoothed mean-square band output (both channels averaged).
    band_ms: [f32; BANDS],
    /// Running means of l·r, l², r².
    lr: f32,
    ll: f32,
    rr: f32,
    last: MasterAnalysis,
    /// Whether the spectrum bands are analysed (see [`Analyzer::set_spectrum`]).
    spectrum: bool,
}

impl Analyzer {
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate.max(1.0);
        Self {
            sample_rate: sr,
            bank: Bank::new(sr),
            band_ms: [0.0; BANDS],
            lr: 0.0,
            ll: 0.0,
            rr: 0.0,
            last: MasterAnalysis::default(),
            spectrum: true,
        }
    }

    /// Turns the spectrum bands on or off. Off, the bank does not run and the bands read 0 (the
    /// stereo figures are kept). Switching on starts the bands from silence. Does not allocate.
    pub fn set_spectrum(&mut self, on: bool) {
        if on != self.spectrum {
            self.spectrum = on;
            self.bank.reset();
            self.band_ms = [0.0; BANDS];
        }
    }

    /// Forgets everything heard so far.
    pub fn reset(&mut self) {
        self.bank.reset();
        self.band_ms = [0.0; BANDS];
        self.lr = 0.0;
        self.ll = 0.0;
        self.rr = 0.0;
        self.last = MasterAnalysis::default();
    }

    /// The figures as of the last block.
    pub fn last(&self) -> MasterAnalysis {
        self.last
    }

    /// Takes in one block of the master output and returns the updated figures. Does not
    /// allocate.
    pub fn process(&mut self, left: &[f32], right: &[f32]) -> MasterAnalysis {
        let n = left.len().min(right.len());
        if n == 0 {
            return self.last;
        }
        let secs = n as f32 / self.sample_rate;
        let inv = 1.0 / n as f32;

        // Stereo figures: block means folded into exponential running means.
        let (mut lr, mut ll, mut rr) = (0f32, 0f32, 0f32);
        for (&l, &r) in left[..n].iter().zip(&right[..n]) {
            lr += l * r;
            ll += l * l;
            rr += r * r;
        }
        if !(lr.is_finite() && ll.is_finite() && rr.is_finite()) {
            self.reset();
            return self.last;
        }
        let k = 1.0 - (-secs / STEREO_SECONDS).exp();
        self.lr += k * (lr * inv - self.lr);
        self.ll += k * (ll * inv - self.ll);
        self.rr += k * (rr * inv - self.rr);
        let total = self.ll + self.rr;
        let (correlation, balance, width) = if total < SILENT_ENERGY {
            (0.0, 0.0, 0.0)
        } else {
            let prod = (self.ll * self.rr).sqrt();
            let corr = if prod > 1e-12 { self.lr / prod } else { 0.0 };
            (
                corr.clamp(-1.0, 1.0),
                ((self.rr - self.ll) / total).clamp(-1.0, 1.0),
                (0.5 - self.lr / total).clamp(0.0, 1.0),
            )
        };

        // Spectrum: mean-square band output this block, with attack/release ballistics.
        let attack = 1.0 - (-secs / BAND_ATTACK_SECONDS).exp();
        let release = 1.0 - (-secs / BAND_RELEASE_SECONDS).exp();
        let mut energy = [0f32; LANES];
        let mut bands = [0f32; BANDS];
        if !self.spectrum {
            self.last = MasterAnalysis {
                correlation,
                balance,
                width,
                bands,
            };
            return self.last;
        }
        self.bank.run(&left[..n], &right[..n], &mut energy);
        for (b, out) in bands.iter_mut().enumerate() {
            let sum = energy[b] + energy[LANES_PER_CHANNEL + b];
            let ms = sum * inv * 0.5;
            let held = &mut self.band_ms[b];
            *held += if ms > *held { attack } else { release } * (ms - *held);
            if !held.is_finite() {
                *held = 0.0;
            }
            // A sine of amplitude A has mean square A²/2.
            *out = (*held * 2.0).sqrt();
        }

        self.last = MasterAnalysis {
            correlation,
            balance,
            width,
            bands,
        };
        self.last
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    const SR: f32 = 48_000.0;

    fn sine(hz: f32, frames: usize) -> Vec<f32> {
        (0..frames)
            .map(|i| (TAU * hz * i as f32 / SR).sin() * 0.5)
            .collect()
    }

    /// Feeds half a second in 512-frame blocks.
    fn run(a: &mut Analyzer, l: &[f32], r: &[f32]) -> MasterAnalysis {
        for (l, r) in l.chunks(512).zip(r.chunks(512)) {
            a.process(l, r);
        }
        a.last()
    }

    #[test]
    fn identical_channels_correlate_and_inverted_anticorrelate() {
        let s = sine(440.0, 24_000);
        let m = run(&mut Analyzer::new(SR), &s, &s);
        assert!((m.correlation - 1.0).abs() < 1e-3, "{m:?}");
        assert!(m.balance.abs() < 1e-3 && m.width < 1e-3, "{m:?}");

        let inv: Vec<f32> = s.iter().map(|x| -x).collect();
        let m = run(&mut Analyzer::new(SR), &s, &inv);
        assert!((m.correlation + 1.0).abs() < 1e-3, "{m:?}");
        assert!((m.width - 1.0).abs() < 1e-3, "{m:?}");
    }

    #[test]
    fn balance_follows_the_louder_side_and_silence_reads_zero() {
        let s = sine(440.0, 24_000);
        let quiet: Vec<f32> = s.iter().map(|x| x * 0.1).collect();
        let m = run(&mut Analyzer::new(SR), &quiet, &s);
        assert!(m.balance > 0.9, "{m:?}");
        let silent = vec![0.0; 24_000];
        let m = run(&mut Analyzer::new(SR), &silent, &silent);
        assert_eq!(m, MasterAnalysis::default());
    }

    #[test]
    fn a_1khz_sine_peaks_its_band() {
        let s = sine(1000.0, 24_000);
        let m = run(&mut Analyzer::new(SR), &s, &s);
        let top = (0..BANDS)
            .max_by(|&a, &b| m.bands[a].total_cmp(&m.bands[b]))
            .unwrap();
        assert_eq!(BAND_HZ[top], 1000.0, "{:?}", m.bands);
        // Amplitude 0.5 reads about 0.5 in its own band, and far bands stay quiet.
        assert!((m.bands[top] - 0.5).abs() < 0.05, "{}", m.bands[top]);
        assert!(
            m.bands[0] < 0.01 && m.bands[BANDS - 1] < 0.01,
            "{:?}",
            m.bands
        );
    }

    #[test]
    fn bands_past_nyquist_read_zero() {
        let mut a = Analyzer::new(32_000.0);
        let noise: Vec<f32> = (0..8_000u32)
            .map(|i| ((i.wrapping_mul(2_654_435_761) >> 8) as f32 / 8_388_608.0) - 1.0)
            .collect();
        let m = run(&mut a, &noise, &noise);
        assert_eq!(m.bands[BANDS - 1], 0.0);
        assert!(m.bands[BANDS - 3] > 0.0);
    }

    #[test]
    fn the_bank_filters_as_one_biquad_per_band_and_channel_would() {
        use studio_dsp::biquad::Biquad;
        let mut bank = Bank::new(SR);
        let mut refs: Vec<[Biquad; 2]> = BAND_HZ
            .iter()
            .map(|&hz| [Biquad::with(Shape::BandPass, hz, BAND_Q, 0.0, SR); 2])
            .collect();
        let noise = |seed: u32| -> Vec<f32> {
            (0..4_096u32)
                .map(|i| {
                    ((i.wrapping_add(seed).wrapping_mul(2_654_435_761) >> 8) as f32 / 8_388_608.0)
                        - 1.0
                })
                .collect()
        };
        let (l, r) = (noise(1), noise(77));
        for (bl, br) in l.chunks(256).zip(r.chunks(256)) {
            let mut energy = [0f32; LANES];
            bank.run(bl, br, &mut energy);
            for (b, [fl, fr]) in refs.iter_mut().enumerate() {
                let sq = |f: &mut Biquad, x: f32| {
                    let y = f.process(x);
                    y * y
                };
                let el = bl.iter().fold(0f32, |e, &x| e + sq(fl, x));
                let er = br.iter().fold(0f32, |e, &x| e + sq(fr, x));
                // The same arithmetic in the same order: bit for bit.
                assert_eq!(energy[b], el, "band {b}, left");
                assert_eq!(energy[LANES_PER_CHANNEL + b], er, "band {b}, right");
            }
        }
    }
}
