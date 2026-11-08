//! WAV files (and reading FLAC).

use crate::Stereo;
use std::path::Path;

/// Writes 32-bit float stereo WAV.
pub fn write(path: &Path, audio: &Stereo) -> Result<(), hound::Error> {
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: audio.sample_rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut w = hound::WavWriter::create(path, spec)?;
    for (l, r) in audio.left.iter().zip(&audio.right) {
        w.write_sample(*l)?;
        w.write_sample(*r)?;
    }
    w.finalize()
}

/// Reads a WAV (or, by its extension, FLAC) file as stereo float (mono is duplicated).
pub fn read(path: &Path) -> Result<Stereo, hound::Error> {
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("flac"))
    {
        let b = studio_synths::sampler::load_flac(path)
            .map_err(|e| hound::Error::IoError(std::io::Error::other(e)))?;
        return Ok(Stereo {
            sample_rate: b.rate as u32,
            right: if b.right.is_empty() {
                b.left.clone()
            } else {
                b.right
            },
            left: b.left,
        });
    }
    let mut r = hound::WavReader::open(path)?;
    let spec = r.spec();
    let samples: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => r.samples::<f32>().collect::<Result<_, _>>()?,
        hound::SampleFormat::Int => {
            let scale = 1.0 / (1u64 << (spec.bits_per_sample - 1)) as f32;
            r.samples::<i32>()
                .map(|s| s.map(|s| s as f32 * scale))
                .collect::<Result<_, _>>()?
        }
    };
    let ch = spec.channels.max(1) as usize;
    let frames = samples.len() / ch;
    let mut out = Stereo {
        sample_rate: spec.sample_rate,
        left: Vec::with_capacity(frames),
        right: Vec::with_capacity(frames),
    };
    for f in samples.chunks(ch) {
        out.left.push(f[0]);
        out.right.push(*f.get(1).unwrap_or(&f[0]));
    }
    Ok(out)
}
