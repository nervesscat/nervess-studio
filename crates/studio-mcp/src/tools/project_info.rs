//! The song's credits and notes (`Project::info`): artist, genre, key, free notes and tags.
//! They say nothing about the sound; a human reads them, and an agent can keep its to-do list
//! for the song there.

use crate::plan::{self, reply};
use crate::{args, Ctx, Tool};
use serde_json::{json, Value};
use studio_core::Command;

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "get_project_info",
            description: "The song's name, credits and notes: {name, artist, genre, key, notes, tags, tempo_bpm, time_signature}. `key` and `genre` are as the human wrote them (not analysed); `notes` is free text (ideas, lyrics, to-dos).",
            input_schema: || json!({ "type": "object", "properties": {} }),
            call: get_project_info,
        },
        Tool {
            name: "set_project_info",
            description: "Change the song's credits and notes in one undo step: each field given replaces that field (trimmed; \"\" clears it), fields left out stay. `tags` replaces the list. `append_notes` adds a line to the end of the notes instead of replacing them. Fields up to 200 characters, notes up to 64 KB, at most 32 tags. Returns the info and the revision.",
            input_schema: || json!({ "type": "object", "properties": {
                "name": { "type": "string", "description": "The project's name" },
                "artist": { "type": "string" },
                "genre": { "type": "string" },
                "key": { "type": "string", "description": "e.g. \"F minor\"" },
                "notes": { "type": "string" },
                "append_notes": { "type": "string", "description": "A line added to the end of the notes" },
                "tags": { "type": "array", "items": { "type": "string" } },
            } }),
            call: set_project_info,
        },
    ]
}

fn info_json(ctx: &Ctx) -> Value {
    let p = ctx.session.project();
    json!({
        "name": p.name,
        "artist": p.info.artist,
        "genre": p.info.genre,
        "key": p.info.key,
        "notes": p.info.notes,
        "tags": p.info.tags,
        "tempo_bpm": p.tempo_bpm,
        "time_signature": [p.time_signature.0, p.time_signature.1],
    })
}

fn get_project_info(ctx: &mut Ctx, _: &Value) -> Result<Value, String> {
    Ok(info_json(ctx))
}

fn set_project_info(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let s = |k: &str| -> Result<Option<String>, String> {
        Ok(args::opt_str(args, k)?.map(str::to_string))
    };
    let mut notes = s("notes")?;
    if let Some(line) = s("append_notes")?.filter(|l| !l.trim().is_empty()) {
        let base = notes.unwrap_or_else(|| ctx.session.project().info.notes.clone());
        notes = Some(if base.trim().is_empty() {
            line
        } else {
            format!("{}\n{line}", base.trim_end())
        });
    }
    let tags: Option<Vec<String>> = args::opt(args, "tags")?;
    let mut commands = Vec::new();
    if let Some(name) = s("name")?.filter(|n| !n.trim().is_empty()) {
        commands.push(Command::SetProjectName {
            name: name.trim().into(),
        });
    }
    let info = Command::SetProjectInfo {
        artist: s("artist")?,
        genre: s("genre")?,
        key: s("key")?,
        notes,
        tags,
    };
    if info
        != (Command::SetProjectInfo {
            artist: None,
            genre: None,
            key: None,
            notes: None,
            tags: None,
        })
    {
        commands.push(info);
    }
    if commands.is_empty() {
        return Err(
            "nothing to change: give name, artist, genre, key, notes, append_notes or tags".into(),
        );
    }
    plan::run(ctx, commands)?;
    let v = info_json(ctx);
    Ok(reply(ctx, v))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    #[test]
    fn info_is_set_appended_and_undone() {
        let mut s = Studio::new();
        let v = s.ok(
            "set_project_info",
            json!({ "name": "Rain", "artist": "Nerve", "key": "F minor", "tags": ["lofi", "rain"] }),
        );
        assert_eq!(v["name"], "Rain");
        assert_eq!(v["artist"], "Nerve");
        s.ok(
            "set_project_info",
            json!({ "append_notes": "louder snare" }),
        );
        let v = s.ok(
            "set_project_info",
            json!({ "append_notes": "shorter intro" }),
        );
        assert_eq!(v["notes"], "louder snare\nshorter intro");
        assert_eq!(v["tags"], json!(["lofi", "rain"]));
        assert!(s.call("set_project_info", json!({})).is_err());
        s.ok("undo", json!({}));
        assert_eq!(s.ok("get_project_info", json!({}))["notes"], "louder snare");
    }
}
