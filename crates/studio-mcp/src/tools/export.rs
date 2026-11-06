//! Export: the mix, stems or marker sections to WAV, FLAC, MP3, Ogg Vorbis or Opus through `studio-export`, with sample-rate
//! conversion, dither, peak or loudness normalisation under a true-peak ceiling, tags, and a
//! loudness report against the streaming platforms' targets. Not edits; logged as `render`.

use crate::notation::{beats_per_bar, position_arg};
use crate::{args, resolve, Ctx, Tool};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use studio_core::{Id, Project, Source};
use studio_export::{
    BitDepth, Channels, Dither, ExportOptions, Exported, Format, Metadata, Normalize, Range,
    StemOptions,
};

/// The options every export tool shares.
fn common_schema() -> serde_json::Map<String, Value> {
    let v = json!({
        "preset": { "type": "string", "description": "Start from an export preset (streaming, apple, cd, archive, mastering, mp3, web, broadcast, stems, loop, mono_reference); the other arguments override it" },
        "format": { "type": "string", "enum": ["wav", "flac", "mp3", "ogg", "opus"], "description": "Default from the path's extension, else wav. ogg is Ogg Vorbis; opus is always 48 kHz" },
        "bitrate_kbps": { "type": "integer", "description": "mp3 128-320 (default 320), ogg 96-320 (default 192), opus 64-256 (default 160)" },
        "wrap_tail": { "type": "boolean", "description": "Fold the tail onto the start so the file is exactly the range long (seamless loops)" },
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
    });
    v.as_object().unwrap().clone()
}

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "export_mix",
            description: "Export the mix to a WAV (16/24-bit or 32-bit float), FLAC (16/24), MP3, Ogg Vorbis or Opus file, optionally starting from a `preset`: render offline, optionally convert the sample rate, normalise to a peak or to a LUFS target under a true-peak ceiling (with a true-peak limiter), dither, tag (title, artist, album, ISRC, cover...). `path` is absolute or relative to the data directory, a file or a folder; the format's extension is added; default <data>/bounces/<project name>.<ext>. Not an edit. Returns the file (path, format, bit_depth, sample_rate, channels, seconds, bytes, gain_db, limited_db) and its loudness report: integrated_lufs, short_term_max_lufs, momentary_max_lufs, lra, true_peak_db, sample_peak_db, plr_db, short_term_lufs (once a second) and platforms (Spotify, Apple Music, YouTube, Amazon, Tidal, Deezer, SoundCloud, podcast, EBU R128, ATSC: the gain each applies and a verdict).",
            input_schema: || {
                let mut p = common_schema();
                p.insert("path".into(), json!({ "type": "string", "description": "File or folder; default <data>/bounces/<project name>.<ext>" }));
                json!({ "type": "object", "properties": p })
            },
            call: export_mix,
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
        Tool {
            name: "export_sections",
            description: "Export one file per marker section into a folder (`NN <marker>.<ext>`), each from its marker to the next (the last to the end of the song), with the options' tail. Same options as export_mix (range is ignored). `path` is the folder: absolute or relative to the data directory; default <data>/bounces/<project name> sections. Needs markers (add_marker). Not an edit. Returns each file as export_mix does.",
            input_schema: || {
                let mut p = common_schema();
                p.remove("range");
                p.remove("from");
                p.remove("to");
                p.insert("path".into(), json!({ "type": "string", "description": "The folder; default <data>/bounces/<project name> sections" }));
                json!({ "type": "object", "properties": p })
            },
            call: export_sections,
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

/// The export options the arguments ask for.
fn preset(args: &Value) -> Result<Option<studio_export::presets::Preset>, String> {
    match args::opt_str(args, "preset")? {
        None => Ok(None),
        Some(id) => studio_export::presets::preset(id)
            .map(Some)
            .ok_or_else(|| format!("no export preset {id:?}")),
    }
}

fn options(p: &Project, args: &Value, path: Option<&Path>) -> Result<ExportOptions, String> {
    let d = preset(args)?.map(|p| p.options).unwrap_or_default();
    let format = match enum_arg::<Format>(args, "format")? {
        Some(f) => f,
        None => path.and_then(Format::from_path).unwrap_or(d.format),
    };
    let bit_depth = match args.get("bit_depth") {
        Some(Value::Number(n)) if n.as_u64() == Some(16) => BitDepth::Int16,
        Some(Value::Number(n)) if n.as_u64() == Some(24) => BitDepth::Int24,
        Some(Value::Number(n)) if n.as_u64() == Some(32) => BitDepth::Float32,
        Some(Value::String(s)) if s == "32" => BitDepth::Float32,
        _ => enum_arg(args, "bit_depth")?.unwrap_or(d.bit_depth),
    };
    let bpb = beats_per_bar(p.time_signature);
    let range = match args::opt_str(args, "range")? {
        None => d.range,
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
        (None, None) => d.normalize,
    };
    let metadata: Metadata = match args.get("metadata") {
        None | Some(Value::Null) => d.metadata.clone(),
        Some(v) => serde_json::from_value(v.clone()).map_err(|e| format!("`metadata`: {e}"))?,
    };
    Ok(ExportOptions {
        range,
        format,
        bit_depth,
        sample_rate: args::opt_u64(args, "sample_rate")?.map_or(d.sample_rate, |r| r as u32),
        render_rate: args::opt_u64(args, "render_rate")?
            .map(|r| r as u32)
            .or(d.render_rate),
        bitrate_kbps: args::opt_u64(args, "bitrate_kbps")?
            .map(|r| r as u32)
            .or(d.bitrate_kbps),
        wrap_tail: args::bool_or(args, "wrap_tail", d.wrap_tail)?,
        dither: enum_arg::<Dither>(args, "dither")?.unwrap_or(d.dither),
        normalize,
        tail_seconds: args::f64_or(args, "tail_seconds", d.tail_seconds)?,
        channels: match args::opt_bool(args, "mono")? {
            Some(true) => Channels::Mono,
            Some(false) => Channels::Stereo,
            None => d.channels,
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

fn export_mix(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let given = path_arg(ctx, args)?;
    let p = ctx.session.project();
    let opts = options(p, args, given.as_deref())?;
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
    let p = ctx.session.project();
    let opts = options(p, args, None)?;
    let dir = given.unwrap_or_else(|| {
        data_dir(ctx)
            .join("bounces")
            .join(format!("{} stems", studio_export::file_stem(&p.name)))
    });
    let base = preset(args)?.and_then(|p| p.stems).unwrap_or_default();
    let stems = StemOptions {
        tracks: tracks_arg(p, args)?,
        master_fx: args::bool_or(args, "master_fx", base.master_fx)?,
        mix: args::bool_or(args, "mix", base.mix)?,
        same_gain_as_mix: args::bool_or(args, "same_gain_as_mix", base.same_gain_as_mix)?,
    };
    let files =
        studio_export::export_stems(p, &dir, &opts, &stems, Some(sample_dir(ctx)), &mut |_| true)
            .map_err(|e| e.to_string())?;
    note_render(ctx, "export_stems", &dir, &opts);
    Ok(json!({ "folder": dir, "files": files.iter().map(file_json).collect::<Vec<_>>() }))
}

fn export_sections(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let given = path_arg(ctx, args)?;
    let p = ctx.session.project();
    let opts = options(p, args, None)?;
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
    fn presets_lossy_formats_and_sections() {
        let mut s = song();
        let out = s.ok(
            "export_mix",
            json!({ "preset": "mp3", "tail_seconds": 0.2, "bitrate_kbps": 192 }),
        );
        let f = &out["file"];
        assert_eq!(f["format"], "mp3");
        assert_eq!(f["bitrate_kbps"], 192);
        assert_eq!(f["sample_rate"], 44_100);
        assert!(f["path"].as_str().unwrap().ends_with("Untitled.mp3"));
        assert!(s.call("export_mix", json!({ "preset": "nope" })).is_err());
        assert!(
            s.call("export_sections", json!({})).is_err(),
            "no markers yet"
        );
        s.ok(
            "execute",
            json!({ "commands": [
                { "type": "add_marker", "beat": 0, "name": "Intro" },
                { "type": "add_marker", "beat": 2, "name": "Drop" },
                // At the end of the song: no section, no file.
                { "type": "add_marker", "beat": 4, "name": "End" },
            ] }),
        );
        let out = s.ok(
            "export_sections",
            json!({ "format": "opus", "tail_seconds": 0 }),
        );
        let files = out["files"].as_array().unwrap();
        assert_eq!(files.len(), 2);
        assert!(files[1]["path"].as_str().unwrap().ends_with("02 Drop.opus"));
        assert_eq!(files[1]["sample_rate"], 48_000);
    }
}
