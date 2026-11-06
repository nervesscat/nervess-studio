//! The MCP server: lets AI agents make music in the studio. Transport-agnostic: [`handle`] takes
//! one JSON-RPC message and returns the reply; the server binary speaks it over stdio and HTTP.
//!
//! Tools live in [`tools`], one module per area. Every edit goes through the session's commands,
//! so agent edits are undoable and logged exactly like the human's.

pub mod args;
pub mod catalog;
pub mod guide;
pub mod notation;
pub mod pitch;
pub mod plan;
pub mod prompts;
pub mod resolve;
pub mod resources;
pub mod theory;
pub mod tools;

#[cfg(test)]
pub(crate) mod testing;

use serde_json::{json, Value};
use std::path::PathBuf;
use studio_core::{Actor, Session};

pub const PROTOCOL_VERSION: &str = "2025-06-18";

/// What a tool call can reach.
pub struct Ctx<'a> {
    pub session: &'a mut Session,
    /// The calling agent, as the action log records it.
    pub actor: Actor,
    /// Where renders and the action log live.
    pub data_dir: PathBuf,
    /// The project's file (save, open, new), when the host keeps one; `None` otherwise.
    pub files: Option<&'a mut dyn ProjectFiles>,
}

/// The host's project file: what the file tools call. Each method gets the session (held by
/// [`Ctx`] beside it) and answers the file status `{path, name, dirty, revision}` (or, for
/// `recent`, `[{path, name, at}]`). Relative paths resolve inside `<data>/projects`, and the
/// `.nervess` extension is added when a path has none. Replacing a project with unsaved changes
/// autosaves it first.
pub trait ProjectFiles {
    fn status(&self, session: &Session) -> Value;
    /// Replaces the project with an empty one, optionally named.
    fn new_project(
        &mut self,
        session: &mut Session,
        actor: &Actor,
        name: Option<&str>,
    ) -> Result<Value, String>;
    fn open(&mut self, session: &mut Session, actor: &Actor, path: &str) -> Result<Value, String>;
    /// Saves to `path` (save as) or, without one, to the current file (an error if it has none).
    fn save(
        &mut self,
        session: &mut Session,
        actor: &Actor,
        path: Option<&str>,
    ) -> Result<Value, String>;
    fn recent(&self) -> Value;
}

pub type ToolFn = fn(&mut Ctx, &Value) -> Result<Value, String>;

pub struct Tool {
    pub name: &'static str,
    pub description: &'static str,
    /// JSON Schema of the arguments.
    pub input_schema: fn() -> Value,
    pub call: ToolFn,
}

/// Handles one JSON-RPC message. Returns `None` for notifications.
///
/// A tool that panics answers an internal error (-32603) instead of unwinding into the
/// transport: the server calls this while it holds the studio lock, and a panic there would
/// poison it and take every later request down with it. Edits stay atomic either way (a batch
/// only replaces the project once every command applied).
pub fn handle(ctx: &mut Ctx, msg: &Value) -> Option<Value> {
    guarded(msg, || dispatch(ctx, msg))
}

/// Runs `f`, turning a panic into a JSON-RPC internal error for `msg`'s id.
fn guarded(msg: &Value, f: impl FnOnce() -> Option<Value>) -> Option<Value> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|panic| {
        let id = msg.get("id").cloned()?;
        let what = panic
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| panic.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "unknown".into());
        let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
        Some(json!({ "jsonrpc": "2.0", "id": id, "error": {
            "code": -32603,
            "message": format!("internal error in {method}: {what}"),
        } }))
    })
}

