//! `nervess convert`: audio files between WAV and FLAC, bit depths and sample rates (a
//! windowed-sinc resampler), with gain, peak normalisation and fold to mono.

use anyhow::{bail, Context, Result};
use std::path::Path;
use studio_engine::Stereo;

/// Half the taps of the resampling kernel (each side of the centre), in input samples at the
/// lower of the two rates.
const HALF: usize = 32;
/// Kernel table resolution: phases per sample.
const PHASES: usize = 512;

/// A Blackman-windowed sinc low pass, tabulated for `0..=HALF` samples from the centre.
fn kernel() -> Vec<f32> {
    let n = HALF * PHASES;
    (0..=n)
        .map(|i| {
            let x = i as f64 / PHASES as f64; // distance in samples
            let sinc = if x == 0.0 {
                1.0
            } else {
                let px = std::f64::consts::PI * x;
                px.sin() / px
            };
            // Blackman over -HALF..HALF.
            let t = 0.5 + 0.5 * x / HALF as f64; // 0.5..1 over the right half
            let w = 0.42 - 0.5 * (2.0 * std::f64::consts::PI * t).cos()
                + 0.08 * (4.0 * std::f64::consts::PI * t).cos();
            (sinc * w) as f32
        })
        .collect()
}

fn tap(table: &[f32], x: f64) -> f32 {
    let x = x.abs() * PHASES as f64;
    let i = x as usize;
    if i + 1 >= table.len() {
        return 0.0;
    }
    let f = (x - i as f64) as f32;
    table[i] + (table[i + 1] - table[i]) * f
}

/// Resamples one channel from `from` Hz to `to` Hz.
pub fn resample_channel(x: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || x.is_empty() {
        return x.to_vec();
    }
    let table = kernel();
    let ratio = to as f64 / from as f64;
    // Cut off just below the lower Nyquist; scale the kernel to the lower rate.
    let cutoff = ratio.min(1.0) * 0.97;
    let reach = HALF as f64 / cutoff;
    let n_out = ((x.len() as f64) * ratio).round() as usize;
    (0..n_out)
        .map(|j| {
            let centre = j as f64 / ratio;
            let lo = (centre - reach).ceil().max(0.0) as usize;
            let hi = ((centre + reach).floor() as usize).min(x.len() - 1);
            let mut acc = 0f64;
            for (i, &s) in x.iter().enumerate().take(hi + 1).skip(lo) {
                acc += s as f64 * tap(&table, (i as f64 - centre) * cutoff) as f64;
            }
            (acc * cutoff) as f32
        })
        .collect()
}

pub fn resample(a: &Stereo, to: u32) -> Stereo {
    Stereo {
        sample_rate: to,
        left: resample_channel(&a.left, a.sample_rate, to),
        right: resample_channel(&a.right, a.sample_rate, to),
    }
}

/// Cuts the silence (below `threshold_db` on both channels) from the start and the end, with
/// 5 ms fades at the new edges so the cuts do not click. Returns the frames cut at each end.
pub fn trim(a: &mut Stereo, threshold_db: f32) -> (usize, usize) {
    let t = 10f32.powf(threshold_db / 20.0);
    let loud = |i: usize| a.left[i].abs() > t || a.right[i].abs() > t;
    let n = a.len();
    let Some(first) = (0..n).find(|&i| loud(i)) else {
        return (0, 0);
    };
    let last = (0..n).rev().find(|&i| loud(i)).unwrap_or(first);
    // Keep a hair before the first sound and a short tail after the last.
    let pad = (a.sample_rate as usize) / 200;
    let start = first.saturating_sub(pad);
    let end = (last + 1 + pad * 4).min(n);
    a.left = a.left[start..end].to_vec();
    a.right = a.right[start..end].to_vec();
    let fade = pad.min(a.len() / 2);
    let len = a.len();
    for i in 0..fade {
        let g = i as f32 / fade as f32;
        for ch in [&mut a.left, &mut a.right] {
            ch[i] *= g;
            ch[len - 1 - i] *= g;
        }
    }
    (start, n - end)
}

pub struct Options {
    pub rate: Option<u32>,
    pub bits: Option<String>,
    pub gain_db: f32,
    pub normalize_db: Option<f32>,
    pub mono: bool,
    /// Trim silence below this level (dBFS) from both ends.
    pub trim_db: Option<f32>,
}

pub fn convert(input: &Path, output: &Path, opts: &Options) -> Result<crate::render::Rendered> {
    if input == output {
        bail!("write to another file than the input");
    }
    let mut audio = crate::analyse::read_audio(input)?;
    if let Some(r) = opts.rate {
        if !(8_000..=192_000).contains(&r) {
            bail!("sample rate must be 8000 to 192000");
        }
        audio = resample(&audio, r);
    }
    if let Some(db) = opts.trim_db {
        trim(&mut audio, db);
        if audio.is_empty() {
            bail!("{}: nothing above {db} dBFS to keep", input.display());
        }
    }
    if opts.mono {
        for (l, r) in audio.left.iter_mut().zip(audio.right.iter_mut()) {
            let m = (*l + *r) * 0.5;
            *l = m;
            *r = m;
        }
    }
    let format = match output.extension().and_then(|e| e.to_str()) {
        Some(e) => crate::render::Format::parse(e)?,
        None => bail!("give the output an extension: .wav or .flac"),
    };
    let gain = 10f32.powf(opts.gain_db / 20.0);
    crate::render::write_audio(
        output,
        audio,
        gain,
        format,
        opts.bits.as_deref(),
        opts.normalize_db,
    )
    .with_context(|| format!("converting {}", input.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(hz: f32, sr: u32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| (std::f32::consts::TAU * hz * i as f32 / sr as f32).sin() * 0.5)
            .collect()
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    #[test]
    fn a_tone_keeps_its_level_and_pitch_across_rates() {
        let x = sine(1000.0, 48_000, 4800);
        let y = resample_channel(&x, 48_000, 44_100);
        assert_eq!(y.len(), 4410);
        let mid = &y[500..3900];
        assert!((rms(mid) - rms(&x[500..4300])).abs() < 0.01, "{}", rms(mid));
        // Compare to the ideal 1 kHz sine at 44.1 kHz.
        let ideal = sine(1000.0, 44_100, 4410);
        let err: f32 = (500..3900)
            .map(|i| (y[i] - ideal[i]).abs())
            .fold(0.0, f32::max);
        assert!(err < 0.01, "max error {err}");
        let up = resample_channel(&x, 48_000, 96_000);
        assert_eq!(up.len(), 9600);
    }

    #[test]
    fn trim_cuts_silence_at_both_ends() {
        let mut v = vec![0.0f32; 48_000];
        v.extend(sine(440.0, 48_000, 4800));
        v.extend(vec![0.0; 48_000]);
        let mut a = Stereo {
            sample_rate: 48_000,
            left: v.clone(),
            right: v,
        };
        let (head, tail) = trim(&mut a, -60.0);
        assert!(head > 47_000 && tail > 47_000, "{head} {tail}");
        assert!(a.len() < 6_000 && a.len() >= 4_800, "{}", a.len());
        assert_eq!(a.left[0], 0.0, "faded in");
    }

    #[test]
    fn content_above_the_new_nyquist_is_removed() {
        // 20 kHz at 48k into 32k (Nyquist 16k): filtered out.
        let x = sine(20_000.0, 48_000, 4800);
        let y = resample_channel(&x, 48_000, 32_000);
        assert!(rms(&y[200..3000]) < 0.01, "{}", rms(&y[200..3000]));
    }
}
