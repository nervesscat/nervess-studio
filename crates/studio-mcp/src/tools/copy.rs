//! Save a copy of the project elsewhere without switching to it, and revert to the saved file.

use super::files::{current_file, load, project_path};
use crate::{args, Ctx, Tool};
use serde_json::{json, Value};
use studio_core::Source;
use studio_files::project as doc;

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "save_copy",
            description: "Write the project to another file (a snapshot, a version to send) and stay on the open one: the studio's file, its unsaved mark and the recent list do not change. `path` as for save_project (a bare name goes in <data>/projects; \".nervess\" added). Returns the path written.",
            input_schema: || json!({ "type": "object", "properties": {
                "path": { "type": "string" },
            }, "required": ["path"] }),
            call: save_copy,
        },
        Tool {
            name: "revert_project",
            description: "Open the project's file again, dropping every change since it was last saved (they are autosaved first: `previous_autosave`). Like open_project it clears undo history. Only on the human's say-so. Returns name, tracks and revision.",
            input_schema: || json!({ "type": "object", "properties": {} }),
            call: revert_project,
        },
    ]
}

fn save_copy(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let path = doc::with_extension(&project_path(ctx, args::str(args, "path")?)?);
    if current_file(ctx).as_deref() == Some(path.as_path()) {
        return Err("that is the project's own file: use save_project".into());
    }
    let written = doc::save(&path, ctx.session.project()).map_err(|e| e.to_string())?;
    let actor = ctx.actor.clone();
    ctx.session.note_event(
        &actor,
        Source::Mcp,
        "project_copy_saved",
        json!({ "path": written }),
    );
    Ok(json!({ "path": written }))
}

fn revert_project(ctx: &mut Ctx, _: &Value) -> Result<Value, String> {
    let file = current_file(ctx).ok_or("the project has no file to go back to")?;
    let project = doc::open(&file).map_err(|e| e.to_string())?;
    let previous = load(ctx, project, Some(&file))?;
    let actor = ctx.actor.clone();
    ctx.session.note_event(
        &actor,
        Source::Mcp,
        "project_reverted",
        json!({ "path": file }),
    );
    let p = ctx.session.project();
    Ok(json!({
        "name": p.name,
        "file": file,
        "tracks": p.tracks.iter().map(|t| json!({ "id": t.id, "name": t.name })).collect::<Vec<_>>(),
        "previous_autosave": previous,
        "revision": ctx.session.revision(),
    }))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    #[test]
    fn a_copy_leaves_the_open_file_and_revert_drops_the_changes() {
        let mut s = Studio::new();
        s.host = Some(crate::testing::FakeHost::default());
        s.ok("new_project", json!({ "name": "Original" }));
        let saved = s.ok("save_project", json!({}));
        s.ok(
            "create_track",
            json!({ "name": "Lead", "instrument": "basic" }),
        );
        let copy = s.ok("save_copy", json!({ "path": "Snapshot" }));
        assert!(copy["path"].as_str().unwrap().ends_with("Snapshot.nervess"));
        assert!(s
            .call("save_copy", json!({ "path": saved["path"] }))
            .is_err());
        let list = s.ok("list_projects", json!({}));
        assert_eq!(list["current"], saved["path"], "still on the original");

        let back = s.ok("revert_project", json!({}));
        assert_eq!(back["tracks"], json!([]));
        assert!(
            back["previous_autosave"].is_string(),
            "the dropped changes are autosaved"
        );
        assert_eq!(s.project().tracks.len(), 0);
    }
}
