//! Unsaved work and autosave: what a crash or an unsaved quit left in `<data>/autosave`, getting
//! it back or letting it go, and how often the studio autosaves. Built on
//! `studio_files::recovery`.
//!
//! Recovering replaces the session like open_project (a load, not an edit) and leaves the
//! project unsaved, belonging to the file it was autosaved from.

use super::files::{data_dir, load};
use crate::{args, Ctx, Tool};
use serde_json::{json, Value};
use std::path::PathBuf;
use studio_core::Source;
use studio_files::{project as doc, recovery};

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "list_unsaved_work",
            description: "Work the studio autosaved but nobody saved: autosaves newer than their project file (or of projects never saved), newest first, each {autosave (path), source (the project file it belongs to, or null), name, at and saved_at (unix seconds), tracks, clips}. `crashed` is {pid, started} when the last session did not stop cleanly (the human has not dealt with it yet), else null. Pass an `autosave` to recover_unsaved_work or discard_unsaved_work.",
            input_schema: || json!({ "type": "object", "properties": {} }),
            call: list_unsaved_work,
        },
        Tool {
            name: "recover_unsaved_work",
            description: "Open an autosave from list_unsaved_work as the current project. Like open_project this replaces the session and clears undo history (the replaced project, if not empty, is autosaved first: `previous_autosave`). The recovered project belongs to its original file but counts as unsaved: save_project writes it there. Returns its name, file, tracks and revision.",
            input_schema: || json!({ "type": "object", "properties": {
                "autosave": { "type": "string", "description": "The autosave's path, from list_unsaved_work" },
            }, "required": ["autosave"] }),
            call: recover_unsaved_work,
        },
        Tool {
            name: "discard_unsaved_work",
            description: "Delete an autosave from list_unsaved_work (or, without `autosave`, all of them): that work is gone for good, so only on the human's say-so. Project files are never touched. Returns what is left, as list_unsaved_work.",
            input_schema: || json!({ "type": "object", "properties": {
                "autosave": { "type": "string", "description": "The autosave's path; omit for all" },
            } }),
            call: discard_unsaved_work,
        },
        Tool {
            name: "autosave_settings",
            description: "How often the studio autosaves the open project while it has unsaved changes: `interval_secs` (at most this long between autosaves, 1-3600), `idle_secs` (this long after the last edit; 0 for interval only) and `enabled`; plus `backups_keep`, how many previous versions each save keeps next to the project (0-100, 0: none). Pass any of them to change them (kept for later sessions); returns the settings in effect.",
            input_schema: || json!({ "type": "object", "properties": {
                "enabled": { "type": "boolean" },
                "interval_secs": { "type": "integer", "minimum": 1, "maximum": 3600 },
                "idle_secs": { "type": "integer", "minimum": 0, "maximum": 3600 },
                "backups_keep": { "type": "integer", "minimum": 0, "maximum": 100 },
            } }),
            call: autosave_settings,
        },
    ]
}

fn unsaved_json(ctx: &Ctx) -> Value {
    let data = data_dir(ctx);
    json!({
        "items": recovery::unsaved_work(&data),
        "crashed": recovery::crashed(&data),
    })
}

fn list_unsaved_work(ctx: &mut Ctx, _: &Value) -> Result<Value, String> {
    Ok(unsaved_json(ctx))
}

fn autosave_arg(ctx: &Ctx, args: &Value) -> Result<Option<PathBuf>, String> {
    let Some(p) = args::opt_str(args, "autosave")?.filter(|p| !p.trim().is_empty()) else {
        return Ok(None);
    };
    let data = data_dir(ctx);
    let mut path = PathBuf::from(p.trim());
    if !path.is_absolute() {
        path = data.join(path);
    }
    if !recovery::is_autosave(&data, &path) {
        return Err(format!(
            "{} is not an autosave of this studio; list_unsaved_work shows them",
            path.display()
        ));
    }
    Ok(Some(path))
}

