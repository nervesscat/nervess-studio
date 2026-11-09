//! Project interchange with other DAWs: DAWproject (`.dawproject`, Bitwig, Studio One, Cubase
//! and others) import and export, other DAWs' projects in (`import_project_file`: FL Studio
//! `.flp`), MusicXML scores in and out (`.musicxml`, compressed `.mxl`). Built on `studio_files`.
//!
//! The import runs as commands, one undo step: into an empty project it brings the whole
//! song (name, tempo map, time signature, markers, master), into a project with content just
//! the tracks and clips. Embedded audio is unpacked into `<data>/imports/<name> <time>/`.

use crate::notation::{beats_per_bar, position_arg};
use crate::plan::{self, reply};
use crate::{args, resolve, Ctx, Tool};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use studio_core::Source;
use studio_files::dawproject::{self, ImportOptions};
use studio_files::{interchange, musicxml};

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "import_dawproject",
            description: "Import a DAWproject file (.dawproject, the open format of Bitwig, Studio One, Cubase and others) as one undoable step: its tracks (groups nest, effect channels become return tracks), mixer (volume, pan, mute, solo, sends), instruments and effects (nervess devices exactly; CLAP/VST3 plugins by id with their saved state; generic compressor, gate and limiter mapped onto fx.compressor/fx.gate/fx.limiter), MIDI and audio clips (offsets, fades, loops unrolled), and, when the project is empty (or `whole_project` is true), the name, tempo, tempo changes, time signature, markers and master. `path` is absolute or relative to the data directory. `at` shifts the clips (beats or \"bar.beat\"). Returns the counts, the plugins the file uses, the folder the audio was unpacked to, and `warnings` for what could not be brought over (automation, per-note expression, time-stretched audio, unknown devices).",
            input_schema: || json!({ "type": "object", "properties": {
                "path": { "type": "string", "description": "The .dawproject file: absolute or relative to the data directory" },
                "at": { "type": ["number", "string"], "description": "Where the clips start: beats or \"bar.beat\"; default 0" },
                "whole_project": { "type": "boolean", "description": "Take name, tempo, markers and master too; default when the project is empty" },
            }, "required": ["path"] }),
            call: import_dawproject,
        },
        Tool {
            name: "export_dawproject",
            description: "Write the project as a DAWproject file (.dawproject) that Bitwig, Studio One, Cubase and other DAWs open: tracks, groups, returns, mixer and sends, devices (nervess devices with their parameters and full settings; plugins with their state), MIDI and audio clips with the audio files embedded, tempo map, time signature and markers. `path` is absolute or relative to the data directory, \".dawproject\" added when it has no extension; default <data>/exports/<project name>.dawproject (overwritten). Not an edit. Returns the path, the counts, audio sources that could not be found, and warnings (e.g. clip gain, which the format lacks).",
            input_schema: || json!({ "type": "object", "properties": {
                "path": { "type": "string", "description": "Where to write; default <data>/exports/<project name>.dawproject" },
            } }),
            call: export_dawproject,
        },
        Tool {
            name: "import_project_file",
            description: "Import another DAW's project file as one undoable step, its format from the extension: .dawproject (Bitwig, Studio One, Cubase; as import_dawproject) or .flp (FL Studio: channels with notes on the playlist become instrument tracks, placed patterns become MIDI clips per channel, audio clips come along, with tempo, time signature and playlist markers; FL plugins, the mixer and automation clips are reported, not brought over) or .als (an Ableton Live set) or .rpp (a REAPER project: positions in seconds through its tempo map, folders as groups) or .musicxml / .mxl (a score from MuseScore, Sibelius, Dorico or Finale: one instrument track and one MIDI clip per part, with its key, tempo and rehearsal marks). Into an empty project (or with `whole_project`) it also takes the name, tempo and markers. `path` is absolute or relative to the data directory; `at` shifts the clips (beats or \"bar.beat\"). Returns the format, the application that saved it, counts, the new tracks, plugins used and `warnings`.",
            input_schema: || json!({ "type": "object", "properties": {
                "path": { "type": "string", "description": "The project file: absolute or relative to the data directory" },
                "at": { "type": ["number", "string"], "description": "Where the clips start: beats or \"bar.beat\"; default 0" },
                "whole_project": { "type": "boolean", "description": "Take name, tempo and markers too; default when the project is empty" },
            }, "required": ["path"] }),
            call: import_project_file,
        },
        Tool {
            name: "export_musicxml",
            description: "Write the project's MIDI clips as a MusicXML score (.musicxml) for MuseScore, Sibelius, Dorico or Finale: one part per instrument track (or `tracks`), the time signature, tempo changes as metronome marks, markers as rehearsal marks; notes quantised to `grid` steps a quarter (4 = sixteenths, default; 8 = thirty-seconds), tied across barlines, chords, up to four voices. `path` is absolute or relative to the data directory, \".musicxml\" added when it has no extension; default <data>/exports/<project name>.musicxml (overwritten). Not an edit. Returns the path and the parts, measures and notes written.",
            input_schema: || json!({ "type": "object", "properties": {
                "path": { "type": "string", "description": "Where to write; default <data>/exports/<project name>.musicxml" },
                "tracks": { "type": "array", "items": { "type": ["integer", "string"] }, "description": "Track ids or names; default every instrument track with notes" },
                "grid": { "type": "integer", "description": "Grid steps per quarter note, 1..32; default 4" },
            } }),
            call: export_musicxml,
        },
    ]
}

