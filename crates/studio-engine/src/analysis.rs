//! Measurements of rendered audio, so agents (who cannot listen) can judge what they made:
//! levels, clipping, silence, how the loudness moves over time, integrated loudness and the
//! balance across frequency bands.

use crate::Stereo;
use serde::Serialize;
use studio_dsp::biquad::{Biquad, Shape};

#[derive(Debug, Clone, Serialize)]
pub struct Analysis {
    pub seconds: f64,
    pub peak_db: f32,
    pub rms_db: f32,
    /// Samples at or above full scale.
    pub clipped_samples: usize,
    /// RMS per 100 ms window, in dB: the shape of the track over time.
    pub rms_envelope_db: Vec<f32>,
    /// Correlation of left and right (1 mono, 0 wide, negative phasey).
    pub stereo_correlation: f32,
    /// Integrated loudness (BS.1770, gated), `None` when everything is below the -70 LUFS gate.
    pub loudness_lufs: Option<f32>,
}

pub fn to_db(x: f32) -> f32 {
    if x <= 1e-9 {
        -180.0
    } else {
        20.0 * x.log10()
    }
}

pub fn analyze(a: &Stereo) -> Analysis {
    let n = a.len().max(1);
    let mut peak = 0f32;
    let mut sum = 0f64;
    let mut clipped = 0;
    let (mut lr, mut ll, mut rr) = (0f64, 0f64, 0f64);
    for (&l, &r) in a.left.iter().zip(&a.right) {
        peak = peak.max(l.abs()).max(r.abs());
        sum += (l * l + r * r) as f64 * 0.5;
        if l.abs() >= 1.0 || r.abs() >= 1.0 {
            clipped += 1;
        }
        lr += (l * r) as f64;
        ll += (l * l) as f64;
        rr += (r * r) as f64;
    }
    let rms_envelope_db = rms_envelope(a, a.sample_rate as usize / 10);
    let corr = if ll > 0.0 && rr > 0.0 {
        (lr / (ll * rr).sqrt()) as f32
    } else {
        1.0
    };
    Analysis {
        seconds: a.seconds(),
        peak_db: to_db(peak),
        rms_db: to_db((sum / n as f64).sqrt() as f32),
        clipped_samples: clipped,
        rms_envelope_db,
        stereo_correlation: corr,
        loudness_lufs: loudness_lufs(a),
    }
}

/// RMS in dB per window of `frames`, rounded to 0.1 dB.
pub fn rms_envelope(a: &Stereo, frames: usize) -> Vec<f32> {
    let win = frames.max(1);
    a.left
        .chunks(win)
        .zip(a.right.chunks(win))
        .map(|(l, r)| {
            let s: f32 = l.iter().zip(r).map(|(x, y)| (x * x + y * y) * 0.5).sum();
            round1(to_db((s / l.len() as f32).sqrt()))
        })
        .collect()
}

/// `x` rounded to one decimal, the precision levels are reported in.
pub fn round1(x: f32) -> f32 {
    (x * 10.0).round() / 10.0
}

/// The frequency bands [`spectrum_bands`] measures: name, low and high edge in Hz.
pub const BANDS: [(&str, f32, f32); 6] = [
    ("sub", 20.0, 60.0),
    ("bass", 60.0, 250.0),
    ("low_mid", 250.0, 500.0),
    ("mid", 500.0, 2_000.0),
    ("high_mid", 2_000.0, 6_000.0),
    ("air", 6_000.0, 20_000.0),
];

/// Energy in one frequency band.
#[derive(Debug, Clone, Serialize)]
pub struct Band {
    pub name: &'static str,
    pub lo_hz: f32,
    pub hi_hz: f32,
    /// RMS of the band-limited signal, in dB full scale.
    pub rms_db: f32,
    /// Relative to the loudest band (0 is the loudest, -12 is 12 dB below it).
    pub rel_db: f32,
    /// Peak of the band-limited signal, in dB full scale. Short sounds (hats, clicks) read low in
    /// `rms_db` but show here; `peak_db - rms_db` is the band's crest factor.
    pub peak_db: f32,
}

/// Measures [`BANDS`]: each band is the signal through a 4th-order Butterworth high pass at the
/// low edge and a 4th-order low pass at the high edge (24 dB/octave), both channels averaged.
pub fn spectrum_bands(a: &Stereo) -> Vec<Band> {
    // A part that stops leaves the filters ringing down into denormals, which are ~10x slower.
    let _ftz = studio_dsp::FlushDenormals::new();
    let sr = a.sample_rate as f32;
    let q = std::f32::consts::FRAC_1_SQRT_2;
    let n = a.len().max(1) as f64;
    let measured: Vec<(f64, f32)> = BANDS
        .iter()
        .map(|&(_, lo, hi)| {
            let mut sum = 0f64;
            let mut peak = 0f32;
            for ch in [&a.left, &a.right] {
                let mut f = [
                    Biquad::with(Shape::HighPass, lo, q, 0.0, sr),
                    Biquad::with(Shape::HighPass, lo, q, 0.0, sr),
                    Biquad::with(Shape::LowPass, hi, q, 0.0, sr),
                    Biquad::with(Shape::LowPass, hi, q, 0.0, sr),
                ];
                for &x in ch.iter() {
                    let y = f.iter_mut().fold(x, |y, b| b.process(y));
                    sum += (y * y) as f64;
                    peak = peak.max(y.abs());
                }
            }
            (sum / (2.0 * n), peak)
        })
        .collect();
    let loudest = measured.iter().map(|m| m.0).fold(0f64, f64::max);
    BANDS
        .iter()
        .zip(&measured)
        .map(|(&(name, lo_hz, hi_hz), &(p, peak))| {
            let rms_db = round1(to_db(p.sqrt() as f32));
            Band {
                name,
                lo_hz,
                hi_hz,
                rms_db,
                rel_db: round1(rms_db - round1(to_db(loudest.sqrt() as f32))).min(0.0),
                peak_db: round1(to_db(peak)),
            }
        })
        .collect()
}

