//! Export: the mix, stems and selections of a project to audio files.
//!
//! One pipeline for every caller (the UI's Export dialog, the MCP tools, the command line):
//! render offline at the render rate → mix down to mono if asked → convert the sample rate
//! ([`resample`]) → level to a peak or to a loudness target under a true-peak ceiling
//! ([`level`]) → measure ([`report`]) → dither to the bit depth ([`dither`]) → encode with tags
//! and cover art ([`wav`], [`flac`]). Progress is reported throughout and a render can be
//! cancelled between blocks.
//!
//! A stem is the track soloed (the engine's solo: a group plays everything in it, a track keeps
//! its groups open, return buses are solo-safe), through its effects and, unless
//! `master_fx: false`, the master chain.

pub mod dither;
pub mod flac;
pub mod id3;
pub mod level;
pub mod lossy;
pub mod metadata;
pub mod presets;
pub mod report;
pub mod resample;
pub mod wav;

pub use dither::Dither;
pub use level::Normalize;
pub use metadata::{Metadata, Tags};
pub use report::LoudnessReport;

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use studio_core::{Beats, Id, Project};
use studio_engine::{Stereo, Syncer};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Invalid(String),
    // Not named `source`, so the OS error is not also reported as the chain's source.
    #[error("{path}: {io}")]
    Io { path: PathBuf, io: std::io::Error },
    #[error("export cancelled")]
    Cancelled,
}

pub type Result<T> = std::result::Result<T, Error>;

fn invalid(s: impl Into<String>) -> Error {
    Error::Invalid(s.into())
}

/// What part of the arrangement to export.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Range {
    /// From the start to the end of the last clip.
    #[default]
    Song,
    /// The transport's loop region.
    Loop,
    /// A span of beats (a selection in the playlist).
    #[serde(alias = "beats")]
    Selection { from_beats: Beats, to_beats: Beats },
    /// The section a marker starts: to the next marker, or the end of the song.
    Marker { id: Id },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    #[default]
    Wav,
    Flac,
    Mp3,
    /// Ogg Vorbis.
    Ogg,
    /// Ogg Opus (always 48 kHz).
    Opus,
}