fn data_dir(ctx: &Ctx) -> PathBuf {
    std::path::absolute(&ctx.data_dir).unwrap_or_else(|_| ctx.data_dir.clone())
}

fn resolve_path(ctx: &Ctx, p: &str) -> Result<PathBuf, String> {
    let p = p.trim();
    if p.is_empty() {
        return Err("an empty path".into());
    }
    let p = Path::new(p);
    Ok(if p.is_absolute() {
        p.to_path_buf()
    } else {
        data_dir(ctx).join(p)
    })
}

/// Where relative audio sources resolve: next to the open project's file, else
/// `<data>/projects`.
fn sample_dir(ctx: &Ctx) -> PathBuf {
    ctx.host
        .as_ref()
        .and_then(|h| h.project_file())
        .and_then(|f| f.parent().map(Path::to_path_buf))
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or_else(|| data_dir(ctx).join("projects"))
}

fn import_dawproject(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let path = resolve_path(ctx, args::str(args, "path")?)?;
    if !path.is_file() {
        return Err(format!("no file at {}", path.display()));
    }
    let p = ctx.session.project();
    let at = position_arg(args, "at", beats_per_bar(p.time_signature))?
        .unwrap_or(0.0)
        .max(0.0);
    let stem = path
        .file_stem()
        .map_or("import".into(), |s| s.to_string_lossy().into_owned());
    let audio_dir = dawproject::import_dir(&data_dir(ctx), &stem);
    let opts = ImportOptions {
        audio_dir: audio_dir.clone(),
        base_dir: None,
        at,
        whole_project: args::opt_bool(args, "whole_project")?,
    };
    let imported = dawproject::import_file(p, &path, &opts).map_err(|e| e.to_string())?;
    let before: Vec<_> = p.tracks.iter().map(|t| t.id).collect();
    plan::run(ctx, imported.commands)?;
    let p = ctx.session.project();
    let tracks: Vec<Value> = p
        .tracks
        .iter()
        .filter(|t| !before.contains(&t.id))
        .map(|t| json!({ "id": t.id, "name": t.name, "kind": t.kind }))
        .collect();
    Ok(reply(
        ctx,
        json!({
            "path": path,
            "application": imported.application,
            "name": imported.name,
            "tempo_bpm": imported.tempo_bpm,
            "tracks": tracks,
            "clips": imported.clips,
            "notes": imported.notes,
            "length_beats": imported.length_beats,
            "plugins": imported.plugins,
            "audio_dir": (!imported.audio_files.is_empty()).then_some(audio_dir),
            "audio_files": imported.audio_files.len(),
            "warnings": imported.warnings,
        }),
    ))
}

fn export_dawproject(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let path = match args::opt_str(args, "path")?.filter(|s| !s.trim().is_empty()) {
        Some(s) => resolve_path(ctx, s)?,
        None => data_dir(ctx).join(format!(
            "exports/{}.{}",
            studio_files::project::file_stem(&p.name),
            dawproject::EXTENSION
        )),
    };
    let path = if path.extension().is_none() {
        path.with_extension(dawproject::EXTENSION)
    } else {
        path
    };
    let base = sample_dir(ctx);
    let report = dawproject::export_file(ctx.session.project(), Some(&base), &path)
        .map_err(|e| e.to_string())?;
    let actor = ctx.actor.clone();
    ctx.session.note_event(
        &actor,
        Source::Mcp,
        "export_dawproject",
        json!({ "path": path }),
    );
    let mut out = serde_json::to_value(&report).unwrap_or_default();
    out["path"] = json!(path);
    Ok(out)
}

