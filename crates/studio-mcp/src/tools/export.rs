//! Export: the mix, stems or one file per marker section through `studio-export`, to WAV, FLAC,
//! MP3, Ogg Vorbis or Opus, with sample-rate conversion, dither, peak or loudness normalisation
//! under a true-peak ceiling, tags, a loudness report against the streaming platforms' targets,
//! and the export presets as starting points. Not edits; logged as `render`.

use crate::notation::{beats_per_bar, position_arg};
use crate::{args, resolve, Ctx, Tool};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use studio_core::{Id, Project, Source};
use studio_export::presets::{self, Preset};
use studio_export::{
    BitDepth, Channels, Dither, ExportOptions, Exported, Format, Metadata, Normalize, Range,
    StemOptions,
};

/// The options every export tool shares.
fn common_schema() -> serde_json::Map<String, Value> {
    let v = json!({
        "format": { "type": "string", "enum": ["wav", "flac", "mp3", "ogg", "opus"], "description": "Default from the path's extension, else the preset's, else wav. mp3, ogg and opus are lossy: bit_depth is ignored and opus is always 48 kHz" },
        "bitrate_kbps": { "type": "integer", "description": "Lossy formats only: mp3 128..320 (default 320), ogg 96..320 (default 192), opus 64..256 (default 160)" },
        "bit_depth": { "type": "string", "enum": ["16", "24", "32f"], "description": "Default 24 (FLAC: 16 or 24)" },
        "sample_rate": { "type": "integer", "description": "The file's rate, 8000..192000, default 48000" },
        "render_rate": { "type": "integer", "description": "Render at this rate, then convert (high-quality sinc) to sample_rate; default the same as sample_rate" },
        "dither": { "type": "string", "enum": ["none", "tpdf", "shaped"], "description": "When reducing to 16/24 bits; default tpdf. shaped: noise-shaped TPDF, quieter where the ear is most sensitive" },
        "range": { "type": "string", "enum": ["song", "loop", "selection"], "description": "song (default): start to the end of the last clip; loop: the loop region; selection: `from` to `to`" },
        "from": { "type": ["number", "string"], "description": "Selection start: beats or \"bar.beat\"" },
        "to": { "type": ["number", "string"], "description": "Selection end: beats or \"bar.beat\"" },
        "tail_seconds": { "type": "number", "description": "Rendered after the range for tails, 0..60, default 2" },
        "mono": { "type": "boolean", "description": "Mix down to one channel, default false" },
        "normalize_peak_db": { "type": "number", "description": "Scale so the sample peak is at this dBFS" },
        "lufs": { "type": "number", "description": "Gain to this integrated loudness (e.g. -14 streaming, -16 Apple/podcast, -23 broadcast)" },
        "true_peak_db": { "type": "number", "description": "With lufs: the true-peak ceiling, default -1 dBTP" },
        "limit": { "type": "boolean", "description": "With lufs: limit peaks that would pass the ceiling (default true); false stops the gain at the ceiling instead" },
        "metadata": { "type": "object", "description": "Tags: title (default the project's or track's name), artist, album, album_artist, date, genre, comment, composer, copyright, isrc, track_number, cover (path to a PNG or JPEG)" },
        "wrap_tail": { "type": "boolean", "description": "Fold the rendered tail back onto the start, so an exported loop repeats without a gap; the file is exactly the range long. Default false" },
        "preset": { "type": "string", "enum": preset_ids(), "description": "Start from an export preset (streaming, CD, archive, MP3, stems, loop...); the other arguments override it" },
    });
    v.as_object().unwrap().clone()
}