impl Format {
    pub fn ext(self) -> &'static str {
        match self {
            Self::Wav => "wav",
            Self::Flac => "flac",
            Self::Mp3 => "mp3",
            Self::Ogg => "ogg",
            Self::Opus => "opus",
        }
    }

    pub fn lossy(self) -> bool {
        matches!(self, Self::Mp3 | Self::Ogg | Self::Opus)
    }

    /// The bit rates offered (lossy formats) and the default.
    pub fn bitrates_kbps(self) -> (&'static [u32], u32) {
        match self {
            Self::Mp3 => (lossy::MP3_KBPS, lossy::MP3_DEFAULT_KBPS),
            Self::Ogg => (lossy::VORBIS_KBPS, lossy::VORBIS_DEFAULT_KBPS),
            Self::Opus => (lossy::OPUS_KBPS, lossy::OPUS_DEFAULT_KBPS),
            Self::Wav | Self::Flac => (&[], 0),
        }
    }

    /// The format a file name asks for, by its extension.
    pub fn from_path(p: &Path) -> Option<Self> {
        match p.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "wav" | "wave" => Some(Self::Wav),
            "flac" => Some(Self::Flac),
            "mp3" => Some(Self::Mp3),
            "ogg" | "oga" => Some(Self::Ogg),
            "opus" => Some(Self::Opus),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum BitDepth {
    #[serde(rename = "16")]
    Int16,
    #[default]
    #[serde(rename = "24")]
    Int24,
    /// 32-bit float (WAV only; FLAC writes 24).
    #[serde(rename = "32f")]
    Float32,
}

impl BitDepth {
    pub fn bits(self) -> u32 {
        match self {
            Self::Int16 => 16,
            Self::Int24 => 24,
            Self::Float32 => 32,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Channels {
    Mono,
    #[default]
    Stereo,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExportOptions {
    pub range: Range,
    pub format: Format,
    pub bit_depth: BitDepth,
    /// The file's sample rate (8000 to 192000).
    pub sample_rate: u32,
    /// The rate the project renders at before conversion (default: the file's rate). Synths
    /// sound as they do in the studio when this is the studio's rate.
    pub render_rate: Option<u32>,
    /// MP3, Ogg Vorbis and Opus: the bit rate (default 320, 192 and 160 kbps).
    pub bitrate_kbps: Option<u32>,
    /// When reducing to 16 or 24 bits.
    pub dither: Dither,
    pub normalize: Normalize,
    /// Seconds rendered after the range for reverb and release tails (0 to 60).
    pub tail_seconds: f64,
    /// Fold the tail back onto the start, so the file is exactly the range long and loops
    /// seamlessly (the start then hears the end's reverb, as it does when the loop repeats).
    pub wrap_tail: bool,
    pub channels: Channels,
    pub metadata: Metadata,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            range: Range::Song,
            format: Format::Wav,
            bit_depth: BitDepth::Int24,
            sample_rate: 48_000,
            render_rate: None,
            bitrate_kbps: None,
            dither: Dither::Tpdf,
            normalize: Normalize::None,
            tail_seconds: 2.0,
            wrap_tail: false,
            channels: Channels::Stereo,
            metadata: Metadata::default(),
        }
    }
}

/// Which tracks to export one file each for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StemOptions {
    /// Track ids (any kind: instruments, audio, groups, returns). Default every unmuted track
    /// that is not inside a group, plus the returns: the stems that sum to the mix.
    pub tracks: Option<Vec<Id>>,
    /// Keep the master chain on each stem.
    pub master_fx: bool,
    /// Also write the mix, next to the stems folder.
    pub mix: bool,
    /// With normalisation: every stem takes the mix's gain, so they still sum to it (and the
    /// limiter is left off the stems). Off: each stem is levelled on its own.
    pub same_gain_as_mix: bool,
}

impl Default for StemOptions {
    fn default() -> Self {
        Self {
            tracks: None,
            master_fx: true,
            mix: false,
            same_gain_as_mix: true,
        }
    }
}

/// A format the exporter writes, as the Export dialog lists it.
#[derive(Debug, Clone, Serialize)]
pub struct FormatInfo {
    pub id: Format,
    pub name: &'static str,
    pub ext: &'static str,
    pub bit_depths: Vec<BitDepth>,
    pub lossy: bool,
    pub bitrates_kbps: Vec<u32>,
}

/// Every format this build writes.
pub fn formats() -> Vec<FormatInfo> {
    vec![
        FormatInfo {
            id: Format::Wav,
            name: "WAV",
            ext: "wav",
            bit_depths: vec![BitDepth::Int16, BitDepth::Int24, BitDepth::Float32],
            lossy: false,
            bitrates_kbps: vec![],
        },
        FormatInfo {
            id: Format::Flac,
            name: "FLAC",
            ext: "flac",
            bit_depths: vec![BitDepth::Int16, BitDepth::Int24],
            lossy: false,
            bitrates_kbps: vec![],
        },
        FormatInfo {
            id: Format::Mp3,
            name: "MP3",
            ext: "mp3",
            bit_depths: vec![],
            lossy: true,
            bitrates_kbps: lossy::MP3_KBPS.to_vec(),
        },
        FormatInfo {
            id: Format::Ogg,
            name: "Ogg Vorbis",
            ext: "ogg",
            bit_depths: vec![],
            lossy: true,
            bitrates_kbps: lossy::VORBIS_KBPS.to_vec(),
        },
        FormatInfo {
            id: Format::Opus,
            name: "Opus",
            ext: "opus",
            bit_depths: vec![],
            lossy: true,
            bitrates_kbps: lossy::OPUS_KBPS.to_vec(),
        },
    ]
}

/// One file written.
#[derive(Debug, Clone, Serialize)]
pub struct Exported {
    pub path: PathBuf,
    /// The track of a stem; `None` for the mix.
    pub track: Option<Id>,
    pub name: String,
    pub format: Format,
    pub bit_depth: BitDepth,
    pub sample_rate: u32,
    /// Lossy formats: the bit rate, kbps.
    pub bitrate_kbps: Option<u32>,
    pub channels: u16,
    pub seconds: f64,
    pub bytes: u64,
    /// The levelling gain applied, dB.
    pub gain_db: f32,
    /// The most the true-peak limiter took off, dB.
    pub limited_db: f32,
    /// A loudness target the gain could not reach without the limiter.
    pub short_of_target: bool,
    pub loudness: LoudnessReport,
}

/// Where an export is: the stage and the fraction of the whole job done (0 to 1).
#[derive(Debug, Clone, Serialize)]
pub struct Progress {
    pub stage: &'static str,
    /// The file being written (its name: the project's or the track's).
    pub file: String,
    /// Files done before this one, and the total.
    pub index: usize,
    pub count: usize,
    pub fraction: f32,
}

/// Called with progress; return `false` to cancel.
pub type ProgressFn<'a> = dyn FnMut(&Progress) -> bool + 'a;

/// The longest export, in seconds.
pub const MAX_SECONDS: f64 = studio_engine::MAX_RENDER_SECONDS;

/// Where in the arrangement `range` starts, and how long the render is (with the tail).
pub fn span(project: &Project, range: &Range, tail: f64) -> Result<(Beats, f64)> {
    let (from, to) = match *range {
        Range::Song => (0.0, project.length_beats()),
        Range::Loop => project
            .loop_region
            .ok_or_else(|| invalid("the project has no loop region"))?,
        Range::Selection {
            from_beats,
            to_beats,
        } => (from_beats, to_beats),
        Range::Marker { id } => match project.section(id) {
            Some((from, to)) => (from, to.unwrap_or_else(|| project.length_beats())),
            None => return Err(invalid(format!("no marker {id}"))),
        },
    };
    if !from.is_finite() || !to.is_finite() {
        return Err(invalid("the range must be finite"));
    }
    let from = from.max(0.0);
    if to < from || (to == from && *range != Range::Song) {
        return Err(invalid("the range must end after it starts"));
    }
    let seconds = project.beats_to_seconds(to) - project.beats_to_seconds(from)
        + if tail.is_finite() {
            tail.clamp(0.0, 60.0)
        } else {
            0.0
        };
    if seconds <= 0.0 {
        return Err(invalid("nothing to export"));
    }
    if seconds > MAX_SECONDS {
        return Err(invalid("an export is at most an hour long"));
    }
    Ok((from, seconds))
}

/// Checks options before an export starts (the range is checked by [`span`]).
pub fn check(opts: &ExportOptions) -> Result<()> {
    let rate_ok = |r: u32| (8_000..=192_000).contains(&r);
    if !rate_ok(opts.sample_rate) || !opts.render_rate.is_none_or(rate_ok) {
        return Err(invalid("sample rates must be 8000 to 192000"));
    }
    if opts.format == Format::Flac && opts.bit_depth == BitDepth::Float32 {
        return Err(invalid("FLAC is 16 or 24 bit"));
    }
    if opts.format == Format::Mp3 && !lossy::MP3_RATES.contains(&opts.sample_rate) {
        return Err(invalid(format!(
            "MP3 is written at {:?} Hz",
            lossy::MP3_RATES
        )));
    }
    let (rates, _) = opts.format.bitrates_kbps();
    if let Some(k) = opts.bitrate_kbps.filter(|_| opts.format.lossy()) {
        if !rates.contains(&k) {
            return Err(invalid(format!(
                "{} is written at {rates:?} kbps",
                opts.format.ext()
            )));
        }
    }
    Ok(())
}

/// The rate the file is written at: Opus is always 48 kHz.
pub fn file_rate(opts: &ExportOptions) -> u32 {
    if opts.format == Format::Opus {
        lossy::OPUS_RATE
    } else {
        opts.sample_rate
    }
}

/// The bit rate a lossy export uses.
pub fn bitrate(opts: &ExportOptions) -> Option<u32> {
    opts.format
        .lossy()
        .then(|| opts.bitrate_kbps.unwrap_or(opts.format.bitrates_kbps().1))
}

/// Stereo from one or two channels.
pub(crate) fn stereo(channels: &[Vec<f32>], sample_rate: u32) -> Stereo {
    let left = channels[0].clone();
    let right = channels.get(1).cloned().unwrap_or_else(|| left.clone());
    Stereo {
        sample_rate,
        left,
        right,
    }
}

/// A file path with the format's extension (a folder: the name inside it).
pub fn file_path(path: &Path, name: &str, format: Format) -> PathBuf {
    if path.is_dir() {
        path.join(format!("{}.{}", file_stem(name), format.ext()))
    } else if Format::from_path(path) == Some(format) {
        path.to_path_buf()
    } else {
        let mut s = path.as_os_str().to_owned();
        s.push(".");
        s.push(format.ext());
        PathBuf::from(s)
    }
}

/// A name made safe as a file name.
pub fn file_stem(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let s = s.trim().trim_matches('.').to_string();
    if s.is_empty() {
        "Untitled".into()
    } else {
        s
    }
}

/// One file's job: what to render and how.
struct Job<'a> {
    project: &'a Project,
    path: PathBuf,
    track: Option<Id>,
    name: String,
    fixed_gain_db: Option<f32>,
    /// Leave the limiter off (a stem taking the mix's gain).
    no_limit: bool,
}

/// Makes the file's folder and checks that the file can be written, before a whole song is rendered
/// for nothing. A file that was not there is not left behind.
fn check_target(path: &Path) -> Result<()> {
    let fail = |path: &Path| {
        let path = path.to_path_buf();
        move |io| Error::Io { path, io }
    };
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(fail(dir))?;
    }
    let existed = path.exists();
    std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(path)
        .map_err(fail(path))?;
    if !existed {
        let _ = std::fs::remove_file(path);
    }
    Ok(())
}

