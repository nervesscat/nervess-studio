//! `nervess analyze`: loudness (integrated, momentary and short-term max, loudness range), sample
//! and true peak, RMS, clipping, stereo correlation and a band spectrum of a WAV or FLAC file
//! (or of a project, rendered first).

use anyhow::{bail, Context, Result};
use serde::Serialize;
use std::fmt::Write;
use std::path::Path;
use studio_dsp::biquad::{Biquad, Shape};
use studio_engine::analysis::{self, round1, to_db, Band};
use studio_engine::Stereo;

#[derive(Debug, Serialize)]
pub struct Report {
    pub file: String,
    pub sample_rate: u32,
    pub seconds: f64,
    pub peak_db: f32,
    /// Inter-sample peak, 4x oversampled (dBTP).
    pub true_peak_db: f32,
    pub rms_db: f32,
    pub clipped_samples: usize,
    pub stereo_correlation: f32,
    pub loudness_lufs: Option<f32>,
    pub momentary_max_lufs: Option<f32>,
    pub short_term_max_lufs: Option<f32>,
    /// EBU R128 loudness range (LU).
    pub loudness_range_lu: Option<f32>,
    /// Peak to loudness ratio: true peak minus integrated loudness.
    pub plr_db: Option<f32>,
    pub spectrum: Vec<Band>,
    /// The bands within 6 dB of the loudest, loudest first.
    pub dominant_bands: Vec<&'static str>,
}

/// Reads WAV or FLAC as stereo float.
pub fn read_audio(path: &Path) -> Result<Stereo> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ext == "flac" {
        return read_flac(path);
    }
    studio_engine::wav::read(path).with_context(|| format!("reading {}", path.display()))
}

fn read_flac(path: &Path) -> Result<Stereo> {
    let mut r =
        claxon::FlacReader::open(path).with_context(|| format!("reading {}", path.display()))?;
    let info = r.streaminfo();
    let ch = info.channels.max(1) as usize;
    let scale = 1.0 / (1u64 << (info.bits_per_sample - 1)) as f32;
    let samples: Vec<i32> = r
        .samples()
        .collect::<Result<_, _>>()
        .with_context(|| format!("decoding {}", path.display()))?;
    let mut out = Stereo {
        sample_rate: info.sample_rate,
        left: Vec::with_capacity(samples.len() / ch),
        right: Vec::with_capacity(samples.len() / ch),
    };
    for f in samples.chunks(ch) {
        out.left.push(f[0] as f32 * scale);
        out.right.push(*f.get(1).unwrap_or(&f[0]) as f32 * scale);
    }
    Ok(out)
}

pub fn analyse(file: &str, a: &Stereo) -> Result<Report> {
    if a.is_empty() {
        bail!("{file}: no audio");
    }
    let basic = analysis::analyze(a);
    let spectrum = analysis::spectrum_bands(a);
    let dominant = analysis::dominant_bands(&spectrum, 6.0);
    let (momentary, short_term, lra) = loudness_stats(a);
    let true_peak = round1(true_peak_db(a).max(basic.peak_db));
    Ok(Report {
        file: file.into(),
        sample_rate: a.sample_rate,
        seconds: (basic.seconds * 1000.0).round() / 1000.0,
        peak_db: round1(basic.peak_db),
        true_peak_db: true_peak,
        rms_db: round1(basic.rms_db),
        clipped_samples: basic.clipped_samples,
        stereo_correlation: (basic.stereo_correlation * 100.0).round() / 100.0,
        loudness_lufs: basic.loudness_lufs,
        momentary_max_lufs: momentary,
        short_term_max_lufs: short_term,
        loudness_range_lu: lra,
        plr_db: basic.loudness_lufs.map(|l| round1(true_peak - l)),
        spectrum,
        dominant_bands: dominant,
    })
}

