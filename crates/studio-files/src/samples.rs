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
/// A sample already in `<data>/samples` is used where it is.
pub fn import_file(data_dir: &Path, path: &Path) -> Result<SampleInfo> {
    let bytes = std::fs::read(path).map_err(io_err(path))?;
    let stored = data_dir.join("samples");
    if path.parent().is_some_and(|d| d == stored) {
        let (sample_rate, channels, bits_per_sample, seconds) =
            probe(&bytes).map_err(|reason| Error::Invalid {
                path: path.to_path_buf(),
                reason: format!("not a WAV file we can read ({reason})"),
            })?;
        return Ok(SampleInfo {
            path: path.to_path_buf(),
            seconds,
            sample_rate,
            channels,
            bits_per_sample,
        });
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    import(data_dir, &name, &bytes)
}

/// Most peak buckets one sample is summarised into, whatever its length.
pub const MAX_PEAK_BUCKETS: usize = 200_000;

/// A sample's waveform overview: the lowest and highest value of any channel in each bucket of
/// `frames_per_bucket` frames (the last bucket may be shorter), values in -1..1 rounded to 1e-3.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Peaks {
    pub seconds: f64,
    pub sample_rate: u32,
    pub channels: u16,
    pub frames: u64,
    pub frames_per_bucket: u32,
    pub min: Vec<f32>,
    pub max: Vec<f32>,
}

/// Reads a WAV file and summarises it into about `per_second` buckets per second (fewer for a
/// sample so long it would exceed [`MAX_PEAK_BUCKETS`]). Streams the samples: nothing but the
/// peaks is kept in memory.
pub fn peaks(path: &Path, per_second: u32) -> Result<Peaks> {
    let invalid = |reason: String| Error::Invalid {
        path: path.to_path_buf(),
        reason,
    };
    let file = std::fs::File::open(path).map_err(io_err(path))?;
    let r = hound::WavReader::new(std::io::BufReader::new(file))
        .map_err(|e| invalid(format!("not a WAV file we can read ({e})")))?;
    let spec = r.spec();
    if spec.sample_rate == 0 || spec.channels == 0 {
        return Err(invalid("no audio".into()));
    }
    let frames = r.duration() as u64;
    let mut fpb = (spec.sample_rate / per_second.clamp(1, spec.sample_rate)).max(1) as u64;
    fpb = fpb.max(frames.div_ceil(MAX_PEAK_BUCKETS as u64));
    let buckets = frames.div_ceil(fpb) as usize;
    let mut out = Peaks {
        seconds: frames as f64 / spec.sample_rate as f64,
        sample_rate: spec.sample_rate,
        channels: spec.channels,
        frames,
        frames_per_bucket: fpb as u32,
        min: vec![0.0; buckets],
        max: vec![0.0; buckets],
    };
    let per_bucket = fpb * spec.channels as u64;
    let mut put = |i: u64, v: f32| {
        let b = (i / per_bucket) as usize;
        if b < buckets {
            out.min[b] = out.min[b].min(v);
            out.max[b] = out.max[b].max(v);
        }
    };
    let bad = |e: hound::Error| invalid(e.to_string());
    match spec.sample_format {
        hound::SampleFormat::Float => {
            for (i, s) in r.into_samples::<f32>().enumerate() {
                put(i as u64, s.map_err(bad)?);
            }
        }
        hound::SampleFormat::Int => {
            let scale = 1.0 / (1u64 << (spec.bits_per_sample.clamp(1, 32) - 1)) as f32;
            for (i, s) in r.into_samples::<i32>().enumerate() {
                put(i as u64, s.map_err(bad)? as f32 * scale);
            }
        }
    }
    let round = |v: &mut f32| *v = (v.clamp(-1.0, 1.0) * 1000.0).round() / 1000.0;
    out.min.iter_mut().for_each(round);
    out.max.iter_mut().for_each(round);
    Ok(out)
}

/// A stored sample as the browser lists it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SampleEntry {
    /// The name it was imported under (the file name without its content hash).
    pub name: String,
    #[serde(flatten)]
    pub info: SampleInfo,
}

/// Every sample in `<data>/samples`, by name; files that are not readable WAVs are skipped.
/// Reads headers only.
pub fn list(data_dir: &Path) -> Vec<SampleEntry> {
    let Ok(dir) = std::fs::read_dir(data_dir.join("samples")) else {
        return Vec::new();
    };
    let mut out: Vec<SampleEntry> = dir
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("wav")))
        .filter_map(|path| {
            let r = hound::WavReader::open(&path).ok()?;
            let spec = r.spec();
            if spec.sample_rate == 0 || spec.channels == 0 {
                return None;
            }
            let stem = path.file_stem()?.to_string_lossy().into_owned();
            // `<name>-<16 hex digits>` as `import` names them; anything else keeps its stem.
            let name = match stem.rsplit_once('-') {
                Some((n, h)) if h.len() == 16 && h.chars().all(|c| c.is_ascii_hexdigit()) => {
                    n.to_string()
                }
                _ => stem,
            };
            Some(SampleEntry {
                name,
                info: SampleInfo {
                    seconds: r.duration() as f64 / spec.sample_rate as f64,
                    sample_rate: spec.sample_rate,
                    channels: spec.channels,
                    bits_per_sample: spec.bits_per_sample,
                    path,
                },
            })
        })
        .collect();
    out.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then(a.info.path.cmp(&b.info.path))
    });
    out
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
    fn peaks_cover_the_sample_in_buckets() {
        let dir = std::env::temp_dir().join(format!("studio-peaks-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // 22 050 frames of a ramp from -5000 to 4900 (period 100) at 44.1 kHz: 0.5 s.
        let info = import(&dir, "ramp.wav", &wav(22_050)).unwrap();
        let p = peaks(&info.path, 100).unwrap();
        assert_eq!((p.sample_rate, p.channels, p.frames), (44_100, 1, 22_050));
        assert_eq!(p.frames_per_bucket, 441);
        assert_eq!(p.min.len(), 50);
        let lo = -5000.0 / 32768.0_f32;
        let hi = 4900.0 / 32768.0_f32;
        assert!(
            p.min.iter().all(|&v| (v - lo).abs() < 1e-3),
            "{:?}",
            &p.min[..4]
        );
        assert!(p.max.iter().all(|&v| (v - hi).abs() < 1e-3));
        assert!((p.seconds - 0.5).abs() < 1e-9);
        assert!(matches!(
            peaks(&dir.join("nope.wav"), 100),
            Err(Error::Io { .. })
        ));
    }

    #[test]
    fn lists_stored_samples_by_name() {
        let dir = std::env::temp_dir().join(format!("studio-sample-list-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(list(&dir).is_empty(), "no samples folder yet");
        import(&dir, "snare.wav", &wav(4_410)).unwrap();
        import(&dir, "Kick.wav", &wav(44_100)).unwrap();
        std::fs::write(dir.join("samples").join("broken.wav"), b"nope").unwrap();
        let l = list(&dir);
        assert_eq!(
            l.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
            ["Kick", "snare"]
        );
        assert!((l[0].info.seconds - 1.0).abs() < 1e-9);
        let _ = std::fs::remove_dir_all(&dir);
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