struct Runner<'a, 'b> {
    opts: &'a ExportOptions,
    sample_dir: Option<PathBuf>,
    progress: &'a mut ProgressFn<'b>,
    index: usize,
    count: usize,
}

impl Runner<'_, '_> {
    fn report(&mut self, stage: &'static str, file: &str, within: f32) -> Result<()> {
        let fraction = (self.index as f32 + within.clamp(0.0, 1.0)) / self.count.max(1) as f32;
        let p = Progress {
            stage,
            file: file.to_string(),
            index: self.index,
            count: self.count,
            fraction,
        };
        if (self.progress)(&p) {
            Ok(())
        } else {
            Err(Error::Cancelled)
        }
    }

    /// Renders, converts and levels a project: the float audio a file is made of.
    fn render(&mut self, job: &Job) -> Result<(Vec<Vec<f32>>, level::Levelled)> {
        let opts = self.opts;
        let (from, seconds) = span(job.project, &opts.range, opts.tail_seconds)?;
        let rate = file_rate(opts);
        let render_rate = opts.render_rate.unwrap_or(rate);
        let mut syncer = Syncer::new(render_rate as f32);
        syncer.samples().set_base_dir(self.sample_dir.clone());
        let name = job.name.clone();
        let audio = studio_engine::render_with_progress(
            &mut syncer,
            job.project,
            from,
            Some(seconds),
            |f| self.report("render", &name, f * 0.8).is_ok(),
        )
        .ok_or(Error::Cancelled)?;
        let mut audio = audio;
        if opts.wrap_tail {
            let tail = opts.tail_seconds.clamp(0.0, 60.0);
            let body = ((seconds - tail) * render_rate as f64).round() as usize;
            wrap(&mut audio.left, body);
            wrap(&mut audio.right, body);
        }
        let mut ch = match opts.channels {
            Channels::Stereo => vec![audio.left, audio.right],
            Channels::Mono => vec![audio
                .left
                .iter()
                .zip(&audio.right)
                .map(|(l, r)| 0.5 * (l + r))
                .collect()],
        };
        if render_rate != rate {
            self.report("resample", &job.name, 0.82)?;
            let rs = resample::Resampler::new(render_rate, rate);
            for c in &mut ch {
                *c = rs.process(c);
            }
        }
        self.report("level", &job.name, 0.88)?;
        let mut normalize = opts.normalize;
        if job.no_limit {
            if let Normalize::Lufs { limit, .. } = &mut normalize {
                *limit = false;
            }
        }
        let lv = level::apply(&mut ch, rate, &normalize, job.fixed_gain_db);
        Ok((ch, lv))
    }

