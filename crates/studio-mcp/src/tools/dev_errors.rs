//! Dev tools: the dev error log (warnings, errors and panics the studio raised, and the UI's)
//! and the action-log entries around each one. For debugging the studio, not for editing a song.

use crate::{Ctx, Tool};
use serde_json::{json, Value};
use studio_errors::query::{self, Filter};

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "dev_errors",
            description: "DEV TOOL: the studio's error log (warnings, errors, panics, audio-thread and plugin-host problems, UI errors), grouped by fingerprint with counts, most recent first. Filter with since (unix ms), level (warn, error, panic), source (server, engine, audio-thread, host, mcp, files, ui, desktop, other). Pass ungrouped=true for the records themselves, oldest first. Each group's last_id goes to dev_error_context.",
            input_schema: || {
                json!({
                    "type": "object",
                    "properties": {
                        "since": { "type": "integer", "description": "Only records at or after this unix time in ms" },
                        "level": { "type": "string", "enum": ["warn", "error", "panic"] },
                        "source": { "type": "string" },
                        "limit": { "type": "integer", "description": "The newest this many records to group (default 200, max 1000)" },
                        "ungrouped": { "type": "boolean", "description": "Return the records, not the groups" }
                    }
                })
            },
            call: list,
        },
        Tool {
            name: "dev_error_context",
            description: "DEV TOOL: one error from dev_errors (by its id) with the action-log entries just before and after it, so you can see what the human or an agent did in the moments before it failed. Returns {error, action_seq, action_paused, actions}; when the action log was paused then, nothing after action_seq was recorded.",
            input_schema: || {
                json!({
                    "type": "object",
                    "properties": {
                        "id": { "type": "string", "description": "The error's id, from dev_errors" },
                        "before": { "type": "integer", "description": "Action-log entries before it (default 5)" },
                        "after": { "type": "integer", "description": "Action-log entries after it (default 5)" }
                    },
                    "required": ["id"]
                })
            },
            call: context,
        },
        Tool {
            name: "dev_errors_clear",
            description: "DEV TOOL: delete the studio's error log (and its rotated files), to start a clean debugging run. The action log is not touched.",
            input_schema: || json!({ "type": "object", "properties": {} }),
            call: clear,
        },
    ]
}

fn path(ctx: &Ctx) -> std::path::PathBuf {
    query::default_path(&ctx.data_dir)
}

fn list(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let filter = Filter {
        since_ms: args.get("since").and_then(Value::as_u64),
        level: args
            .get("level")
            .and_then(Value::as_str)
            .map(query::parse_level)
            .transpose()?,
        source: args
            .get("source")
            .and_then(Value::as_str)
            .map(query::parse_source)
            .transpose()?,
        limit: Some(
            args.get("limit")
                .and_then(Value::as_u64)
                .map_or(200, |n| n.clamp(1, 1000) as usize),
        ),
    };
    let records = query::query(&path(ctx), &filter).map_err(|e| e.to_string())?;
    if args.get("ungrouped").and_then(Value::as_bool) == Some(true) {
        serde_json::to_value(records).map_err(|e| e.to_string())
    } else {
        serde_json::to_value(query::group(&records)).map_err(|e| e.to_string())
    }
}

fn context(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let id = args
        .get("id")
        .and_then(Value::as_str)
        .ok_or("id: the error's id, from dev_errors")?;
    let before = args.get("before").and_then(Value::as_u64).unwrap_or(5);
    let after = args.get("after").and_then(Value::as_u64).unwrap_or(5);
    let error = query::find(&path(ctx), id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("no error with id {id:?} in the log"))?;
    let action_path = ctx.data_dir.join("actions.jsonl");
    let actions = match error.action_seq {
        Some(seq) => {
            let from = seq.saturating_sub(before);
            let to = seq.saturating_add(after);
            studio_log::read_all_rotated(&action_path)
                .map_err(|e| e.to_string())?
                .into_iter()
                .filter(|e| (from..=to).contains(&e.seq))
                .collect()
        }
        None => Vec::new(),
    };
    Ok(json!({
        "error": error,
        "action_seq": error.action_seq,
        "action_paused": error.action_paused,
        "actions": actions,
    }))
}

fn clear(ctx: &mut Ctx, _args: &Value) -> Result<Value, String> {
    let removed = query::clear(&path(ctx)).map_err(|e| e.to_string())?;
    Ok(json!({ "removed": removed }))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;
    use studio_core::{Actor, Project, Session, Source};
    use studio_errors::{ErrorFile, Level, Record};

    #[test]
    fn lists_groups_and_shows_the_actions_around_an_error() {
        let mut s = Studio::new();
        let log_path = s.data_dir.join("actions.jsonl");
        let log = studio_log::ActionLog::open(&log_path).unwrap();
        s.session = Session::new(Project::default()).with_sink(Box::new(log));
        for text in ["one", "two", "three", "four"] {
            studio_log::inbox::post(
                &mut s.session,
                &log_path,
                &Actor::human(),
                Source::Ui,
                text,
                None,
            )
            .unwrap();
        }
        let errors = query_path(&s);
        let mut f = ErrorFile::open(&errors).unwrap();
        let mut rec = Record::new(Level::Error, studio_errors::Source::Ui, "boom 1");
        rec.action_seq = Some(3);
        let id = rec.id.clone();
        f.append(&rec).unwrap();
        f.append(&Record::new(
            Level::Error,
            studio_errors::Source::Ui,
            "boom 2",
        ))
        .unwrap();
        drop(f);

        let groups = s.ok("dev_errors", json!({}));
        assert_eq!(groups.as_array().unwrap().len(), 1, "same fingerprint");
        assert_eq!(groups[0]["count"], 2);

        let ctx = s.ok(
            "dev_error_context",
            json!({ "id": id, "before": 1, "after": 1 }),
        );
        assert_eq!(ctx["action_seq"], 3);
        let seqs: Vec<u64> = ctx["actions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a["seq"].as_u64().unwrap())
            .collect();
        assert_eq!(seqs, [2, 3, 4]);

        assert!(s
            .call("dev_error_context", json!({ "id": "nope" }))
            .is_err());
        assert_eq!(s.ok("dev_errors_clear", json!({}))["removed"], 1);
        assert!(s
            .ok("dev_errors", json!({ "ungrouped": true }))
            .as_array()
            .unwrap()
            .is_empty());
        let _ = std::fs::remove_dir_all(&s.data_dir);
    }

    fn query_path(s: &Studio) -> std::path::PathBuf {
        studio_errors::default_path(&s.data_dir)
    }
}