/// Momentary (400 ms) max, short-term (3 s) max and loudness range, from K-weighted power in
/// 100 ms steps (BS.1770 / EBU Tech 3342).
/// K-weighted power summed over both channels per 100 ms step, and the step in samples.
fn k_power(a: &Stereo) -> (Vec<f64>, usize) {
    let sr = a.sample_rate as f32;
    let step = (a.sample_rate as usize / 10).max(1);
    let steps = a.len() / step;
    let mut power = vec![0f64; steps];
    for ch in [&a.left, &a.right] {
        let mut shelf = Biquad::with(Shape::HighShelf, 1681.974, 0.707_175, 3.999_844, sr);
        let mut hp = Biquad::with(Shape::HighPass, 38.135_47, 0.500_327, 0.0, sr);
        for (i, &x) in ch.iter().take(steps * step).enumerate() {
            let y = hp.process(shelf.process(x)) as f64;
            power[i / step] += y * y;
        }
    }
    (power, step)
}

fn lufs_of(ms: f64) -> f32 {
    (-0.691 + 10.0 * ms.max(1e-20).log10()) as f32
}

/// Short-term loudness (3 s window) once a second, from the first full window: the shape of
/// the song's loudness. `None` where it is below -70 LUFS.
pub fn short_term_envelope(a: &Stereo) -> Vec<Option<f32>> {
    let (power, step) = k_power(a);
    if power.len() < 30 {
        return Vec::new();
    }
    (0..=power.len() - 30)
        .step_by(10)
        .map(|i| {
            let l = lufs_of(power[i..i + 30].iter().sum::<f64>() / (30 * step) as f64);
            (l > -70.0).then(|| round1(l))
        })
        .collect()
}

fn loudness_stats(a: &Stereo) -> (Option<f32>, Option<f32>, Option<f32>) {
    let (power, step) = k_power(a);
    let steps = power.len();
    let lufs = lufs_of;
    let window = |n: usize| -> Vec<f32> {
        if steps < n {
            return Vec::new();
        }
        (0..=steps - n)
            .map(|i| lufs(power[i..i + n].iter().sum::<f64>() / (n * step) as f64))
            .collect()
    };
    let max = |v: &[f32]| {
        v.iter()
            .copied()
            .filter(|&l| l > -70.0)
            .reduce(f32::max)
            .map(round1)
    };
    let m = window(4);
    let s = window(30);
    // LRA: short-term values above -70 LUFS and within 20 LU of their mean power, 10th to 95th
    // percentile.
    let abs: Vec<f32> = s.iter().copied().filter(|&l| l > -70.0).collect();
    let lra = (!abs.is_empty())
        .then(|| {
            let mean = abs
                .iter()
                .map(|&l| 10f64.powf(l as f64 / 10.0))
                .sum::<f64>()
                / abs.len() as f64;
            let gate = 10.0 * mean.log10() as f32 - 20.0;
            let mut g: Vec<f32> = abs.into_iter().filter(|&l| l > gate).collect();
            g.sort_by(f32::total_cmp);
            (!g.is_empty()).then(|| {
                let at = |q: f32| g[((g.len() - 1) as f32 * q).round() as usize];
                round1(at(0.95) - at(0.10))
            })
        })
        .flatten();
    (max(&m), max(&s), lra)
}