    fn write(&mut self, job: &Job) -> Result<Exported> {
        let opts = self.opts;
        check_target(&job.path)?;
        let (ch, lv) = self.render(job)?;
        self.report("measure", &job.name, 0.9)?;
        let rate = file_rate(opts);
        let loudness = report::report(&stereo(&ch, rate));
        self.report("encode", &job.name, 0.93)?;
        let tags = Tags::resolve(&opts.metadata, &job.name).map_err(Error::Invalid)?;
        let bytes = encode(&ch, opts, &tags)?;
        std::fs::write(&job.path, &bytes).map_err(|io| Error::Io {
            path: job.path.clone(),
            io,
        })?;
        self.report("done", &job.name, 1.0)?;
        self.index += 1;
        Ok(Exported {
            path: job.path.clone(),
            track: job.track,
            name: job.name.clone(),
            format: opts.format,
            bit_depth: if opts.format == Format::Flac && opts.bit_depth == BitDepth::Float32 {
                BitDepth::Int24
            } else {
                opts.bit_depth
            },
            sample_rate: rate,
            bitrate_kbps: bitrate(opts),
            channels: ch.len() as u16,
            seconds: ch[0].len() as f64 / rate as f64,
            bytes: bytes.len() as u64,
            gain_db: lv.gain_db,
            limited_db: lv.limited_db,
            short_of_target: lv.short_of_target,
            loudness,
        })
    }
}