/// The preset ids, from `studio-export` (so a new preset needs no change here).
fn preset_ids() -> Vec<&'static str> {
    presets::presets().iter().map(|p| p.id).collect()
}

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "export_mix",
            description: "Export the mix to a WAV (16/24-bit or 32-bit float) or FLAC (16/24) file: render offline, optionally convert the sample rate, normalise to a peak or to a LUFS target under a true-peak ceiling (with a true-peak limiter), dither, tag (title, artist, album, ISRC, cover...). `path` is absolute or relative to the data directory, a file or a folder; the format's extension is added; default <data>/bounces/<project name>.<ext>. Not an edit. Returns the file (path, format, bit_depth, sample_rate, channels, seconds, bytes, gain_db, limited_db) and its loudness report: integrated_lufs, short_term_max_lufs, momentary_max_lufs, lra, true_peak_db, sample_peak_db, plr_db, short_term_lufs (once a second) and platforms (Spotify, Apple Music, YouTube, Amazon, Tidal, Deezer, SoundCloud, podcast, EBU R128, ATSC: the gain each applies and a verdict).",
            input_schema: || {
                let mut p = common_schema();
                p.insert("path".into(), json!({ "type": "string", "description": "File or folder; default <data>/bounces/<project name>.<ext>" }));
                json!({ "type": "object", "properties": p })
            },
            call: export_mix,
        },
        Tool {
            name: "export_sections",
            description: "Export one file per marker section into a folder (`NN <marker>.<ext>`; unnamed markers are `Section N`), each from its marker to the next (the last to the end of the song), with the same options as export_mix (and its presets, which are mix presets). Needs at least one marker. `path` is the folder: absolute or relative to the data directory; default <data>/bounces/<project name> sections. Not an edit. Returns the folder and each file as export_mix does.",
            input_schema: || {
                let mut p = common_schema();
                p.insert("path".into(), json!({ "type": "string", "description": "The folder; default <data>/bounces/<project name> sections" }));
                json!({ "type": "object", "properties": p })
            },
            call: export_sections,
        },
        Tool {
            name: "export_stems",
            description: "Export one file per track into a folder (`NN <track>.<ext>`), each the track soloed (a group with everything in it; return buses stay, as they are solo-safe) through its effects and, unless `master_fx` is false, the master chain; with `mix: true` the mix too. Same options as export_mix. With normalisation every stem takes the mix's gain by default (`same_gain_as_mix`), so they still sum to the mix. `tracks`: ids or names (any kind, groups and returns too); default the unmuted top-level tracks and returns. `path` is the folder: absolute or relative to the data directory; default <data>/bounces/<project name> stems. Not an edit. Returns each file as export_mix does (track: the track's id, null for the mix).",
            input_schema: || {
                let mut p = common_schema();
                p.insert("path".into(), json!({ "type": "string", "description": "The folder; default <data>/bounces/<project name> stems" }));
                p.insert("tracks".into(), json!({ "type": "array", "items": { "type": ["integer", "string"] }, "description": "Track ids or names" }));
                p.insert("master_fx".into(), json!({ "type": "boolean", "description": "Keep the master chain on stems, default true" }));
                p.insert("mix".into(), json!({ "type": "boolean", "description": "Also write the mix in the folder, default false" }));
                p.insert("same_gain_as_mix".into(), json!({ "type": "boolean", "description": "With normalisation: the mix's gain on every stem (default true), else each levelled alone" }));
                json!({ "type": "object", "properties": p })
            },
            call: export_stems,
        },
    ]
}

fn data_dir(ctx: &Ctx) -> PathBuf {
    std::path::absolute(&ctx.data_dir).unwrap_or_else(|_| ctx.data_dir.clone())
}

/// Where audio clips' relative paths resolve: next to the open file, else `<data>/projects`.
fn sample_dir(ctx: &Ctx) -> PathBuf {
    ctx.host
        .as_ref()
        .and_then(|h| h.project_file())
        .and_then(|f| f.parent().map(Path::to_path_buf))
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or_else(|| data_dir(ctx).join("projects"))
}

fn path_arg(ctx: &Ctx, args: &Value) -> Result<Option<PathBuf>, String> {
    Ok(args::opt_str(args, "path")?
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|p| {
            let p = Path::new(p);
            if p.is_absolute() {
                p.to_path_buf()
            } else {
                data_dir(ctx).join(p)
            }
        }))
}

fn enum_arg<T: serde::de::DeserializeOwned>(args: &Value, key: &str) -> Result<Option<T>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => serde_json::from_value(v.clone())
            .map(Some)
            .map_err(|_| format!("`{key}`: {v} is not one of the allowed values")),
    }
}

/// The named preset, if `preset` is given: it must be of `kind` ("mix" or "stems").
fn preset_arg(args: &Value, kind: &str) -> Result<Option<Preset>, String> {
    let Some(id) = args::opt_str(args, "preset")? else {
        return Ok(None);
    };
    let all = presets::presets();
    let p = all.iter().find(|p| p.id == id).ok_or_else(|| {
        format!(
            "no export preset {id:?}; the presets are {}",
            preset_ids().join(", ")
        )
    })?;
    if p.kind != kind {
        return Err(format!("preset {id:?} is a {} preset", p.kind));
    }
    Ok(Some(p.clone()))
}

