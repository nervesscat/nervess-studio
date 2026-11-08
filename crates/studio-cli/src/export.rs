//! `nervess export`: the studio's export pipeline (`studio-export`) from the command line: WAV,
//! FLAC, MP3, Ogg Vorbis or Opus; sample-rate conversion; dither; peak or LUFS normalisation
//! under a true-peak ceiling; tags and cover art; the mix, stems or one file per marker
//! section; a preset to start from. Prints each file with its loudness report as JSON.

use anyhow::{bail, Context, Result};
use clap::Args;
use serde_json::json;
use std::path::{Path, PathBuf};
use studio_core::{Id, Project};
use studio_export::{
    BitDepth, Channels, Dither, ExportOptions, Format, Normalize, Range, StemOptions,
};

#[derive(Args)]
pub struct ExportArgs {
    /// The project file.
    pub project: PathBuf,
    /// The file (a mix) or folder (stems, sections). Default next to the project:
    /// `<name>.<ext>`, `<name> stems/` or `<name> sections/`.
    #[arg(short, long)]
    pub out: Option<PathBuf>,
    /// Start from a preset (see --list-presets).
    #[arg(long)]
    pub preset: Option<String>,
    /// List the presets as JSON and exit (the project is not read).
    #[arg(long)]
    pub list_presets: bool,
    /// Options as a JSON file (the server's ExportOptions), applied after the preset.
    #[arg(long)]
    pub options: Option<PathBuf>,
    /// wav, flac, mp3, ogg or opus (default from --out's extension, else wav).
    #[arg(long)]
    pub format: Option<String>,
    /// 16, 24 or 32f.
    #[arg(long)]
    pub bits: Option<String>,
    /// Lossy formats: kbps.
    #[arg(long)]
    pub bitrate: Option<u32>,
    /// The file's sample rate.
    #[arg(long)]
    pub rate: Option<u32>,
    /// Render at this rate, then convert to --rate.
    #[arg(long)]
    pub render_rate: Option<u32>,
    /// none, tpdf or shaped.
    #[arg(long)]
    pub dither: Option<String>,
    /// Normalise to this integrated loudness (LUFS).
    #[arg(long, allow_hyphen_values = true, conflicts_with = "peak")]
    pub lufs: Option<f32>,
    /// With --lufs: the true-peak ceiling (dBTP).
    #[arg(long, allow_hyphen_values = true, default_value_t = -1.0)]
    pub true_peak: f32,
    /// With --lufs: stop the gain at the ceiling instead of limiting.
    #[arg(long)]
    pub no_limit: bool,
    /// Normalise the sample peak to this (dBFS).
    #[arg(long, allow_hyphen_values = true)]
    pub peak: Option<f32>,
    /// Mix down to mono.
    #[arg(long)]
    pub mono: bool,
    /// Export the loop region.
    #[arg(long = "loop", conflicts_with_all = ["from", "to"])]
    pub looped: bool,
    /// Selection start, in beats.
    #[arg(long, requires = "to")]
    pub from: Option<f64>,
    /// Selection end, in beats.
    #[arg(long)]
    pub to: Option<f64>,
    /// Seconds after the range.
    #[arg(long)]
    pub tail: Option<f64>,
    /// Fold the tail onto the start (seamless loops).
    #[arg(long)]
    pub wrap_tail: bool,
    /// One file per track (ids or names with --tracks).
    #[arg(long, conflicts_with = "sections")]
    pub stems: bool,
    /// Stems of these tracks (ids or names, comma separated).
    #[arg(long, value_delimiter = ',', requires = "stems")]
    pub tracks: Vec<String>,
    /// Stems without the master chain.
    #[arg(long, requires = "stems")]
    pub dry_master: bool,
    /// One file per marker section.
    #[arg(long)]
    pub sections: bool,
    #[arg(long)]
    pub title: Option<String>,
    #[arg(long)]
    pub artist: Option<String>,
    #[arg(long)]
    pub album: Option<String>,
    #[arg(long)]
    pub isrc: Option<String>,
    /// A PNG or JPEG.
    #[arg(long)]
    pub cover: Option<PathBuf>,
}

fn parse<T: serde::de::DeserializeOwned>(what: &str, v: &str) -> Result<T> {
    serde_json::from_value(json!(v)).with_context(|| format!("unknown {what} {v:?}"))
}

fn track_id(p: &Project, s: &str) -> Result<Id> {
    if let Ok(id) = s.trim().parse::<Id>() {
        if p.track(id).is_some() {
            return Ok(id);
        }
    }
    p.tracks
        .iter()
        .find(|t| t.name.eq_ignore_ascii_case(s.trim()))
        .map(|t| t.id)
        .with_context(|| format!("no track {s:?}"))
}