/// Folds everything past `len` back onto the start (repeatedly, for a tail longer than the
/// body) and cuts the buffer to `len`.
pub fn wrap(x: &mut Vec<f32>, len: usize) {
    if len == 0 || x.len() <= len {
        return;
    }
    for i in len..x.len() {
        x[i % len] += x[i];
    }
    x.truncate(len);
}

/// Encodes levelled float channels in the options' format.
pub fn encode(ch: &[Vec<f32>], opts: &ExportOptions, tags: &Tags) -> Result<Vec<u8>> {
    let quantized = |bits: u32| -> Vec<Vec<i32>> {
        ch.iter()
            .enumerate()
            .map(|(i, c)| dither::quantize(c, bits, opts.dither, i as u32 + 1))
            .collect()
    };
    match (opts.format, opts.bit_depth) {
        (Format::Wav, BitDepth::Float32) => {
            wav::encode(&wav::Samples::Float(ch), opts.sample_rate, tags).map_err(invalid)
        }
        (Format::Wav, depth) => {
            let q = quantized(depth.bits());
            wav::encode(
                &wav::Samples::Int {
                    bits: depth.bits() as u16,
                    channels: &q,
                },
                opts.sample_rate,
                tags,
            )
            .map_err(invalid)
        }
        (Format::Mp3, _) => {
            lossy::mp3(ch, opts.sample_rate, bitrate(opts).unwrap_or(0), tags).map_err(invalid)
        }
        (Format::Ogg, _) => {
            lossy::vorbis(ch, opts.sample_rate, bitrate(opts).unwrap_or(0), tags).map_err(invalid)
        }
        (Format::Opus, _) => {
            lossy::opus(ch, opts.sample_rate, bitrate(opts).unwrap_or(0), tags).map_err(invalid)
        }
        (Format::Flac, BitDepth::Int16) => {
            Ok(flac::encode(&quantized(16), opts.sample_rate, 16, tags))
        }
        (Format::Flac, _) => Ok(flac::encode(&quantized(24), opts.sample_rate, 24, tags)),
    }
}

/// Exports the mix to `path` (a file, given the format's extension if it has another; or a
/// folder, which gets `<project name>.<ext>` inside it). `sample_dir` is where audio clips'
/// relative paths resolve.
pub fn export_mix(
    project: &Project,
    path: &Path,
    opts: &ExportOptions,
    sample_dir: Option<PathBuf>,
    progress: &mut ProgressFn,
) -> Result<Exported> {
    check(opts)?;
    let mut run = Runner {
        opts,
        sample_dir,
        progress,
        index: 0,
        count: 1,
    };
    run.write(&Job {
        project,
        path: file_path(path, &project.name, opts.format),
        track: None,
        name: project.name.clone(),
        fixed_gain_db: None,
        no_limit: false,
    })
}

