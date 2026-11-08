//! `nervess render`: the mix and stems of a project file to WAV or FLAC.
//!
//! A stem is the mix with every other track muted (as the studio's bounce does), so the stems
//! carry their own effects and, unless `--stems-dry-master`, the master chain.

use crate::flac;
use anyhow::{bail, Context, Result};
use serde::Serialize;
use std::path::{Path, PathBuf};
use studio_core::{Beats, Id, Project};
use studio_engine::analysis::analyze;
use studio_engine::{Stereo, Syncer};
use studio_files::bounce::{write_wav, BitDepth};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Wav,
    Flac,
}

impl Format {
    pub fn parse(s: &str) -> Result<Self> {
        match s.to_ascii_lowercase().as_str() {
            "wav" | "wave" => Ok(Self::Wav),
            "flac" => Ok(Self::Flac),
            _ => bail!("unknown format {s:?} (wav or flac)"),
        }
    }

    fn ext(self) -> &'static str {
        match self {
            Self::Wav => "wav",
            Self::Flac => "flac",
        }
    }
}

#[derive(Debug, Clone)]
pub struct RenderOptions {
    pub format: Option<Format>,
    /// "16", "24" or "32f".
    pub bits: Option<String>,
    pub sample_rate: u32,
    pub from_beats: Beats,
    pub to_beats: Option<Beats>,
    pub tail_seconds: f64,
    pub mix: bool,
    pub stems: bool,
    /// Track ids or names for the stems (default every unmuted track).
    pub tracks: Vec<String>,
    pub master_fx_on_stems: bool,
    pub normalize_db: Option<f32>,
    /// Gain the mix to this integrated loudness (LUFS); the stems get the same gain, so they
    /// still sum to the mix.
    pub lufs: Option<f32>,
    /// With `lufs`: the true peak (dBTP) the gain may not push the mix above.
    pub ceiling_db: f32,
    /// A gain worked out elsewhere (dB), in place of measuring for `lufs`: sections of a song
    /// take the whole song's.
    pub fixed_gain_db: Option<(f32, bool)>,
    /// Metadata written into each file (the title defaults to the project's name; a stem's
    /// is "<title> - <track>"). `None` writes none.
    pub tags: Option<crate::tags::Tags>,
}

/// What a render wrote, and the loudness gain it applied.
#[derive(Debug, Serialize)]
pub struct Report {
    pub files: Vec<Rendered>,
    /// The gain `--lufs` applied to every file, in dB.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gain_db: Option<f32>,
    /// The target loudness could not be reached without passing the true-peak ceiling: the
    /// gain stops at the ceiling (put a limiter on the master to get louder).
    pub limited_by_true_peak: bool,
}

/// The gain (dB) that brings `audio` to `target` LUFS without its true peak passing `ceiling`,
/// and whether the ceiling limited it.
pub fn loudness_gain(audio: &Stereo, target: f32, ceiling: f32) -> Result<(f32, bool)> {
    if !(-70.0..=0.0).contains(&target) {
        bail!("--lufs must be -70 to 0");
    }
    let Some(lufs) = studio_engine::analysis::loudness_lufs(audio) else {
        bail!("the mix is silent: no gain reaches {target} LUFS");
    };
    let gain = target - lufs;
    let peak = crate::analyse::true_peak_db(audio);
    if peak + gain > ceiling {
        Ok((ceiling - peak, true))
    } else {
        Ok((gain, false))
    }
}