/// The export options the arguments ask for, over `base` (the preset's, or the defaults): an
/// argument given wins, anything else keeps the base's value.
fn options(
    p: &Project,
    args: &Value,
    path: Option<&Path>,
    base: &ExportOptions,
) -> Result<ExportOptions, String> {
    let format = match enum_arg::<Format>(args, "format")? {
        Some(f) => f,
        None => path.and_then(Format::from_path).unwrap_or(base.format),
    };
    let bit_depth = match args.get("bit_depth") {
        Some(Value::Number(n)) if n.as_u64() == Some(16) => BitDepth::Int16,
        Some(Value::Number(n)) if n.as_u64() == Some(24) => BitDepth::Int24,
        Some(Value::Number(n)) if n.as_u64() == Some(32) => BitDepth::Float32,
        Some(Value::String(s)) if s == "32" => BitDepth::Float32,
        _ => enum_arg(args, "bit_depth")?.unwrap_or(base.bit_depth),
    };
    let bpb = beats_per_bar(p.time_signature);
    let range = match args::opt_str(args, "range")? {
        None => base.range.clone(),
        Some("song") => Range::Song,
        Some("loop") => Range::Loop,
        Some("selection") => Range::Selection {
            from_beats: position_arg(args, "from", bpb)?.unwrap_or(0.0),
            to_beats: position_arg(args, "to", bpb)?.ok_or("`range: selection` needs `to`")?,
        },
        Some(r) => return Err(format!("`range` is song, loop or selection, got {r:?}")),
    };
    let peak = args::opt_f64(args, "normalize_peak_db")?;
    let lufs = args::opt_f64(args, "lufs")?;
    let normalize = match (peak, lufs) {
        (Some(_), Some(_)) => return Err("give `lufs` or `normalize_peak_db`, not both".into()),
        (Some(db), None) => Normalize::Peak { db: db as f32 },
        (None, Some(l)) => Normalize::Lufs {
            lufs: args::in_range("lufs", l, -70.0, 0.0)? as f32,
            true_peak_db: args::f64_or(args, "true_peak_db", -1.0)? as f32,
            limit: args::bool_or(args, "limit", true)?,
        },
        (None, None) => base.normalize.clone(),
    };
    let metadata: Metadata = match args.get("metadata") {
        None | Some(Value::Null) => base.metadata.clone(),
        Some(v) => serde_json::from_value(v.clone()).map_err(|e| format!("`metadata`: {e}"))?,
    };
    Ok(ExportOptions {
        range,
        format,
        bit_depth,
        sample_rate: args::opt_u64(args, "sample_rate")?.map_or(base.sample_rate, |r| r as u32),
        render_rate: match args::opt_u64(args, "render_rate")? {
            Some(r) => Some(r as u32),
            None => base.render_rate,
        },
        bitrate_kbps: match args::opt_u64(args, "bitrate_kbps")? {
            Some(r) => Some(r as u32),
            None => base.bitrate_kbps,
        },
        wrap_tail: args::bool_or(args, "wrap_tail", base.wrap_tail)?,
        dither: enum_arg::<Dither>(args, "dither")?.unwrap_or(base.dither),
        normalize,
        tail_seconds: args::f64_or(args, "tail_seconds", base.tail_seconds)?,
        channels: match args::opt_bool(args, "mono")? {
            Some(true) => Channels::Mono,
            Some(false) => Channels::Stereo,
            None => base.channels,
        },
        metadata,
    })
}

fn file_json(f: &Exported) -> Value {
    let mut v = serde_json::to_value(f).unwrap_or(Value::Null);
    v["silent"] = json!(f.loudness.sample_peak_db < -90.0);
    v
}

fn note_render(ctx: &mut Ctx, kind: &str, path: &Path, opts: &ExportOptions) {
    let actor = ctx.actor.clone();
    let detail = json!({
        "kind": kind,
        "path": path,
        "format": opts.format,
        "bit_depth": opts.bit_depth,
        "sample_rate": opts.sample_rate,
        "range": opts.range,
        "normalize": opts.normalize,
    });
    ctx.session
        .note_event(&actor, Source::Mcp, "render", detail);
}

