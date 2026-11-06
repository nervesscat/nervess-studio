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
pub fn handle(ctx: &mut Ctx, msg: &Value) -> Option<Value> {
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