/// The beat range of a marker section (by name, or 1-based number) or of the loop region:
/// `(from, to)`.
pub fn range_of(
    project: &Project,
    section: Option<&str>,
    loop_region: bool,
) -> Result<Option<(Beats, Beats)>> {
    if loop_region {
        return match project.loop_region {
            Some((a, b)) if b > a => Ok(Some((a, b))),
            _ => bail!("the project has no loop region"),
        };
    }
    let Some(name) = section else {
        return Ok(None);
    };
    let mut markers: Vec<_> = project.markers.iter().collect();
    markers.sort_by(|a, b| a.beat.total_cmp(&b.beat));
    let i = markers
        .iter()
        .position(|m| m.name.eq_ignore_ascii_case(name.trim()))
        .or_else(|| {
            name.trim()
                .parse::<usize>()
                .ok()
                .filter(|n| (1..=markers.len()).contains(n))
                .map(|n| n - 1)
        })
        .with_context(|| {
            let names: Vec<_> = markers.iter().map(|m| m.name.as_str()).collect();
            format!("no section {name:?} (sections: {})", names.join(", "))
        })?;
    let from = markers[i].beat;
    let to = markers
        .get(i + 1)
        .map_or_else(|| project.length_beats(), |m| m.beat);
    if to <= from {
        bail!("section {name:?} is empty");
    }
    Ok(Some((from, to)))
}

#[derive(Debug, Serialize)]
pub struct Rendered {
    pub path: PathBuf,
    pub track: Option<Id>,
    pub name: String,
    pub seconds: f64,
    pub peak_db: f32,
    pub rms_db: f32,
    pub loudness_lufs: Option<f32>,
    pub clipped_samples: usize,
}

/// The audio a project renders to, with audio clips found next to the project file.
pub fn render_audio(
    project: &Project,
    base_dir: Option<&Path>,
    sample_rate: u32,
    from: Beats,
    seconds: f64,
) -> Stereo {
    let mut syncer = Syncer::new(sample_rate as f32);
    syncer
        .samples()
        .set_base_dir(base_dir.map(Path::to_path_buf));
    studio_engine::render_with(&mut syncer, project, from, Some(seconds))
}

pub fn render(
    project: &Project,
    base_dir: Option<&Path>,
    out: &Path,
    opts: &RenderOptions,
) -> Result<Report> {
    if !(8_000..=192_000).contains(&opts.sample_rate) {
        bail!("sample rate must be 8000 to 192000");
    }
    let format = match opts.format {
        Some(f) => f,
        None => match out.extension().and_then(|e| e.to_str()) {
            Some(e) => Format::parse(e).unwrap_or(Format::Wav),
            None => Format::Wav,
        },
    };
    let depth = parse_depth(format, opts.bits.as_deref())?;
    let from = opts.from_beats.max(0.0);
    let seconds = match opts.to_beats {
        Some(to) if to > from => project.beats_to_seconds(to - from),
        Some(_) => bail!("--to must be after --from"),
        None if project.length_beats() <= from => {
            bail!("nothing to render: the project has no clips after the start (give --to)")
        }
        None => {
            project.beats_to_seconds((project.length_beats() - from).max(0.0))
                + opts.tail_seconds.clamp(0.0, 60.0)
        }
    };
    if seconds <= 0.0 {
        bail!("nothing to render: the project has no clips (give --to)");
    }
    if !seconds.is_finite() || seconds > studio_engine::MAX_RENDER_SECONDS {
        bail!("a render is at most an hour long");
    }
    let out = if out.extension().is_none() {
        out.with_extension(format.ext())
    } else {
        out.to_path_buf()
    };
    let chosen = stem_tracks(project, &opts.tracks)?;

    let mut done = Vec::new();
    let mix = (opts.mix || (opts.lufs.is_some() && opts.fixed_gain_db.is_none()))
        .then(|| render_audio(project, base_dir, opts.sample_rate, from, seconds));
    let (gain_db, limited) = match (opts.lufs, &mix) {
        _ if opts.fixed_gain_db.is_some() => {
            let (g, l) = opts.fixed_gain_db.unwrap();
            (Some(g), l)
        }
        (Some(target), Some(audio)) => {
            let (g, l) = loudness_gain(audio, target, opts.ceiling_db)?;
            (Some(studio_engine::analysis::round1(g)), l)
        }
        _ => (None, false),
    };
    let gain = gain_db.map_or(1.0, |g| 10f32.powf(g / 20.0));
    let write = |path: &Path, audio: Stereo, track: Option<Id>, name: &str| {
        write_file(
            path,
            audio,
            gain,
            track,
            name,
            format,
            depth,
            opts.normalize_db,
        )
        .and_then(|r| {
            if let Some(t) = &opts.tags {
                let title = t.title.clone().unwrap_or_else(|| project.name.clone());
                let t = crate::tags::Tags {
                    title: Some(match track {
                        Some(_) => format!("{title} - {name}"),
                        None => title,
                    }),
                    ..t.clone()
                };
                crate::tags::tag(path, format == Format::Flac, &t)?;
            }
            Ok(r)
        })
    };
    if let Some(audio) = mix.filter(|_| opts.mix) {
        done.push(write(&out, audio, None, &project.name)?);
    }
    if opts.stems {
        let stem = out
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "render".into());
        let dir = out
            .parent()
            .unwrap_or(Path::new("."))
            .join(format!("{stem} stems"));
        for (i, id) in chosen.iter().enumerate() {
            let track = project.tracks.iter().find(|t| t.id == *id).unwrap();
            let mut solo = project.clone();
            // Keep the track's group(s) audible: a track in a folder plays through it.
            let mut keep = vec![track.id];
            let mut g = track.group;
            while let Some(gid) = g {
                keep.push(gid);
                g = project
                    .tracks
                    .iter()
                    .find(|t| t.id == gid)
                    .and_then(|t| t.group);
            }
            for t in &mut solo.tracks {
                t.solo = false;
                t.mute = !keep.contains(&t.id);
            }
            if !opts.master_fx_on_stems {
                solo.master.effects.iter_mut().for_each(|d| d.bypass = true);
            }
            let audio = render_audio(&solo, base_dir, opts.sample_rate, from, seconds);
            let file = dir.join(format!(
                "{:02} {}.{}",
                i + 1,
                studio_files::project::file_stem(&track.name),
                format.ext()
            ));
            done.push(write(&file, audio, Some(track.id), &track.name)?);
        }
    }
    Ok(Report {
        files: done,
        gain_db,
        limited_by_true_peak: limited,
    })
}

