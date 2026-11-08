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

/// True for FLAC data (its `fLaC` marker).
fn is_flac(bytes: &[u8]) -> bool {
    bytes.starts_with(b"fLaC")
}

/// Reads a WAV or FLAC header and length without decoding the samples.
pub fn probe(bytes: &[u8]) -> std::result::Result<(u32, u16, u16, f64), String> {
    if is_flac(bytes) {
        let r = claxon::FlacReader::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
        return flac_info(&r.streaminfo());
    }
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

/// Stores a WAV (or FLAC) file's bytes in `<data>/samples/<name>-<hash>.wav` (`.flac`), kept
/// if already there.
pub fn import(data_dir: &Path, name: &str, bytes: &[u8]) -> Result<SampleInfo> {
    let invalid = |reason: String| Error::Invalid {
        path: PathBuf::from(name),
        reason,
    };
    if bytes.len() > MAX_BYTES {
        return Err(invalid(format!("larger than {} MB", MAX_BYTES >> 20)));
    }
    let (sample_rate, channels, bits_per_sample, seconds) =
        probe(bytes).map_err(|e| invalid(format!("not a WAV or FLAC file we can read ({e})")))?;
    let stem = Path::new(name)
        .file_stem()
        .map(|s| crate::project::file_stem(&s.to_string_lossy()))
        .unwrap_or_else(|| "sample".into());
    let path = data_dir.join("samples").join(format!(
        "{stem}-{:016x}.{}",
        fnv1a(bytes),
        if is_flac(bytes) { "flac" } else { "wav" }
    ));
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

/// Imports a WAV or FLAC file from disk (copied, so the project keeps working if the original moves).
/// A sample already in `<data>/samples` is used where it is.
pub fn import_file(data_dir: &Path, path: &Path) -> Result<SampleInfo> {
    let bytes = std::fs::read(path).map_err(io_err(path))?;
    let stored = data_dir.join("samples");
    if path.parent().is_some_and(|d| d == stored) {
        let (sample_rate, channels, bits_per_sample, seconds) =
            probe(&bytes).map_err(|reason| Error::Invalid {
                path: path.to_path_buf(),
                reason: format!("not a WAV or FLAC file we can read ({reason})"),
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

/// Reads a WAV or FLAC file and summarises it into about `per_second` buckets per second (fewer for a
/// sample so long it would exceed [`MAX_PEAK_BUCKETS`]). Streams the samples: nothing but the
/// peaks is kept in memory.
pub fn peaks(path: &Path, per_second: u32) -> Result<Peaks> {
    Ok(peak_levels(path, &[per_second])?.remove(0))
}

/// [`peaks`] at several resolutions from one read of the file (a waveform's zoom levels): the
/// decoding, not the bucketing, is what costs. One [`Peaks`] per entry of `levels`, in order.
pub fn peak_levels(path: &Path, levels: &[u32]) -> Result<Vec<Peaks>> {
    let invalid = |reason: String| Error::Invalid {
        path: path.to_path_buf(),
        reason,
    };
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("flac"))
    {
        // FLAC decodes once per level (the one-read sharing is WAV's).
        return levels.iter().map(|&l| flac_peaks(path, l)).collect();
    }
    let file = std::fs::File::open(path).map_err(io_err(path))?;
    let r = hound::WavReader::new(std::io::BufReader::new(file))
        .map_err(|e| invalid(format!("not a WAV file we can read ({e})")))?;
    let spec = r.spec();
    if spec.sample_rate == 0 || spec.channels == 0 {
        return Err(invalid("no audio".into()));
    }
    let frames = r.duration() as u64;
    let mut outs: Vec<Peaks> = levels
        .iter()
        .map(|&per_second| {
            let mut fpb = (spec.sample_rate / per_second.clamp(1, spec.sample_rate)).max(1) as u64;
            fpb = fpb.max(frames.div_ceil(MAX_PEAK_BUCKETS as u64));
            let buckets = frames.div_ceil(fpb) as usize;
            Peaks {
                seconds: frames as f64 / spec.sample_rate as f64,
                sample_rate: spec.sample_rate,
                channels: spec.channels,
                frames,
                frames_per_bucket: fpb as u32,
                min: vec![0.0; buckets],
                max: vec![0.0; buckets],
            }
        })
        .collect();
    let per_bucket: Vec<u64> = outs
        .iter()
        .map(|o| o.frames_per_bucket as u64 * spec.channels as u64)
        .collect();
    let mut put = |i: u64, v: f32| {
        for (o, &n) in outs.iter_mut().zip(&per_bucket) {
            let b = (i / n) as usize;
            if b < o.min.len() {
                o.min[b] = o.min[b].min(v);
                o.max[b] = o.max[b].max(v);
            }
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
    for o in &mut outs {
        o.min.iter_mut().for_each(round);
        o.max.iter_mut().for_each(round);
    }
    Ok(outs)
}

/// Magic at the start of [`Peaks::to_bytes`].
pub const PEAKS_MAGIC: &[u8; 4] = b"NPK1";

impl Peaks {
    /// The peaks as compact bytes for the browser (`GET /api/samples/peaks?format=bin`), a
    /// fraction of their JSON and read without parsing, all little-endian:
    /// `"NPK1"`, u32 sample_rate, u32 channels, u32 frames_per_bucket, u32 buckets,
    /// u32 reserved (0), f64 frames, then `buckets` i16 minima and `buckets` i16 maxima
    /// (value × 32767). 32 bytes of header keep the i16 arrays aligned.
    pub fn to_bytes(&self) -> Vec<u8> {
        let n = self.min.len();
        let mut out = Vec::with_capacity(32 + n * 4);
        out.extend_from_slice(PEAKS_MAGIC);
        for v in [
            self.sample_rate,
            self.channels as u32,
            self.frames_per_bucket,
            n as u32,
            0,
        ] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(&(self.frames as f64).to_le_bytes());
        let q = |v: f32| ((v.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes();
        for &v in &self.min {
            out.extend_from_slice(&q(v));
        }
        for &v in &self.max {
            out.extend_from_slice(&q(v));
        }
        out
    }
}

fn flac_peaks(path: &Path, per_second: u32) -> Result<Peaks> {
    let invalid = |reason: String| Error::Invalid {
        path: path.to_path_buf(),
        reason,
    };
    std::fs::metadata(path).map_err(io_err(path))?;
    let mut r = claxon::FlacReader::open(path)
        .map_err(|e| invalid(format!("not a FLAC file we can read ({e})")))?;
    let info = r.streaminfo();
    if info.sample_rate == 0 || info.channels == 0 {
        return Err(invalid("no audio".into()));
    }
    let frames = info.samples.unwrap_or(0);
    let mut fpb = (info.sample_rate / per_second.clamp(1, info.sample_rate)).max(1) as u64;
    fpb = fpb.max(frames.div_ceil(MAX_PEAK_BUCKETS as u64));
    let buckets = frames.div_ceil(fpb) as usize;
    let mut out = Peaks {
        seconds: frames as f64 / info.sample_rate as f64,
        sample_rate: info.sample_rate,
        channels: info.channels as u16,
        frames,
        frames_per_bucket: fpb as u32,
        min: vec![0.0; buckets],
        max: vec![0.0; buckets],
    };
    let per_bucket = fpb * info.channels as u64;
    let scale = 1.0 / (1u64 << (info.bits_per_sample.clamp(1, 32) - 1)) as f32;
    for (i, s) in r.samples().enumerate() {
        let v = s.map_err(|e| invalid(e.to_string()))? as f32 * scale;
        let b = (i as u64 / per_bucket) as usize;
        if b < buckets {
            out.min[b] = out.min[b].min(v);
            out.max[b] = out.max[b].max(v);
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

/// Every sample in `<data>/samples`, by name; files that are not readable WAVs or FLACs are
/// skipped.
/// Reads headers only.
pub fn list(data_dir: &Path) -> Vec<SampleEntry> {
    let Ok(dir) = std::fs::read_dir(data_dir.join("samples")) else {
        return Vec::new();
    };
    let mut out: Vec<SampleEntry> = dir
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| is_audio_path(p))
        .filter_map(|path| {
            let (sample_rate, channels, bits_per_sample, seconds) = probe_file(&path).ok()?;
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
                    seconds,
                    sample_rate,
                    channels,
                    bits_per_sample,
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

fn flac_info(
    i: &claxon::metadata::StreamInfo,
) -> std::result::Result<(u32, u16, u16, f64), String> {
    if i.sample_rate == 0 || i.channels == 0 {
        return Err("no audio".into());
    }
    let seconds = i.samples.unwrap_or(0) as f64 / i.sample_rate as f64;
    Ok((
        i.sample_rate,
        i.channels as u16,
        i.bits_per_sample as u16,
        seconds,
    ))
}

/// A file's header as (rate, channels, bits, seconds): WAV or FLAC, by its first bytes.
pub fn probe_file(path: &Path) -> std::result::Result<(u32, u16, u16, f64), String> {
    let mut head = [0u8; 4];
    {
        use std::io::Read;
        let mut f = std::fs::File::open(path).map_err(|e| e.to_string())?;
        f.read_exact(&mut head).map_err(|e| e.to_string())?;
    }
    if is_flac(&head) {
        let r = claxon::FlacReader::open(path).map_err(|e| e.to_string())?;
        return flac_info(&r.streaminfo());
    }
    let r = hound::WavReader::open(path).map_err(|e| e.to_string())?;
    let spec = r.spec();
    if spec.sample_rate == 0 || spec.channels == 0 {
        return Err("no audio".into());
    }
    Ok((
        spec.sample_rate,
        spec.channels,
        spec.bits_per_sample,
        r.duration() as f64 / spec.sample_rate as f64,
    ))
}

/// True for the extensions stored samples have: `.wav` and `.flac`.
pub fn is_audio_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("wav") || e.eq_ignore_ascii_case("flac"))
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
    fn imports_lists_and_summarises_flac() {
        let dir = std::env::temp_dir().join(format!("studio-sample-flac-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let audio = studio_engine::Stereo {
            sample_rate: 48_000,
            left: vec![0.5; 24_000],
            right: vec![-0.25; 24_000],
        };
        let bytes = studio_engine::flac::encode(&audio, 16);
        let info = import(&dir, "Pad.flac", &bytes).unwrap();
        assert!(info.path.extension().is_some_and(|e| e == "flac"));
        assert!((info.seconds - 0.5).abs() < 1e-9);
        assert_eq!(
            (info.sample_rate, info.channels, info.bits_per_sample),
            (48_000, 2, 16)
        );
        let l = list(&dir);
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].name, "Pad");
        let p = peaks(&info.path, 100).unwrap();
        assert_eq!((p.frames, p.min.len()), (24_000, 50));
        assert!(
            p.max.iter().all(|&v| (v - 0.5).abs() < 2e-3),
            "{:?}",
            &p.max[..3]
        );
        assert!(p.min.iter().all(|&v| (v + 0.25).abs() < 2e-3));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn levels_from_one_read_match_each_level_alone() {
        let dir = std::env::temp_dir().join(format!("studio-peak-levels-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let info = import(&dir, "ramp.wav", &wav(30_000)).unwrap();
        let both = peak_levels(&info.path, &[100, 1000]).unwrap();
        assert_eq!(both[0], peaks(&info.path, 100).unwrap());
        assert_eq!(both[1], peaks(&info.path, 1000).unwrap());
        assert_eq!(both[1].frames_per_bucket, 44);
    }

    #[test]
    fn peaks_as_bytes_are_a_header_then_i16_minima_and_maxima() {
        let p = Peaks {
            seconds: 0.5,
            sample_rate: 48_000,
            channels: 2,
            frames: 24_000,
            frames_per_bucket: 480,
            min: vec![-1.0, -0.5, 0.0],
            max: vec![1.0, 0.5, 0.25],
        };
        let b = p.to_bytes();
        assert_eq!(&b[..4], PEAKS_MAGIC);
        assert_eq!(b.len(), 32 + 3 * 4);
        let u32_at = |i: usize| u32::from_le_bytes(b[i..i + 4].try_into().unwrap());
        assert_eq!(
            (u32_at(4), u32_at(8), u32_at(12), u32_at(16)),
            (48_000, 2, 480, 3)
        );
        assert_eq!(f64::from_le_bytes(b[24..32].try_into().unwrap()), 24_000.0);
        let i16_at = |i: usize| i16::from_le_bytes(b[i..i + 2].try_into().unwrap());
        assert_eq!((i16_at(32), i16_at(34), i16_at(36)), (-32767, -16384, 0));
        assert_eq!((i16_at(38), i16_at(40), i16_at(42)), (32767, 16384, 8192));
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
