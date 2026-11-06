//! Previous versions of a project file: every save keeps the version it replaces in a
//! `Backup` folder next to the file (the last ten). List them with what each holds, and restore
//! one as unsaved changes to the open file. Built on `studio_files::versions`.

use super::files::{current_file, data_dir, load};
use crate::{args, Ctx, Tool};
use serde_json::{json, Value};
use std::path::PathBuf;
use studio_core::Source;
use studio_files::{project as doc, versions};

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "list_versions",
            description: "The previous versions of a project file, newest first: each save keeps the version it replaces in a Backup folder next to the file (the last ten). Each is {path, at (unix seconds it was replaced), summary {name, tempo_bpm, time_signature, tracks, clips, length_beats, duration_secs, thumbnail}}. `file` defaults to the open project's file. Pass a `path` to restore_version.",
            input_schema: || json!({ "type": "object", "properties": {
                "file": { "type": "string", "description": "A project file; default the open one" },
            } }),
            call: list_versions,
        },
        Tool {
            name: "restore_version",
            description: "Open a previous version of the open project's file (a path from list_versions) as the current project: it replaces the session like open_project (undo history is cleared; unsaved changes of the replaced project are autosaved first, `previous_autosave`) and stays unsaved, belonging to the same file, so save_project writes it back and keeps the version it replaces as a backup. Returns name, tracks and revision.",
            input_schema: || json!({ "type": "object", "properties": {
                "path": { "type": "string", "description": "The backup's path, from list_versions" },
            }, "required": ["path"] }),
            call: restore_version,
        },
    ]
}

fn file_arg(ctx: &Ctx, args: &Value) -> Result<PathBuf, String> {
    match args::opt_str(args, "file")?.filter(|p| !p.trim().is_empty()) {
        Some(p) => {
            let p = PathBuf::from(p.trim());
            Ok(if p.is_absolute() {
                p
            } else {
                data_dir(ctx).join("projects").join(p)
            })
        }
        None => current_file(ctx)
            .ok_or_else(|| "the project has no file yet, so no versions; pass `file`".to_string()),
    }
}

fn list_versions(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let file = doc::with_extension(&file_arg(ctx, args)?);
    Ok(json!({ "file": file, "versions": versions::versions(&file) }))
}

fn restore_version(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let file = current_file(ctx).ok_or("the project has no file yet, so no versions")?;
    let backup = PathBuf::from(args::str(args, "path")?.trim());
    if !versions::is_version_of(&file, &backup) {
        return Err(format!(
            "{} is not a previous version of {}; list_versions shows them",
            backup.display(),
            file.display()
        ));
    }
    let project = doc::open(&backup).map_err(|e| e.to_string())?;
    let previous = load(ctx, project, Some(&file))?;
    let revision = ctx.session.revision();
    if let Some(host) = ctx.host.as_mut() {
        host.set_project_file(Some(file.clone()), revision.wrapping_sub(1));
    }
    let actor = ctx.actor.clone();
    ctx.session.note_event(
        &actor,
        Source::Mcp,
        "version_restored",
        json!({ "backup": backup }),
    );
    let p = ctx.session.project();
    Ok(json!({
        "name": p.name,
        "file": file,
        "tempo_bpm": p.tempo_bpm,
        "tracks": p.tracks.iter().map(|t| json!({ "id": t.id, "name": t.name })).collect::<Vec<_>>(),
        "previous_autosave": previous,
        "revision": revision,
        "saved": false,
    }))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    #[test]
    fn a_save_keeps_the_old_version_and_restore_brings_it_back_unsaved() {
        let mut s = Studio::new();
        s.host = Some(crate::testing::FakeHost::default());
        s.ok(
            "new_project",
            json!({ "name": "Versions", "tempo_bpm": 90 }),
        );
        s.ok("save_project", json!({}));
        s.ok("set_song", json!({ "tempo": 128 }));
        s.ok("save_project", json!({}));
        let list = s.ok("list_versions", json!({}));
        let versions = list["versions"].as_array().unwrap();
        assert_eq!(versions.len(), 1, "{list}");
        assert_eq!(versions[0]["summary"]["tempo_bpm"], 90.0);

        let back = s.ok("restore_version", json!({ "path": versions[0]["path"] }));
        assert_eq!(back["tempo_bpm"], 90.0);
        assert_eq!(back["saved"], false);
        assert_eq!(s.project().tempo_bpm, 90.0);
        assert!(s
            .call("restore_version", json!({ "path": list["file"] }))
            .is_err());
    }
}
