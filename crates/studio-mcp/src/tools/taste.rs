//! Learning the human's taste from the action log: querying it, its sessions, and (later) the
//! taste profile built from it.

use crate::{Ctx, Tool};
use serde_json::{json, Value};
use studio_log::query::{self, Filter, DEFAULT_SESSION_GAP_MS};
use studio_log::Entry;

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "query_actions",
            description: "Search the whole action log (rotated files included), oldest first: filter by who (human or agent, by name), source, action (command, rejected, undo, redo, event), command type (e.g. set_param, add_effect), event kind (e.g. play), time window, device (an id, a kind like synth.basic, or a namespace like fx) and project. Use it to see what the human did with a device, which agent edits they undid, how they work.",
            input_schema: || {
                json!({
                    "type": "object",
                    "properties": {
                        "actor_kind": { "type": "string", "enum": ["human", "agent"] },
                        "actor_name": { "type": "string", "description": "\"human\" or an agent's name" },
                        "source": { "type": "string", "enum": ["ui", "mcp", "api", "script"] },
                        "actions": { "type": "array", "items": { "type": "string", "enum": ["command", "rejected", "undo", "redo", "event"] } },
                        "command_types": { "type": "array", "items": { "type": "string" }, "description": "Command type tags, e.g. set_param" },
                        "event_whats": { "type": "array", "items": { "type": "string" }, "description": "Event kinds, e.g. play, audition" },
                        "since_ms": { "type": "integer", "description": "Unix ms, inclusive" },
                        "until_ms": { "type": "integer", "description": "Unix ms, inclusive" },
                        "device": { "type": ["integer", "string"], "description": "A device id, a kind (synth.basic) or a namespace (fx)" },
                        "project": { "type": "string", "description": "Project name" },
                        "limit": { "type": "integer", "description": "Newest this many, default 200" }
                    }
                })
            },
            call: query_actions,
        },
        Tool {
            name: "list_sessions",
            description: "The action log split into working sessions (a new one after a gap with no activity, 30 minutes by default): when each ran, its seq range, how many actions by the human and by agents, which agents and projects. Pair with query_actions (since_ms/until_ms) to read one session.",
            input_schema: || {
                json!({
                    "type": "object",
                    "properties": {
                        "gap_minutes": { "type": "number", "description": "Idle time that splits sessions, default 30" },
                        "limit": { "type": "integer", "description": "Newest this many sessions, default 20" }
                    }
                })
            },
            call: list_sessions,
        },
    ]
}

/// Every entry of the log, rotated files included, oldest first.
pub(crate) fn log_entries(ctx: &Ctx) -> Vec<Entry> {
    studio_log::read_all_rotated(&ctx.data_dir.join("actions.jsonl")).unwrap_or_default()
}

fn query_actions(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let mut filter: Filter =
        serde_json::from_value(args.clone()).map_err(|e| format!("bad filter: {e}"))?;
    filter.limit = Some(filter.limit.unwrap_or(200));
    let entries = log_entries(ctx);
    let found = query::query(&entries, &filter);
    serde_json::to_value(found).map_err(|e| e.to_string())
}

fn list_sessions(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let gap_ms = args
        .get("gap_minutes")
        .and_then(Value::as_f64)
        .filter(|m| *m > 0.0)
        .map_or(DEFAULT_SESSION_GAP_MS, |m| (m * 60_000.0) as u64);
    let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(20) as usize;
    let mut sessions = query::sessions(&log_entries(ctx), gap_ms);
    let start = sessions.len().saturating_sub(limit);
    sessions.drain(..start);
    serde_json::to_value(sessions).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_core::{Actor, Command, Project, Session, Source};

    #[test]
    fn query_and_sessions_read_the_log() {
        let dir = std::env::temp_dir().join(format!("studio-mcp-taste-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let log = studio_log::ActionLog::open(dir.join("actions.jsonl")).unwrap();
        let mut session = Session::new(Project::default()).with_sink(Box::new(log));
        session
            .execute(&Actor::human(), Source::Ui, Command::SetTempo { bpm: 90.0 })
            .unwrap();
        session
            .execute(
                &Actor::agent("claude"),
                Source::Mcp,
                Command::SetTempo { bpm: 140.0 },
            )
            .unwrap();
        session.undo(&Actor::human(), Source::Ui);
        let mut ctx = Ctx {
            session: &mut session,
            actor: Actor::agent("test"),
            data_dir: dir.clone(),
        };
        let undos = query_actions(&mut ctx, &json!({ "actions": ["undo"] })).unwrap();
        assert_eq!(undos.as_array().unwrap().len(), 1);
        let agent = query_actions(&mut ctx, &json!({ "actor_kind": "agent" })).unwrap();
        assert_eq!(agent[0]["actor"]["name"], "claude");
        assert!(query_actions(&mut ctx, &json!({ "actor_kind": "robot" })).is_err());
        let sessions = list_sessions(&mut ctx, &json!({})).unwrap();
        assert_eq!(sessions.as_array().unwrap().len(), 1);
        assert_eq!(sessions[0]["entries"], 3);
        let _ = std::fs::remove_dir_all(dir);
    }
}