fn dispatch(ctx: &mut Ctx, msg: &Value) -> Option<Value> {
    let id = msg.get("id").cloned();
    let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
    let params = msg.get("params").cloned().unwrap_or(Value::Null);
    let id = id?; // notifications (initialized, cancelled...) need no reply
    let result = match method {
        "initialize" => {
            if let Some(name) = params.pointer("/clientInfo/name").and_then(Value::as_str) {
                ctx.actor = Actor::agent(name);
            }
            Ok(json!({
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": {
                    "tools": { "listChanged": false },
                    "resources": { "listChanged": false, "subscribe": false },
                    "prompts": { "listChanged": false },
                },
                "serverInfo": { "name": "nervess-studio", "version": env!("CARGO_PKG_VERSION") },
                "instructions": guide::INSTRUCTIONS,
            }))
        }
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({
            "tools": tools::all().iter().map(|t| json!({
                "name": t.name,
                "description": t.description,
                "inputSchema": (t.input_schema)(),
            })).collect::<Vec<_>>()
        })),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            match tools::all().into_iter().find(|t| t.name == name) {
                Some(t) => Ok(match (t.call)(ctx, &args) {
                    // A text answer (describe_project) reads as is; its structured form is
                    // `{"text": ...}`, since structured content must be an object.
                    Ok(Value::String(s)) => json!({
                        "content": [{ "type": "text", "text": s }],
                        "structuredContent": { "text": s },
                    }),
                    Ok(v) => json!({
                        "content": [{ "type": "text", "text": text_of(&v) }],
                        "structuredContent": v,
                    }),
                    Err(e) => {
                        json!({ "content": [{ "type": "text", "text": e }], "isError": true })
                    }
                }),
                None => Err((-32602, format!("unknown tool {name}"))),
            }
        }
        "resources/list" => Ok(json!({
            "resources": resources::all().iter().map(|r| json!({
                "uri": r.uri,
                "name": r.name,
                "description": r.description,
                "mimeType": r.mime_type,
            })).collect::<Vec<_>>()
        })),
        "resources/templates/list" => Ok(json!({ "resourceTemplates": [] })),
        "resources/read" => {
            let uri = params.get("uri").and_then(Value::as_str).unwrap_or("");
            match resources::all().into_iter().find(|r| r.uri == uri) {
                Some(r) => (r.read)(ctx)
                    .map(|text| {
                        json!({ "contents": [{ "uri": uri, "mimeType": r.mime_type, "text": text }] })
                    })
                    .map_err(|e| (-32603, e)),
                None => Err((-32002, format!("unknown resource {uri}"))),
            }
        }
        "prompts/list" => Ok(json!({
            "prompts": prompts::all().iter().map(|p| json!({
                "name": p.name,
                "description": p.description,
                "arguments": p.arguments.iter().map(|a| json!({
                    "name": a.name,
                    "description": a.description,
                    "required": a.required,
                })).collect::<Vec<_>>(),
            })).collect::<Vec<_>>()
        })),
        "prompts/get" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            match prompts::all().into_iter().find(|p| p.name == name) {
                Some(p) => {
                    let missing: Vec<_> = p
                        .arguments
                        .iter()
                        .filter(|a| a.required && args.get(a.name).is_none())
                        .map(|a| a.name)
                        .collect();
                    if missing.is_empty() {
                        (p.render)(&args)
                            .map(|text| json!({
                                "description": p.description,
                                "messages": [{ "role": "user", "content": { "type": "text", "text": text } }],
                            }))
                            .map_err(|e| (-32602, e))
                    } else {
                        Err((
                            -32602,
                            format!("prompt {name} needs: {}", missing.join(", ")),
                        ))
                    }
                }
                None => Err((-32602, format!("unknown prompt {name}"))),
            }
        }
        _ => Err((-32601, format!("method not found: {method}"))),
    };
    Some(match result {
        Ok(r) => json!({ "jsonrpc": "2.0", "id": id, "result": r }),
        Err((code, message)) => {
            json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
        }
    })
}

fn text_of(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        _ => serde_json::to_string_pretty(v).unwrap_or_default(),
    }
}

#[cfg(test)]
mod guard_tests {
    use super::*;

    #[test]
    fn a_panic_answers_an_internal_error() {
        let msg = json!({ "jsonrpc": "2.0", "id": 7, "method": "tools/call" });
        let reply = guarded(&msg, || panic!("boom")).unwrap();
        assert_eq!(reply["id"], 7);
        assert_eq!(reply["error"]["code"], -32603);
        assert!(reply["error"]["message"]
            .as_str()
            .unwrap()
            .contains("tools/call: boom"));
        let note = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
        assert_eq!(guarded(&note, || panic!("{}", 1)), None);
        assert_eq!(guarded(&msg, || Some(json!(1))), Some(json!(1)));
    }
}