/// The defaults a call starts from: the named preset's options, else the studio's defaults.
fn base_options(args: &Value, kind: &str) -> Result<(ExportOptions, Option<Preset>), String> {
    let preset = preset_arg(args, kind)?;
    let base = preset
        .as_ref()
        .map_or_else(ExportOptions::default, |p| p.options.clone());
    Ok((base, preset))
}

fn export_mix(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let given = path_arg(ctx, args)?;
    let (base, _) = base_options(args, "mix")?;
    let p = ctx.session.project();
    let opts = options(p, args, given.as_deref(), &base)?;
    let path = given.unwrap_or_else(|| {
        data_dir(ctx).join("bounces").join(format!(
            "{}.{}",
            studio_export::file_stem(&p.name),
            opts.format.ext()
        ))
    });
    let f = studio_export::export_mix(p, &path, &opts, Some(sample_dir(ctx)), &mut |_| true)
        .map_err(|e| e.to_string())?;
    note_render(ctx, "export_mix", &f.path, &opts);
    Ok(json!({ "file": file_json(&f) }))
}

fn export_sections(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let given = path_arg(ctx, args)?;
    let (base, _) = base_options(args, "mix")?;
    let p = ctx.session.project();
    let opts = options(p, args, None, &base)?;
    let dir = given.unwrap_or_else(|| {
        data_dir(ctx)
            .join("bounces")
            .join(format!("{} sections", studio_export::file_stem(&p.name)))
    });
    let files =
        studio_export::export_sections(p, &dir, &opts, Some(sample_dir(ctx)), &mut |_| true)
            .map_err(|e| e.to_string())?;
    note_render(ctx, "export_sections", &dir, &opts);
    Ok(json!({ "folder": dir, "files": files.iter().map(file_json).collect::<Vec<_>>() }))
}

fn tracks_arg(p: &Project, args: &Value) -> Result<Option<Vec<Id>>, String> {
    match args.get("tracks") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(items)) => items
            .iter()
            .map(|v| resolve::track(p, v))
            .collect::<Result<Vec<_>, _>>()
            .map(Some),
        Some(v) => resolve::track(p, v).map(|id| Some(vec![id])),
    }
}

