//! Audio samples brought into the studio: WAV files copied into `<data>/samples`, named by their
//! content so importing the same file twice reuses it. Audio clips refer to them by path.

use crate::{io_err, write_atomic, Error, Result};
use serde::Serialize;
use std::path::{Path, PathBuf};

/// The largest sample accepted (about ten minutes of 32-bit stereo at 96 kHz).
pub const MAX_BYTES: usize = 512 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SampleInfo {
    /// Where the sample is stored: the `source` for an audio clip.
    pub path: PathBuf,
    pub seconds: f64,
    pub sample_rate: u32,
    pub channels: u16,
    pub bits_per_sample: u16,
}

/// Reads a WAV header and length without decoding the samples.
pub fn probe(bytes: &[u8]) -> std::result::Result<(u32, u16, u16, f64), String> {
    let r = hound::WavReader::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let spec = r.spec();
    if spec.sample_rate == 0 || spec.channels == 0 {
        return Err("no audio".into());
    }
    let seconds = r.duration() as f64 / spec.sample_rate as f64;
    Ok((
        spec.sample_rate,
        spec.channels,
        spec.bits_per_sample,
        seconds,
    ))
}

/// Stores a WAV file's bytes in `<data>/samples/<name>-<hash>.wav` (kept if already there).
pub fn import(data_dir: &Path, name: &str, bytes: &[u8]) -> Result<SampleInfo> {
    let invalid = |reason: String| Error::Invalid {
        path: PathBuf::from(name),
        reason,
    };
    if bytes.len() > MAX_BYTES {
        return Err(invalid(format!("larger than {} MB", MAX_BYTES >> 20)));
    }
    let (sample_rate, channels, bits_per_sample, seconds) =
        probe(bytes).map_err(|e| invalid(format!("not a WAV file we can read ({e})")))?;
    let stem = Path::new(name)
        .file_stem()
        .map(|s| crate::project::file_stem(&s.to_string_lossy()))
        .unwrap_or_else(|| "sample".into());
    let path = data_dir
        .join("samples")
        .join(format!("{stem}-{:016x}.wav", fnv1a(bytes)));
    if !path.is_file() {
        write_atomic(&path, bytes)?;
    }
    Ok(SampleInfo {
        path,
        seconds,
        sample_rate,
        channels,
        bits_per_sample,
    })
}

/// Imports a WAV file from disk (copied, so the project keeps working if the original moves).
pub fn import_file(data_dir: &Path, path: &Path) -> Result<SampleInfo> {
    let bytes = std::fs::read(path).map_err(io_err(path))?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    import(data_dir, &name, &bytes)
}

/// 64-bit FNV-1a: a stable content hash for file names (not for security).
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav(frames: usize) -> Vec<u8> {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 44_100,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut buf = std::io::Cursor::new(Vec::new());
        let mut w = hound::WavWriter::new(&mut buf, spec).unwrap();
        for i in 0..frames {
            w.write_sample(((i % 100) as i16 - 50) * 100).unwrap();
        }
        w.finalize().unwrap();
        buf.into_inner()
    }

    #[test]
    fn stores_once_by_content_and_reports_the_length() {
        let dir = std::env::temp_dir().join(format!("studio-samples-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let bytes = wav(22_050);
        let a = import(&dir, "Kick 01.wav", &bytes).unwrap();
        assert!((a.seconds - 0.5).abs() < 1e-9);
        assert_eq!((a.sample_rate, a.channels), (44_100, 1));
        assert!(a.path.starts_with(dir.join("samples")));
        assert!(a
            .path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("Kick 01-"));
        let b = import(&dir, "Kick 01.wav", &bytes).unwrap();
        assert_eq!(a.path, b.path);
        assert_ne!(import(&dir, "Kick 01.wav", &wav(100)).unwrap().path, a.path);
        assert!(import(&dir, "x.wav", b"RIFF nope").is_err());
    }
}