fn import_project_file(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let path = resolve_path(ctx, args::str(args, "path")?)?;
    if !path.is_file() {
        return Err(format!("no file at {}", path.display()));
    }
    let p = ctx.session.project();
    let at = position_arg(args, "at", beats_per_bar(p.time_signature))?
        .unwrap_or(0.0)
        .max(0.0);
    let stem = path
        .file_stem()
        .map_or("import".into(), |s| s.to_string_lossy().into_owned());
    let opts = interchange::Options {
        at,
        whole_project: args::opt_bool(args, "whole_project")?,
        base_dir: None,
        audio_dir: dawproject::import_dir(&data_dir(ctx), &stem),
    };
    let summary = interchange::import_file(p, &path, &opts).map_err(|e| e.to_string())?;
    let before: Vec<_> = p.tracks.iter().map(|t| t.id).collect();
    plan::run(ctx, summary.commands.clone())?;
    let p = ctx.session.project();
    let tracks: Vec<Value> = p
        .tracks
        .iter()
        .filter(|t| !before.contains(&t.id))
        .map(|t| json!({ "id": t.id, "name": t.name, "kind": t.kind }))
        .collect();
    let mut out = serde_json::to_value(&summary).unwrap_or_default();
    out["path"] = json!(path);
    out["tracks"] = json!(tracks);
    Ok(reply(ctx, out))
}

fn export_musicxml(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let path = match args::opt_str(args, "path")?.filter(|s| !s.trim().is_empty()) {
        Some(s) => resolve_path(ctx, s)?,
        None => data_dir(ctx).join(format!(
            "exports/{}.{}",
            studio_files::project::file_stem(&p.name),
            musicxml::EXTENSION
        )),
    };
    let path = if path.extension().is_none() {
        path.with_extension(musicxml::EXTENSION)
    } else {
        path
    };
    let tracks = match args.get("tracks") {
        None | Some(Value::Null) => None,
        Some(Value::Array(items)) => Some(
            items
                .iter()
                .map(|v| resolve::track(p, v))
                .collect::<Result<Vec<_>, _>>()?,
        ),
        Some(v) => Some(vec![resolve::track(p, v)?]),
    };
    let grid = match args.get("grid").and_then(Value::as_u64) {
        Some(g) if (1..=32).contains(&g) => g as u32,
        Some(g) => return Err(format!("grid {g}: give 1..32 steps a quarter note")),
        None => 4,
    };
    let opts = musicxml::ExportOptions { tracks, grid };
    let report = musicxml::export_file(p, &opts, &path).map_err(|e| e.to_string())?;
    let actor = ctx.actor.clone();
    ctx.session.note_event(
        &actor,
        Source::Mcp,
        "export_musicxml",
        json!({ "path": path }),
    );
    let mut out = serde_json::to_value(&report).unwrap_or_default();
    out["path"] = json!(path);
    if report.notes == 0 {
        out["warning"] = json!("no notes were written: the chosen tracks have no MIDI notes");
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_core::{Actor, Command, Session, TrackKind};

    #[test]
    fn export_then_import_through_the_tools() {
        let dir =
            std::env::temp_dir().join(format!("nervess-mcp-dawproject-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut session = Session::new(studio_core::Project::default());
        session
            .execute_batch(
                &Actor::human(),
                Source::Script,
                vec![
                    Command::SetTempo { bpm: 101.0 },
                    Command::AddTrack {
                        name: "Keys".into(),
                        kind: TrackKind::Instrument,
                        color: None,
                        index: None,
                    },
                ],
            )
            .unwrap();
        let mut ctx = Ctx::new(&mut session, Actor::human(), dir.clone());
        let out = export_dawproject(&mut ctx, &json!({ "path": "song" })).unwrap();
        let file = dir.join("song.dawproject");
        assert_eq!(out["path"], json!(file));
        assert!(file.is_file());

        let mut fresh = Session::new(studio_core::Project::default());
        let mut ctx = Ctx::new(&mut fresh, Actor::human(), dir.clone());
        let out = import_dawproject(&mut ctx, &json!({ "path": "song.dawproject" })).unwrap();
        assert_eq!(out["tracks"][0]["name"], "Keys");
        assert_eq!(out["tempo_bpm"], 101.0);
        assert_eq!(fresh.project().tempo_bpm, 101.0);
        // One undo step takes it all back.
        assert!(fresh.undo(&Actor::human(), Source::Script));
        assert!(fresh.project().tracks.is_empty());
        assert!(import_dawproject(
            &mut Ctx::new(&mut fresh, Actor::human(), dir.clone()),
            &json!({ "path": "missing.dawproject" })
        )
        .is_err());
        // The generic entry point reads it too, and the score export writes one.
        let mut other = Session::new(studio_core::Project::default());
        let mut ctx = Ctx::new(&mut other, Actor::human(), dir.clone());
        let out = import_project_file(&mut ctx, &json!({ "path": "song.dawproject" })).unwrap();
        assert_eq!(out["format"], "daw_project");
        assert_eq!(out["tracks"][0]["name"], "Keys");
        let out = export_musicxml(&mut ctx, &json!({ "path": "score", "grid": 8 })).unwrap();
        assert!(out["path"].as_str().unwrap().ends_with("score.musicxml"));
        assert!(out["warning"].is_string(), "no notes in that project");
        assert!(export_musicxml(&mut ctx, &json!({ "grid": 99 })).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