fn export_stems(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let given = path_arg(ctx, args)?;
    let (base, preset) = base_options(args, "stems")?;
    let p = ctx.session.project();
    let opts = options(p, args, None, &base)?;
    let dir = given.unwrap_or_else(|| {
        data_dir(ctx)
            .join("bounces")
            .join(format!("{} stems", studio_export::file_stem(&p.name)))
    });
    let from_preset = preset.and_then(|p| p.stems).unwrap_or_default();
    let stems = StemOptions {
        tracks: match args.get("tracks") {
            None | Some(Value::Null) => from_preset.tracks,
            Some(_) => tracks_arg(p, args)?,
        },
        master_fx: args::opt_bool(args, "master_fx")?.unwrap_or(from_preset.master_fx),
        mix: args::opt_bool(args, "mix")?.unwrap_or(from_preset.mix),
        same_gain_as_mix: args::opt_bool(args, "same_gain_as_mix")?
            .unwrap_or(from_preset.same_gain_as_mix),
    };
    let files =
        studio_export::export_stems(p, &dir, &opts, &stems, Some(sample_dir(ctx)), &mut |_| true)
            .map_err(|e| e.to_string())?;
    note_render(ctx, "export_stems", &dir, &opts);
    Ok(json!({ "folder": dir, "files": files.iter().map(file_json).collect::<Vec<_>>() }))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;
    use std::path::PathBuf;

    fn song() -> Studio {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Lead", "instrument": "basic", "notes": "C4 E4 G4 C5" }),
        );
        s.ok(
            "create_track",
            json!({ "name": "Bass", "instrument": "basic", "notes": "C2:2 G2:2" }),
        );
        s
    }

    #[test]
    fn export_mix_writes_a_tagged_flac_at_a_loudness_target() {
        let mut s = song();
        let out = s.ok(
            "export_mix",
            json!({
                "path": "out/master.flac", "bit_depth": 16, "sample_rate": 44100,
                "render_rate": 48000, "dither": "shaped", "lufs": -14, "tail_seconds": 0.5,
                "metadata": { "title": "Master", "artist": "Nervess", "isrc": "USS1Z2600001" },
            }),
        );
        let f = &out["file"];
        assert_eq!(f["format"], "flac");
        assert_eq!(f["bit_depth"], "16");
        assert_eq!(f["silent"], false);
        let path = PathBuf::from(f["path"].as_str().unwrap());
        assert!(path.is_file() && path.ends_with("out/master.flac"));
        let l = f["loudness"]["integrated_lufs"].as_f64().unwrap();
        assert!((l + 14.0).abs() < 0.5, "{l}");
        assert!(f["loudness"]["true_peak_db"].as_f64().unwrap() <= -0.9);
        assert_eq!(f["loudness"]["platforms"][0]["name"], "Spotify");
        // A loop range without a loop region, and a bad ISRC, are errors.
        assert!(s.call("export_mix", json!({ "range": "loop" })).is_err());
        assert!(s
            .call("export_mix", json!({ "metadata": { "isrc": "x" } }))
            .is_err());
    }

    #[test]
    fn export_stems_writes_one_file_per_track_and_a_selection() {
        let mut s = song();
        let out = s.ok(
            "export_stems",
            json!({ "tracks": ["Bass"], "mix": true, "range": "selection", "from": "1.1", "to": "2.1", "tail_seconds": 0 }),
        );
        let files = out["files"].as_array().unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(files[0]["track"], json!(null));
        assert_eq!(files[1]["name"], "Bass");
        assert!(files[1]["path"].as_str().unwrap().ends_with("01 Bass.wav"));
        // One bar of 4/4 at 120 bpm: 2 s.
        assert!((files[1]["seconds"].as_f64().unwrap() - 2.0).abs() < 1e-3);
        assert!(out["folder"].as_str().unwrap().ends_with("Untitled stems"));
    }

    #[test]
    fn a_preset_sets_the_defaults_and_arguments_override_it() {
        let mut s = song();
        // The CD preset: 16-bit WAV at 44.1 kHz. Its bit depth is overridden here.
        let out = s.ok(
            "export_mix",
            json!({ "path": "out/cd.wav", "preset": "cd", "bit_depth": 24 }),
        );
        let f = &out["file"];
        assert_eq!(f["sample_rate"], 44100);
        assert_eq!(f["bit_depth"], "24");
        assert!(f["path"].as_str().unwrap().ends_with("out/cd.wav"));
        // A lossy preset: MP3 at the bit rate asked for.
        let out = s.ok(
            "export_mix",
            json!({ "path": "out/mp3", "preset": "mp3", "bitrate_kbps": 192 }),
        );
        assert_eq!(out["file"]["format"], "mp3");
        assert!(out["file"]["path"].as_str().unwrap().ends_with("mp3.mp3"));
        assert_eq!(out["file"]["bitrate_kbps"], 192);
    }

    #[test]
    fn presets_are_checked_against_the_tool_and_named_ones_exist() {
        let mut s = song();
        assert!(s.call("export_mix", json!({ "preset": "nope" })).is_err());
        // The stems preset carries stem options: it is for export_stems, not a mix.
        let err = s
            .call("export_mix", json!({ "preset": "stems" }))
            .unwrap_err();
        assert!(err.contains("stems preset"), "{err}");
        let out = s.ok(
            "export_stems",
            json!({ "preset": "stems", "tracks": ["Bass"], "path": "out/stems" }),
        );
        assert_eq!(out["files"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn export_sections_needs_markers_and_writes_one_file_each() {
        let mut s = song();
        assert!(s.call("export_sections", json!({})).is_err());
        for (beat, name) in [(0.0, "Intro"), (1.0, "Drop")] {
            s.session
                .execute(
                    &studio_core::Actor::human(),
                    studio_core::Source::Mcp,
                    studio_core::Command::AddMarker {
                        beat,
                        name: Some(name.into()),
                        color: None,
                    },
                )
                .unwrap();
        }
        let out = s.ok(
            "export_sections",
            json!({ "path": "out/sections", "format": "flac", "bit_depth": 16 }),
        );
        let files = out["files"].as_array().unwrap();
        assert_eq!(files.len(), 2);
        assert!(files[0]["path"]
            .as_str()
            .unwrap()
            .ends_with("01 Intro.flac"));
        assert!(files[1]["path"].as_str().unwrap().ends_with("02 Drop.flac"));
    }
}
