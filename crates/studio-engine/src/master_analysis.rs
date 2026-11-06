//! Live analysis of the master output: stereo correlation, balance and width, and a coarse
//! spectrum in 31 third-octave bands.
//!
//! [`Analyzer`] runs on the audio thread (fixed-size state, no allocation, no locks): each block
//! feeds left and right through a bank of band-pass biquads and into running energy sums. The
//! result is published through [`crate::Meters`] as atomics, like the level meters.

use serde::Serialize;
use studio_dsp::biquad::{Biquad, Shape};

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

/// Audio-thread state of the master analysis.
pub struct Analyzer {
    sample_rate: f32,
    /// Band filters per channel; `None` for bands the sample rate cannot hold.
    filters: [[Option<Biquad>; BANDS]; 2],
    /// Smoothed mean-square band output (both channels averaged).
    band_ms: [f32; BANDS],
    /// Running means of l·r, l², r².
    lr: f32,
    ll: f32,
    rr: f32,
    last: MasterAnalysis,
}

impl Analyzer {
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate.max(1.0);
        let band =
            |hz: f32| (hz < sr * 0.45).then(|| Biquad::with(Shape::BandPass, hz, BAND_Q, 0.0, sr));
        let bank = || BAND_HZ.map(band);
        Self {
            sample_rate: sr,
            filters: [bank(), bank()],
            band_ms: [0.0; BANDS],
            lr: 0.0,
            ll: 0.0,
            rr: 0.0,
            last: MasterAnalysis::default(),
        }
    }

    /// Forgets everything heard so far.
    pub fn reset(&mut self) {
        for f in self.filters.iter_mut().flatten().flatten() {
            f.reset();
        }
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
        let mut bands = [0f32; BANDS];
        for (b, out) in bands.iter_mut().enumerate() {
            let mut sum = 0f32;
            for (ch, input) in [&left[..n], &right[..n]].into_iter().enumerate() {
                if let Some(f) = self.filters[ch][b].as_mut() {
                    for &x in input {
                        let y = f.process(x);
                        sum += y * y;
                    }
                }
            }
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
}