/// Exports one file per marker section into `dir` (`NN <marker>.<ext>`), each from its
/// marker to the next (the last to the end of the song), with the options' tail.
pub fn export_sections(
    project: &Project,
    dir: &Path,
    opts: &ExportOptions,
    sample_dir: Option<PathBuf>,
    progress: &mut ProgressFn,
) -> Result<Vec<Exported>> {
    check(opts)?;
    if project.markers.is_empty() {
        return Err(invalid("the project has no markers"));
    }
    let mut run = Runner {
        opts,
        sample_dir,
        progress,
        index: 0,
        count: project.markers.len(),
    };
    let mut out = Vec::new();
    for (i, m) in project.markers.iter().enumerate() {
        let section = ExportOptions {
            range: Range::Marker { id: m.id },
            ..opts.clone()
        };
        let name = if m.name.trim().is_empty() {
            format!("Section {}", i + 1)
        } else {
            m.name.clone()
        };
        let job = Job {
            project,
            path: dir.join(format!(
                "{:02} {}.{}",
                i + 1,
                file_stem(&name),
                opts.format.ext()
            )),
            track: None,
            name,
            fixed_gain_db: None,
            no_limit: false,
        };
        // The runner reads the range from its options: one per section.
        let mut each = Runner {
            opts: &section,
            sample_dir: run.sample_dir.clone(),
            progress: &mut *run.progress,
            index: run.index,
            count: run.count,
        };
        out.push(each.write(&job)?);
        run.index += 1;
    }
    Ok(out)
}

/// The tracks [`StemOptions::tracks`] picks by default: the unmuted top-level tracks and
/// returns, which together sum to the mix.
pub fn default_stems(project: &Project) -> Vec<Id> {
    project
        .tracks
        .iter()
        .filter(|t| !t.mute && t.group.is_none_or(|g| project.track(g).is_none()))
        .map(|t| t.id)
        .collect()
}

/// The project with only `track` soloed (and the master chain bypassed without `master_fx`).
pub fn solo(project: &Project, track: Id, master_fx: bool) -> Project {
    let mut p = project.clone();
    for t in &mut p.tracks {
        t.solo = t.id == track;
        if t.id == track {
            t.mute = false;
        }
    }
    if !master_fx {
        p.master.effects.iter_mut().for_each(|d| d.bypass = true);
    }
    p
}

/// Exports one file per track into `dir` (`NN <track>.<ext>`), and with `stems.mix` the mix as
/// `<dir>/<project>.<ext>`.
pub fn export_stems(
    project: &Project,
    dir: &Path,
    opts: &ExportOptions,
    stems: &StemOptions,
    sample_dir: Option<PathBuf>,
    progress: &mut ProgressFn,
) -> Result<Vec<Exported>> {
    check(opts)?;
    let ids = stems
        .tracks
        .clone()
        .unwrap_or_else(|| default_stems(project));
    for id in &ids {
        if project.track(*id).is_none() {
            return Err(invalid(format!("no track {id}")));
        }
    }
    if ids.is_empty() {
        return Err(invalid("no tracks to export"));
    }
    let levelled = opts.normalize != Normalize::None && stems.same_gain_as_mix;
    let mut run = Runner {
        opts,
        sample_dir,
        progress,
        index: 0,
        count: ids.len() + usize::from(stems.mix || levelled),
    };
    let mut out = Vec::new();
    let mut fixed = None;
    if stems.mix || levelled {
        let job = Job {
            project,
            path: dir.join(format!(
                "{}.{}",
                file_stem(&project.name),
                opts.format.ext()
            )),
            track: None,
            name: project.name.clone(),
            fixed_gain_db: None,
            no_limit: false,
        };
        if stems.mix {
            let mix = run.write(&job)?;
            fixed = Some(mix.gain_db);
            out.push(mix);
        } else {
            // Only the gain is needed.
            let (_, lv) = run.render(&job)?;
            fixed = Some(lv.gain_db);
            run.index += 1;
        }
    }
    for (i, id) in ids.iter().enumerate() {
        let track = project.track(*id).expect("checked above");
        let soloed = solo(project, *id, stems.master_fx);
        let job = Job {
            project: &soloed,
            path: dir.join(format!(
                "{:02} {}.{}",
                i + 1,
                file_stem(&track.name),
                opts.format.ext()
            )),
            track: Some(*id),
            name: track.name.clone(),
            fixed_gain_db: if levelled { fixed } else { None },
            no_limit: levelled,
        };
        out.push(run.write(&job)?);
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