/// The tracks to stem: those named (by id or name), else every unmuted one that makes sound
/// of its own (not groups or returns).
fn stem_tracks(project: &Project, wanted: &[String]) -> Result<Vec<Id>> {
    use studio_core::TrackKind;
    if wanted.is_empty() {
        return Ok(project
            .tracks
            .iter()
            .filter(|t| !t.mute && !matches!(t.kind, TrackKind::Group))
            .map(|t| t.id)
            .collect());
    }
    wanted
        .iter()
        .map(|w| {
            project
                .tracks
                .iter()
                .find(|t| w.parse::<Id>().ok() == Some(t.id) || t.name.eq_ignore_ascii_case(w))
                .map(|t| t.id)
                .with_context(|| format!("no track {w:?}"))
        })
        .collect()
}

/// The bit depth for `format` from "16", "24" or "32f" (default 32f for WAV, 24 for FLAC).
fn parse_depth(format: Format, bits: Option<&str>) -> Result<BitDepth> {
    let bits = bits.unwrap_or(if format == Format::Flac { "24" } else { "32f" });
    let depth = match bits {
        "16" => BitDepth::Int16,
        "24" => BitDepth::Int24,
        "32f" | "32" | "float" => BitDepth::Float32,
        other => bail!("unknown bit depth {other:?} (16, 24 or 32f)"),
    };
    if format == Format::Flac && depth == BitDepth::Float32 {
        bail!("FLAC is 16 or 24 bit");
    }
    Ok(depth)
}

/// Writes audio to WAV or FLAC with a gain and optional peak normalisation, and measures it.
pub fn write_audio(
    path: &Path,
    audio: Stereo,
    gain: f32,
    format: Format,
    bits: Option<&str>,
    normalize_db: Option<f32>,
) -> Result<Rendered> {
    let depth = parse_depth(format, bits)?;
    let name = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    write_file(path, audio, gain, None, &name, format, depth, normalize_db)
}