/// The largest inter-sample peak, by 4x windowed-sinc interpolation.
pub fn true_peak_db(a: &Stereo) -> f32 {
    const TAPS: usize = 12; // each side
    const OS: usize = 4;
    let mut coef = [[0f32; 2 * TAPS]; OS];
    for (ph, c) in coef.iter_mut().enumerate().skip(1) {
        let frac = ph as f32 / OS as f32;
        for (k, v) in c.iter_mut().enumerate() {
            let t = k as f32 - (TAPS as f32 - 1.0) - frac;
            let sinc = if t.abs() < 1e-6 {
                1.0
            } else {
                (std::f32::consts::PI * t).sin() / (std::f32::consts::PI * t)
            };
            let w = 0.5 + 0.5 * (std::f32::consts::PI * t / (TAPS as f32 + 1.0)).cos();
            *v = sinc * w;
        }
    }
    let mut peak = 0f32;
    for ch in [&a.left, &a.right] {
        for x in ch.iter() {
            peak = peak.max(x.abs());
        }
        if ch.len() < 2 * TAPS {
            continue;
        }
        for i in 0..=ch.len() - 2 * TAPS {
            let w = &ch[i..i + 2 * TAPS];
            for c in &coef[1..] {
                let y: f32 = w.iter().zip(c).map(|(x, c)| x * c).sum();
                peak = peak.max(y.abs());
            }
        }
    }
    to_db(peak)
}

pub fn markdown(r: &Report) -> String {
    let mut s = String::new();
    let opt = |v: Option<f32>, unit: &str| v.map_or("-".to_string(), |v| format!("{v} {unit}"));
    let _ = writeln!(s, "# {}\n", r.file);
    let _ = writeln!(s, "| Measure | Value |");
    let _ = writeln!(s, "|---|---|");
    let rows = [
        ("Length", format!("{} s at {} Hz", r.seconds, r.sample_rate)),
        ("Integrated loudness", opt(r.loudness_lufs, "LUFS")),
        ("Short-term max", opt(r.short_term_max_lufs, "LUFS")),
        ("Momentary max", opt(r.momentary_max_lufs, "LUFS")),
        ("Loudness range", opt(r.loudness_range_lu, "LU")),
        ("True peak", format!("{} dBTP", r.true_peak_db)),
        ("Sample peak", format!("{} dBFS", r.peak_db)),
        ("RMS", format!("{} dBFS", r.rms_db)),
        ("PLR", opt(r.plr_db, "dB")),
        ("Clipped samples", r.clipped_samples.to_string()),
        ("Stereo correlation", r.stereo_correlation.to_string()),
    ];
    for (k, v) in rows {
        let _ = writeln!(s, "| {k} | {v} |");
    }
    let _ = writeln!(s, "\n## Spectrum\n");
    let _ = writeln!(s, "| Band | Range | RMS | Relative |");
    let _ = writeln!(s, "|---|---|---|---|");
    for b in &r.spectrum {
        let _ = writeln!(
            s,
            "| {} | {}-{} Hz | {} dB | {} dB |",
            b.name, b.lo_hz, b.hi_hz, b.rms_db, b.rel_db
        );
    }
    if !r.dominant_bands.is_empty() {
        let _ = writeln!(s, "\nSits in: {}", r.dominant_bands.join(", "));
    }
    s
}

/// One section of a project, measured.
#[derive(Debug, Serialize)]
pub struct SectionLevels {
    pub section: String,
    pub from_beats: f64,
    pub to_beats: f64,
    pub seconds: f64,
    pub loudness_lufs: Option<f32>,
    pub peak_db: f32,
    pub rms_db: f32,
    /// Loudness against the whole song's (LU): how the energy moves through the arrangement.
    pub relative_lu: Option<f32>,
    pub dominant_bands: Vec<&'static str>,
}

/// Measures each `(name, from, to)` section (seconds from the start of `a`).
pub fn sections(
    a: &Stereo,
    song_lufs: Option<f32>,
    list: &[(String, f64, f64, f64, f64)],
) -> Vec<SectionLevels> {
    let sr = a.sample_rate as f64;
    list.iter()
        .map(|(name, from_b, to_b, from_s, to_s)| {
            let lo = ((from_s * sr) as usize).min(a.len());
            let hi = ((to_s * sr) as usize).clamp(lo, a.len());
            let part = Stereo {
                sample_rate: a.sample_rate,
                left: a.left[lo..hi].to_vec(),
                right: a.right[lo..hi].to_vec(),
            };
            let basic = analysis::analyze(&part);
            let bands = analysis::spectrum_bands(&part);
            SectionLevels {
                section: name.clone(),
                from_beats: *from_b,
                to_beats: *to_b,
                seconds: ((to_s - from_s) * 1000.0).round() / 1000.0,
                loudness_lufs: basic.loudness_lufs,
                peak_db: round1(basic.peak_db),
                rms_db: round1(basic.rms_db),
                relative_lu: basic
                    .loudness_lufs
                    .zip(song_lufs)
                    .map(|(l, s)| round1(l - s)),
                dominant_bands: analysis::dominant_bands(&bands, 6.0),
            }
        })
        .collect()
}