/// The names of the bands within `within_db` of the loudest, loudest first: where a sound sits.
/// Empty for silence.
pub fn dominant_bands(bands: &[Band], within_db: f32) -> Vec<&'static str> {
    let mut b: Vec<&Band> = bands
        .iter()
        .filter(|b| b.rel_db >= -within_db && b.rms_db > -100.0)
        .collect();
    b.sort_by(|x, y| y.rms_db.total_cmp(&x.rms_db));
    b.into_iter().map(|b| b.name).collect()
}

/// Integrated loudness in LUFS after ITU-R BS.1770-4, rounded to 0.1: K-weighting (a +4 dB
/// shelf above ~1.7 kHz and a 38 Hz high pass), mean square over 400 ms blocks with 75% overlap,
/// an absolute gate at -70 LUFS and a relative gate 10 LU below the ungated mean. A buffer
/// shorter than one block is measured as a single block. `None` when nothing passes the gates
/// (silence). The same figure as [`crate::loudness::measure`]'s `integrated`.
pub fn loudness_lufs(a: &Stereo) -> Option<f32> {
    crate::loudness::measure(a).integrated.map(round1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq: f32, amp: f32, seconds: f32) -> Stereo {
        let sr = 48_000;
        let n = (seconds * sr as f32) as usize;
        let s: Vec<f32> = (0..n)
            .map(|i| amp * (std::f32::consts::TAU * freq * i as f32 / sr as f32).sin())
            .collect();
        Stereo {
            sample_rate: sr,
            left: s.clone(),
            right: s,
        }
    }

    fn loudest(a: &Stereo) -> &'static str {
        dominant_bands(&spectrum_bands(a), 0.0)[0]
    }

    #[test]
    fn a_short_click_reads_low_in_rms_but_shows_its_peak() {
        let mut a = sine(8_000.0, 0.0, 1.0);
        for i in 0..48 {
            let x = 0.5 * (std::f32::consts::TAU * 8_000.0 * i as f32 / 48_000.0).sin();
            a.left[24_000 + i] = x;
            a.right[24_000 + i] = x;
        }
        let air = spectrum_bands(&a)
            .into_iter()
            .find(|b| b.name == "air")
            .unwrap();
        assert!(air.rms_db < -30.0, "{}", air.rms_db);
        assert!(air.peak_db > -12.0, "{}", air.peak_db);
        let tone = spectrum_bands(&sine(1_000.0, 0.5, 0.5));
        let mid = tone.iter().find(|b| b.name == "mid").unwrap();
        assert!(
            (mid.peak_db - mid.rms_db - 3.0).abs() < 1.0,
            "a sine's crest is 3 dB: {mid:?}"
        );
    }

    #[test]
    fn sines_land_in_their_band() {
        assert_eq!(loudest(&sine(40.0, 0.5, 1.0)), "sub");
        assert_eq!(loudest(&sine(100.0, 0.5, 0.5)), "bass");
        assert_eq!(loudest(&sine(1_000.0, 0.5, 0.5)), "mid");
        assert_eq!(loudest(&sine(3_000.0, 0.5, 0.5)), "high_mid");
        assert_eq!(loudest(&sine(10_000.0, 0.5, 0.5)), "air");
        let bands = spectrum_bands(&sine(1_000.0, 0.5, 0.5));
        let mid = bands.iter().find(|b| b.name == "mid").unwrap();
        // A sine of amplitude 0.5 has an RMS of -9 dB; the band edges an octave away take ~1 dB.
        assert!((mid.rms_db + 10.0).abs() < 0.5, "{}", mid.rms_db);
        assert_eq!(mid.rel_db, 0.0);
        let air = bands.iter().find(|b| b.name == "air").unwrap();
        assert!(air.rel_db < -30.0, "{}", air.rel_db);
    }

    #[test]
    fn loudness_of_a_reference_sine_and_silence() {
        // A full-scale 1 kHz sine in both channels: -3 dB RMS per channel, +3 dB for two
        // channels, +0.7 dB of K-weighting at 1 kHz, -0.691: about 0 LUFS.
        let l = loudness_lufs(&sine(997.0, 1.0, 1.0)).unwrap();
        assert!((l - 0.0).abs() < 0.5, "{l}");
        let quieter = loudness_lufs(&sine(997.0, 0.1, 1.0)).unwrap();
        assert!((l - quieter - 20.0).abs() < 0.2, "{l} {quieter}");
        assert_eq!(loudness_lufs(&sine(997.0, 0.0, 0.5)), None);
        // Gating: a second of silence after half a second of sine would pull a plain mean down
        // by ~4.8 dB; only the blocks straddling the edge count.
        let mut padded = sine(997.0, 0.1, 0.5);
        padded.left.extend(vec![0.0; 48_000]);
        padded.right.extend(vec![0.0; 48_000]);
        let p = loudness_lufs(&padded).unwrap();
        assert!(p < quieter && p > quieter - 2.5, "{p} {quieter}");
    }

    #[test]
    fn envelope_windows() {
        let a = sine(440.0, 0.5, 1.0);
        assert_eq!(rms_envelope(&a, 4_800).len(), 10);
        let one = rms_envelope(&a, 48_000);
        assert_eq!(one.len(), 1);
        assert!((one[0] + 9.0).abs() < 0.2);
    }
}