fn recover_unsaved_work(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let auto = autosave_arg(ctx, args)?.ok_or("autosave is required")?;
    let project = doc::open(&auto).map_err(|e| e.to_string())?;
    let source = recovery::meta(&auto).and_then(|m| m.source);
    let previous = load(ctx, project, source.as_deref())?;
    // Unsaved: saved one revision before the one it is at.
    let revision = ctx.session.revision();
    if let Some(host) = ctx.host.as_mut() {
        host.set_project_file(source.clone(), revision.wrapping_sub(1));
    }
    recovery::dismiss_crash(&data_dir(ctx));
    let actor = ctx.actor.clone();
    ctx.session.note_event(
        &actor,
        Source::Mcp,
        "unsaved_work_recovered",
        json!({ "autosave": auto }),
    );
    let p = ctx.session.project();
    Ok(json!({
        "name": p.name,
        "file": source,
        "tracks": p.tracks.iter().map(|t| json!({ "id": t.id, "name": t.name })).collect::<Vec<_>>(),
        "clips": p.clips.len(),
        "previous_autosave": previous,
        "revision": ctx.session.revision(),
        "saved": false,
    }))
}

fn discard_unsaved_work(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let data = data_dir(ctx);
    let targets = match autosave_arg(ctx, args)? {
        Some(p) => vec![p],
        None => recovery::unsaved_work(&data)
            .into_iter()
            .map(|u| u.autosave)
            .collect(),
    };
    for t in &targets {
        recovery::discard(&data, t).map_err(|e| e.to_string())?;
    }
    if recovery::unsaved_work(&data).is_empty() {
        recovery::dismiss_crash(&data);
    }
    let actor = ctx.actor.clone();
    ctx.session.note_event(
        &actor,
        Source::Mcp,
        "unsaved_work_discarded",
        json!({ "autosaves": targets }),
    );
    Ok(unsaved_json(ctx))
}

fn autosave_settings(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let data = data_dir(ctx);
    let cur = recovery::load_settings(&data);
    let changed = ["enabled", "interval_secs", "idle_secs", "backups_keep"]
        .iter()
        .any(|k| args::has(args, k));
    if !changed {
        return Ok(json!(cur));
    }
    let next = recovery::Settings {
        enabled: args::opt_bool(args, "enabled")?.unwrap_or(cur.enabled),
        interval_secs: args::opt_u64(args, "interval_secs")?.unwrap_or(cur.interval_secs),
        idle_secs: args::opt_u64(args, "idle_secs")?.unwrap_or(cur.idle_secs),
        backups_keep: args::opt_u64(args, "backups_keep")?.map_or(cur.backups_keep, |n| n as usize),
    };
    let s = recovery::save_settings(&data, next).map_err(|e| e.to_string())?;
    Ok(json!(s))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    #[test]
    fn autosaved_work_is_listed_recovered_unsaved_then_discarded() {
        let mut s = Studio::new();
        s.ok("new_project", json!({ "name": "Lost Song" }));
        s.ok(
            "create_track",
            json!({ "name": "Keys", "instrument": "basic" }),
        );
        // Starting another project autosaves this one: unsaved work, never saved to a file.
        s.ok("new_project", json!({ "name": "Next" }));
        let list = s.ok("list_unsaved_work", json!({}));
        let items = list["items"].as_array().unwrap();
        assert_eq!(items.len(), 1, "{list}");
        assert_eq!(items[0]["name"], "Lost Song");
        assert_eq!(items[0]["tracks"], 1);
        assert!(items[0]["source"].is_null());

        let auto = items[0]["autosave"].clone();
        let back = s.ok("recover_unsaved_work", json!({ "autosave": auto }));
        assert_eq!(back["name"], "Lost Song");
        assert_eq!(back["saved"], false);
        assert_eq!(s.project().tracks.len(), 1);

        assert!(s
            .call("discard_unsaved_work", json!({ "autosave": "/etc/passwd" }))
            .is_err());
        let left = s.ok("discard_unsaved_work", json!({}));
        assert_eq!(left["items"], json!([]));
    }

    #[test]
    fn autosave_settings_read_and_change() {
        let mut s = Studio::new();
        let cur = s.ok("autosave_settings", json!({}));
        assert_eq!(cur["enabled"], true);
        let next = s.ok(
            "autosave_settings",
            json!({ "enabled": false, "idle_secs": 30 }),
        );
        assert_eq!(next["enabled"], false);
        if std::env::var("NERVESS_AUTOSAVE_IDLE").is_err() {
            assert_eq!(next["idle_secs"], 30);
        }
        assert_eq!(s.ok("autosave_settings", json!({}))["enabled"], false);
    }
}
