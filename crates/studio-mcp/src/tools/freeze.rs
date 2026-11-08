//! Track freeze: render a track's instrument, clips and effects to a WAV once and play that
//! instead of its devices (to save CPU, or to commit to a sound), and go back.

use crate::plan::{self, reply};
use crate::{resolve, Ctx, Tool};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use studio_core::{Command, Id, Project};

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "freeze_track",
            description: "Freeze a track: render its instrument, clips and effects (before its fader and pan, from the start to the end of the arrangement plus a 2 s tail) to a WAV in a `frozen/` folder next to the project, and play that instead of its devices. Saves CPU; its mix (volume, pan, sends, mute, solo) still applies. One undoable step; refreezing renders again. Returns the file.",
            input_schema: || track_schema("Track (id or name) to freeze"),
            call: freeze_track,
        },
        Tool {
            name: "unfreeze_track",
            description: "Unfreeze a track: it runs its devices again (the frozen WAV stays on disk). One undoable step; a track that is not frozen stays as it is.",
            input_schema: || track_schema("Track (id or name) to unfreeze"),
            call: unfreeze_track,
        },
    ]
}

fn track_schema(what: &str) -> Value {
    json!({ "type": "object", "properties": {
        "track": { "type": ["integer", "string"], "description": what },
    }, "required": ["track"] })
}

/// Sample rate of freeze renders.
pub const SAMPLE_RATE: f32 = 48_000.0;

/// Renders `track` of `project` with [`studio_engine::render_freeze`] (audio clips resolving
/// against `sample_dir`) and writes it to `<sample_dir>/frozen/`, under a name unique to the
/// project's `revision` so a refreeze never replaces a file an undo step still plays. Returns
/// the source to store in [`Command::FreezeTrack`]: `frozen/<file>.wav` relative to
/// `sample_dir` when `relative` (the project has a file, and the folder moves with it), else
/// the absolute path (an unsaved project, whose later save may land elsewhere). Blocking: run
/// it off the audio thread and outside the studio lock where there is one.
pub fn write_freeze(
    project: &Project,
    sample_dir: &Path,
    relative: bool,
    track: Id,
    revision: u64,
) -> Result<String, String> {
    let name = project
        .track(track)
        .map(|t| t.name.clone())
        .ok_or_else(|| format!("no track {track}"))?;
    let mut syncer = studio_engine::Syncer::new(SAMPLE_RATE);
    syncer
        .samples()
        .set_base_dir(Some(sample_dir.to_path_buf()));
    let audio = studio_engine::render_freeze(&mut syncer, project, track)
        .ok_or_else(|| format!("no track {track}"))?;
    let file = format!(
        "{}-{}-{track}-r{revision}.wav",
        studio_files::project::file_stem(&project.name),
        studio_files::project::file_stem(&name),
    );
    let dir = sample_dir.join("frozen");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = dir.join(&file);
    studio_engine::wav::write(&path, &audio).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(if relative {
        format!("frozen/{file}")
    } else {
        std::path::absolute(&path)
            .unwrap_or(path)
            .to_string_lossy()
            .into_owned()
    })
}

/// Where the open project's relative sample paths resolve, and whether it has a file.
fn sample_dir(ctx: &Ctx) -> (PathBuf, bool) {
    match ctx
        .host
        .as_ref()
        .and_then(|h| h.project_file())
        .and_then(|f| f.parent().map(Path::to_path_buf))
        .filter(|d| !d.as_os_str().is_empty())
    {
        Some(d) => (d, true),
        None => (crate::tools::files::data_dir(ctx).join("projects"), false),
    }
}

fn freeze_track(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let track = resolve::track_arg(ctx.session.project(), args, "track")?;
    let (dir, relative) = sample_dir(ctx);
    let source = write_freeze(
        ctx.session.project(),
        &dir,
        relative,
        track,
        ctx.session.revision(),
    )?;
    plan::run(
        ctx,
        vec![Command::FreezeTrack {
            track,
            source: source.clone(),
        }],
    )?;
    Ok(reply(
        ctx,
        json!({ "track": track, "frozen": true, "source": source }),
    ))
}

fn unfreeze_track(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let track = resolve::track_arg(ctx.session.project(), args, "track")?;
    plan::run(ctx, vec![Command::UnfreezeTrack { track }])?;
    Ok(reply(ctx, json!({ "track": track, "frozen": false })))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    #[test]
    fn freeze_writes_a_wav_and_undoes() {
        let mut s = Studio::new();
        let v = s.ok(
            "create_track",
            json!({ "name": "Lead", "instrument": "basic", "notes": "C4 E4 G4 C5" }),
        );
        let id = v["track"].as_u64().unwrap();
        let v = s.ok("freeze_track", json!({ "track": "Lead" }));
        let source = v["source"].as_str().unwrap().to_string();
        let path = std::path::Path::new(&source);
        assert!(
            path.is_absolute(),
            "an unsaved project stores an absolute path"
        );
        assert!(path.exists() && source.contains("/frozen/"), "{source}");
        let t = |s: &Studio| s.project().track(id).unwrap().frozen.clone();
        assert_eq!(t(&s), Some(source.clone()));
        // The render is the track itself: a frozen project still sounds.
        let r = s.ok("render_and_analyze", json!({ "seconds": 2.0 }));
        assert!(r["peak_db"].as_f64().unwrap() > -40.0, "{r}");

        s.ok("unfreeze_track", json!({ "track": id }));
        assert_eq!(t(&s), None);
        assert!(path.exists(), "unfreezing leaves the file");
        s.ok("undo", json!({}));
        assert_eq!(t(&s), Some(source));
        assert!(s.call("freeze_track", json!({ "track": "Nope" })).is_err());
    }
}