/// The options the arguments ask for: the preset, then the options file, then each flag.
pub fn options(a: &ExportArgs) -> Result<(ExportOptions, Option<StemOptions>)> {
    let (mut o, mut stems) = match &a.preset {
        Some(id) => {
            let p = studio_export::presets::preset(id)
                .with_context(|| format!("no preset {id:?} (see --list-presets)"))?;
            (p.options, p.stems)
        }
        None => (ExportOptions::default(), None),
    };
    if let Some(f) = &a.options {
        let text = std::fs::read_to_string(f).with_context(|| format!("{}", f.display()))?;
        let mut v = serde_json::to_value(&o)?;
        let patch: serde_json::Value = serde_json::from_str(&text)?;
        if let (Some(base), Some(patch)) = (v.as_object_mut(), patch.as_object()) {
            for (k, val) in patch {
                base.insert(k.clone(), val.clone());
            }
        }
        o = serde_json::from_value(v).context("--options")?;
    }
    match &a.format {
        Some(f) => o.format = parse("format", f)?,
        None => {
            if let Some(f) = a.out.as_deref().and_then(Format::from_path) {
                o.format = f;
            }
        }
    }
    if let Some(b) = &a.bits {
        o.bit_depth = match b.as_str() {
            "32" => BitDepth::Float32,
            b => parse("bit depth", b)?,
        };
    }
    if a.bitrate.is_some() {
        o.bitrate_kbps = a.bitrate;
    }
    if let Some(r) = a.rate {
        o.sample_rate = r;
    }
    if a.render_rate.is_some() {
        o.render_rate = a.render_rate;
    }
    if let Some(d) = &a.dither {
        o.dither = parse::<Dither>("dither", d)?;
    }
    if let Some(l) = a.lufs {
        o.normalize = Normalize::Lufs {
            lufs: l,
            true_peak_db: a.true_peak,
            limit: !a.no_limit,
        };
    }
    if let Some(db) = a.peak {
        o.normalize = Normalize::Peak { db };
    }
    if a.mono {
        o.channels = Channels::Mono;
    }
    if a.looped {
        o.range = Range::Loop;
    }
    if let (Some(from), Some(to)) = (a.from, a.to) {
        o.range = Range::Selection {
            from_beats: from,
            to_beats: to,
        };
    }
    if let Some(t) = a.tail {
        o.tail_seconds = t;
    }
    if a.wrap_tail {
        o.wrap_tail = true;
    }
    let m = &mut o.metadata;
    for (field, v) in [
        (&mut m.title, &a.title),
        (&mut m.artist, &a.artist),
        (&mut m.album, &a.album),
        (&mut m.isrc, &a.isrc),
    ] {
        if v.is_some() {
            *field = v.clone();
        }
    }
    if a.cover.is_some() {
        m.cover = a.cover.clone();
    }
    if a.stems && stems.is_none() {
        stems = Some(StemOptions::default());
    }
    if !a.stems && !a.sections && a.preset.is_none() {
        stems = None;
    }
    if let Some(s) = &mut stems {
        if a.dry_master {
            s.master_fx = false;
        }
    }
    Ok((o, stems))
}

pub fn run(a: &ExportArgs) -> Result<i32> {
    if a.list_presets {
        crate::print_json(&json!(studio_export::presets::presets()));
        return Ok(0);
    }
    let project = studio_files::project::open(&a.project)?;
    let (opts, stems) = options(a)?;
    let base = a
        .project
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let stem = a
        .project
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| studio_export::file_stem(&project.name));
    let mut progress = |_: &studio_export::Progress| true;
    let files = if a.sections {
        let dir = a
            .out
            .clone()
            .unwrap_or_else(|| base.join(format!("{stem} sections")));
        studio_export::export_sections(&project, &dir, &opts, Some(base), &mut progress)?
    } else if let Some(mut s) = stems {
        if !a.tracks.is_empty() {
            s.tracks = Some(
                a.tracks
                    .iter()
                    .map(|t| track_id(&project, t))
                    .collect::<Result<_>>()?,
            );
        }
        let dir = a
            .out
            .clone()
            .unwrap_or_else(|| base.join(format!("{stem} stems")));
        studio_export::export_stems(&project, &dir, &opts, &s, Some(base), &mut progress)?
    } else {
        let out = a
            .out
            .clone()
            .unwrap_or_else(|| base.join(format!("{stem}.{}", opts.format.ext())));
        if out.is_dir() && a.out.is_none() {
            bail!("{} is a folder", out.display());
        }
        vec![studio_export::export_mix(
            &project,
            &out,
            &opts,
            Some(base),
            &mut progress,
        )?]
    };
    crate::print_json(&json!({ "files": files }));
    Ok(0)
}