pub fn sections_markdown(rows: &[SectionLevels]) -> String {
    let mut s = String::from(
        "\n## Sections\n\n| Section | Beats | LUFS | vs song | Peak | Sits in |\n|---|---|---|---|---|---|\n",
    );
    let opt = |v: Option<f32>| v.map_or("-".to_string(), |v| v.to_string());
    for r in rows {
        let _ = writeln!(
            s,
            "| {} | {}-{} | {} | {} | {} | {} |",
            r.section,
            r.from_beats,
            r.to_beats,
            opt(r.loudness_lufs),
            opt(r.relative_lu),
            r.peak_db,
            r.dominant_bands.join(", ")
        );
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(hz: f32, amp: f32, secs: f32) -> Stereo {
        let sr = 48_000;
        let n = (sr as f32 * secs) as usize;
        let v: Vec<f32> = (0..n)
            .map(|i| amp * (std::f32::consts::TAU * hz * i as f32 / sr as f32).sin())
            .collect();
        Stereo {
            sample_rate: sr,
            left: v.clone(),
            right: v,
        }
    }

    #[test]
    fn a_full_scale_sine_measures_as_expected() {
        let r = analyse("sine", &sine(1000.0, 0.5, 1.0)).unwrap();
        assert!((r.peak_db + 6.0).abs() < 0.2, "{}", r.peak_db);
        assert!((r.true_peak_db + 6.0).abs() < 0.3, "{}", r.true_peak_db);
        // A 1 kHz sine on both channels reads its peak level in LUFS (0 dBFS reads 0 LUFS).
        let l = r.loudness_lufs.unwrap();
        assert!((l + 6.0).abs() < 0.5, "{l}");
        assert_eq!(r.dominant_bands.first(), Some(&"mid"));
        assert!(r.momentary_max_lufs.is_some());
    }

    #[test]
    fn true_peak_catches_inter_sample_overs() {
        // fs/4 at 45 degrees: samples at ±0.707 of a full-scale wave.
        let n = 4800;
        let v: Vec<f32> = (0..n)
            .map(|i| (std::f32::consts::FRAC_PI_2 * i as f32 + std::f32::consts::FRAC_PI_4).sin())
            .collect();
        let a = Stereo {
            sample_rate: 48_000,
            left: v.clone(),
            right: v,
        };
        let r = analyse("isp", &a).unwrap();
        assert!(r.peak_db < -2.9);
        assert!(r.true_peak_db > -0.6, "{}", r.true_peak_db);
    }

    #[test]
    fn the_envelope_follows_a_level_change() {
        let mut a = sine(1000.0, 0.1, 4.0);
        let loud = sine(1000.0, 0.8, 4.0);
        a.left.extend(&loud.left);
        a.right.extend(&loud.right);
        let e = short_term_envelope(&a);
        assert_eq!(e.len(), 6, "{e:?}");
        let (first, last) = (e[0].unwrap(), e[5].unwrap());
        assert!(last - first > 15.0, "{e:?}");
    }

    #[test]
    fn silence_has_no_loudness() {
        let r = analyse("quiet", &sine(100.0, 0.0, 0.5)).unwrap();
        assert_eq!(r.loudness_lufs, None);
        assert_eq!(r.loudness_range_lu, None);
    }
}