#[allow(clippy::too_many_arguments)]
fn write_file(
    path: &Path,
    mut audio: Stereo,
    gain: f32,
    track: Option<Id>,
    name: &str,
    format: Format,
    depth: BitDepth,
    normalize_db: Option<f32>,
) -> Result<Rendered> {
    if gain != 1.0 {
        audio
            .left
            .iter_mut()
            .chain(audio.right.iter_mut())
            .for_each(|s| *s *= gain);
    }
    if let Some(target) = normalize_db {
        let peak = audio
            .left
            .iter()
            .chain(&audio.right)
            .fold(0f32, |m, s| m.max(s.abs()));
        if peak > 1e-6 {
            let gain = 10f32.powf(target.min(0.0) / 20.0) / peak;
            audio
                .left
                .iter_mut()
                .chain(audio.right.iter_mut())
                .for_each(|s| *s *= gain);
        }
    }
    let a = analyze(&audio);
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    match format {
        Format::Wav => {
            write_wav(path, &audio, depth).with_context(|| format!("writing {}", path.display()))?
        }
        Format::Flac => {
            let bits = if depth == BitDepth::Int16 { 16 } else { 24 };
            flac::write(path, &audio, bits)
                .with_context(|| format!("writing {}", path.display()))?
        }
    }
    Ok(Rendered {
        path: path.to_path_buf(),
        track,
        name: name.into(),
        seconds: (a.seconds * 1000.0).round() / 1000.0,
        peak_db: studio_engine::analysis::round1(a.peak_db),
        rms_db: studio_engine::analysis::round1(a.rms_db),
        loudness_lufs: a.loudness_lufs,
        clipped_samples: a.clipped_samples,
    })
}

/// Every marker section of the project: name and beat range, in order.
pub fn sections(project: &Project) -> Vec<(String, Beats, Beats)> {
    let mut markers: Vec<_> = project.markers.iter().collect();
    markers.sort_by(|a, b| a.beat.total_cmp(&b.beat));
    let end = project.length_beats();
    markers
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let to = markers.get(i + 1).map_or(end, |n| n.beat);
            (m.name.clone(), m.beat, to)
        })
        .filter(|(_, a, b)| b > a)
        .collect()
}

/// One section's report.
#[derive(Debug, Serialize)]
pub struct SectionReport {
    pub section: String,
    pub from_beats: Beats,
    pub to_beats: Beats,
    #[serde(flatten)]
    pub report: Report,
}

/// Renders each marker section to `<stem> NN <section>.<ext>` next to `out` (stems of each in
/// their own folder). With `lufs`, every section gets the whole song's gain, so they keep their
/// balance against each other.
pub fn render_sections(
    project: &Project,
    base_dir: Option<&Path>,
    out: &Path,
    opts: &RenderOptions,
) -> Result<Vec<SectionReport>> {
    let list = sections(project);
    if list.is_empty() {
        bail!("the project has no sections: add markers (add_marker) first");
    }
    let mut opts = opts.clone();
    if let Some(target) = opts.lufs {
        let seconds = project.beats_to_seconds(project.length_beats()) + opts.tail_seconds;
        let song = render_audio(project, base_dir, opts.sample_rate, 0.0, seconds);
        let (g, limited) = loudness_gain(&song, target, opts.ceiling_db)?;
        opts.fixed_gain_db = Some((studio_engine::analysis::round1(g), limited));
    }
    let ext = out
        .extension()
        .map(|e| e.to_string_lossy().into_owned())
        .unwrap_or_else(|| "wav".into());
    let stem = out
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "render".into());
    let dir = out.parent().unwrap_or(Path::new("."));
    let mut done = Vec::new();
    for (i, (name, from, to)) in list.into_iter().enumerate() {
        let file = dir.join(format!(
            "{stem} {:02} {}.{ext}",
            i + 1,
            studio_files::project::file_stem(&name)
        ));
        let tags = opts.tags.as_ref().map(|t| crate::tags::Tags {
            title: Some(format!(
                "{} - {name}",
                t.title.clone().unwrap_or_else(|| project.name.clone())
            )),
            track_number: Some(i + 1),
            ..t.clone()
        });
        let o = RenderOptions {
            from_beats: from,
            to_beats: Some(to),
            tags,
            ..opts.clone()
        };
        let report = render(project, base_dir, &file, &o)?;
        done.push(SectionReport {
            section: name,
            from_beats: from,
            to_beats: to,
            report,
        });
    }
    Ok(done)
}
