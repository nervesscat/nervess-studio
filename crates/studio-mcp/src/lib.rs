//! The MCP server: lets AI agents make music in the studio. Transport-agnostic: [`handle`] takes
//! one JSON-RPC message and returns the reply; the server binary speaks it over stdio and HTTP.
//!
//! Tools live in [`tools`], one module per area. Every edit goes through the session's commands,
//! so agent edits are undoable and logged exactly like the human's.

pub mod tools;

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
                "capabilities": { "tools": { "listChanged": false } },
                "serverInfo": { "name": "nervess-studio", "version": env!("CARGO_PKG_VERSION") },
                "instructions": INSTRUCTIONS,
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

const INSTRUCTIONS: &str = "nervess-studio is a DAW. Start with get_project to see tracks, clips and devices, \
and list_devices for the instruments and effects you can use (with their parameters). Change the \
project with execute (one or more commands, applied as one undoable step). You cannot hear: after \
changes, render_and_analyze gives levels, clipping and the loudness over time. Every action you \
take is logged next to the human's; read_actions shows what the human did, so you can follow their taste.";
