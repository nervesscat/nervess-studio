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
use studio_core::{Actor, Beats, Project, Session};

pub const PROTOCOL_VERSION: &str = "2025-06-18";

/// What a tool call can reach.
pub struct Ctx<'a> {
    pub session: &'a mut Session,
    /// The calling agent, as the action log records it.
    pub actor: Actor,
    /// Where renders and the action log live.
    pub data_dir: PathBuf,
    /// The studio around the session (transport, the open file), when there is one. `None` in
    /// tests and offline tools: the transport tools then answer an error.
    pub host: Option<&'a mut dyn Host>,
    /// Where the edits come from in the action log: the MCP, or the UI when the studio runs a
    /// tool for the human (the audio clip actions).
    pub source: studio_core::Source,
    /// The tool being called (empty outside a tool call): an undo step a tool makes out of
    /// several commands is named after it.
    pub tool: &'static str,
}

impl<'a> Ctx<'a> {
    /// A context with no host.
    pub fn new(session: &'a mut Session, actor: Actor, data_dir: PathBuf) -> Self {
        Self {
            session,
            actor,
            data_dir,
            host: None,
            source: studio_core::Source::Mcp,
            tool: "",
        }
    }
}

/// What the transport tools ask the studio to do.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TransportAction {
    Status,
    Play,
    Stop,
    /// Move the playhead to this beat (playing or not).
    Seek(Beats),
}

/// Where the transport is after a [`TransportAction`].
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct TransportStatus {
    pub playing: bool,
    pub position_beats: Beats,
}

/// The studio that hosts the MCP server: implemented by `studio-server`, so the tools can drive
/// what lives outside the [`Session`]. The project is passed in because the session is borrowed
/// by the [`Ctx`] next to the host.
pub trait Host {
    /// Play, stop, seek or read the transport.
    fn transport(
        &mut self,
        project: &Project,
        action: TransportAction,
    ) -> Result<TransportStatus, String>;

    /// The file the project was opened from or last saved to.
    fn project_file(&self) -> Option<PathBuf> {
        None
    }

    /// The project now belongs to `path` (or to no file), saved at `revision`.
    fn set_project_file(&mut self, _path: Option<PathBuf>, _revision: u64) {}

    /// The session's project was replaced (open, new): the studio stops and rewinds, as when
    /// the UI opens a file.
    fn project_loaded(&mut self) {}

    /// The live input's record settings (mode, quantize, punch, count-in, input monitoring,
    /// latency compensation) after changing the fields of `patch` (an object; `{}` reads them).
    fn record_settings(&mut self, _patch: &serde_json::Value) -> Result<serde_json::Value, String> {
        Err("no live input here: this MCP server is not running inside the studio".into())
    }

    /// The live path's performance profile (`draft`, `balanced`, `quality` or `precise`): sets it
    /// when `set` names one, reads it otherwise. Answers `GET /api/profile`'s status, with
    /// `before`, the profile it was.
    fn performance(&mut self, _set: Option<&str>) -> Result<serde_json::Value, String> {
        Err("no live engine here: this MCP server is not running inside the studio".into())
    }

    /// The realtime engine's meters right now; reading them clears the master's clip flag.
    fn meters(&mut self) -> Result<LiveMeters, String> {
        Err("no live meters here: this MCP server is not running inside the studio".into())
    }

    /// What the realtime engine's devices and tracks cost right now.
    fn cpu(&mut self) -> Result<LiveCpu, String> {
        Err("no live CPU meters here: this MCP server is not running inside the studio".into())
    }

    /// The audio output as `GET /api/audio` reports it: device, sample rate, DSP load, dropouts,
    /// and whatever else the studio measures (latency, realtime scheduling).
    fn audio_status(&mut self) -> Result<Value, String> {
        Err("no audio output here: this MCP server is not running inside the studio".into())
    }

    /// Plays `pitches` on `track`'s instrument now, released after `seconds`. The tool has
    /// checked the arguments and that the track has an instrument.
    fn audition(
        &mut self,
        _track: studio_core::Id,
        _pitches: &[u8],
        _velocity: f32,
        _seconds: f64,
    ) -> Result<(), String> {
        Err("no audio output here: auditions need the studio's realtime engine".into())
    }

    /// The human's hardware controllers: `{scripts, focus, controllers}`, as
    /// `GET /api/io/controllers` answers (the scripts known, what the knobs and faders work now,
    /// and each connected controller with its script and view).
    fn controllers(&mut self) -> Result<Value, String> {
        Err(NO_CONTROLLERS.into())
    }

    /// Chooses `port`'s controller script: `Some(Some(id))` that script, `Some(None)` none (plain
    /// MIDI), `None` back to detecting it by the port's name. Answers as [`Host::controllers`].
    fn assign_controller(
        &mut self,
        _port: &str,
        _script: Option<Option<String>>,
    ) -> Result<Value, String> {
        Err(NO_CONTROLLERS.into())
    }

    /// Points the controllers' knobs at `device` (or `track`'s first device), as selecting it in
    /// the UI does. Answers as [`Host::controllers`].
    fn focus_controllers(
        &mut self,
        _track: Option<studio_core::Id>,
        _device: Option<studio_core::Id>,
    ) -> Result<Value, String> {
        Err(NO_CONTROLLERS.into())
    }

    /// Capture MIDI: the commands that land the last phrase the human played while not
    /// recording (on `track`, else the armed instrument tracks), with a summary for the log;
    /// `None` when nothing was played. The tool runs the commands as one batch.
    fn capture_midi(
        &mut self,
        _track: Option<studio_core::Id>,
        _start: Option<Beats>,
    ) -> Result<Option<CapturedMidi>, String> {
        Err("no live input here: capture needs the studio's live input".into())
    }

    /// How many notes a capture would take now, when the studio has live input.
    fn capture_notes(&mut self) -> Option<usize> {
        None
    }

    /// The human's live inputs as the studio sees them (MIDI and audio inputs, what is
    /// connected, record settings, whether a recording runs), or `None` without live input.
    fn live_inputs(&self) -> Option<Value> {
        None
    }

    /// MIDI hardware: `what` is "outputs" (the output ports), "clock_out" ({port}), "mtc_out"
    /// ({mtc}), "clock_in" ({port}), "timecode_in" ({follow}),
    /// "input_route" ({id, channels, block, channel, transpose, thru}) or "monitor" ({since}).
    fn midi_io(&mut self, _what: &str, _args: &Value) -> Result<Value, String> {
        Err("MIDI hardware is only available inside the studio".into())
    }
}

/// What [`Host::capture_midi`] returns: `RecordMidi` commands and the `recording` event detail.
#[derive(Debug, Clone, PartialEq)]
pub struct CapturedMidi {
    pub commands: Vec<studio_core::Command>,
    pub detail: Value,
}

const NO_CONTROLLERS: &str =
    "no hardware controllers here: this MCP server is not running inside the studio with live input";

/// One meter: peak and RMS in dBFS, `None` while silent.
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize)]
pub struct MeterLevel {
    pub peak_db: Option<f64>,
    pub rms_db: Option<f64>,
}

/// The realtime engine's meters, as [`Host::meters`] reads them.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LiveMeters {
    pub playing: bool,
    pub tracks: Vec<(studio_core::Id, MeterLevel)>,
    pub master: MeterLevel,
    /// Whether the master went over full scale since the last read.
    pub clipped: bool,
}

/// The realtime engine's CPU meters, as [`Host::cpu`] reads them: render time as a share of
/// the audio deadline (1.0 = all of it), smoothed over about 0.3 s.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LiveCpu {
    pub playing: bool,
    /// The whole engine (every track, the master and the output).
    pub engine: f64,
    /// By device id: an instrument (with its note handling) or one effect.
    pub devices: Vec<(studio_core::Id, f64)>,
    /// By track id: everything the track rendered.
    pub tracks: Vec<(studio_core::Id, f64)>,
    /// The master chain.
    pub master: f64,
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
    if let Some(reply) = invalid_request(msg) {
        return Some(reply);
    }
    guarded(msg, || dispatch(ctx, msg))
}

/// JSON-RPC's Invalid Request (-32600) for a message that is not a request object: a batch
/// (an array, which MCP no longer takes), a bare value, or an id without a method. Without it
/// these went unanswered, and a client waited for its reply forever.
fn invalid_request(msg: &Value) -> Option<Value> {
    let (id, why) = match msg {
        Value::Object(m) if m.get("method").is_some_and(Value::is_string) => return None,
        // A reply to a request of ours, or a notification without a method: nothing to answer.
        Value::Object(m) if !m.contains_key("id") => return None,
        Value::Object(m) if m.contains_key("result") || m.contains_key("error") => return None,
        Value::Object(m) => (m["id"].clone(), "a request needs a method"),
        Value::Array(_) => (Value::Null, "batches are not supported: send one message"),
        _ => (Value::Null, "a message is a JSON object"),
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "error": {
        "code": -32600,
        "message": format!("Invalid Request: {why}"),
    } }))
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
                Some(t) => Ok(
                    match {
                        ctx.tool = t.name;
                        let out = (t.call)(ctx, &args);
                        ctx.tool = "";
                        out
                    } {
                        Ok(v) => tool_result(v),
                        Err(e) => {
                            json!({ "content": [{ "type": "text", "text": e }], "isError": true })
                        }
                    },
                ),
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

/// One `tools/call` result: the text copy a client reads and `structuredContent`, which MCP
/// requires to be an object. A text answer reads as is and goes under `text`; any other value
/// that is not already an object (an array, a number) goes under `value`, so a tool can never
/// break the contract.
fn tool_result(v: Value) -> Value {
    let text = text_of(&v);
    let structured = match v {
        Value::String(s) => json!({ "text": s }),
        Value::Object(_) => v,
        other => json!({ "value": other }),
    };
    json!({
        "content": [{ "type": "text", "text": text }],
        "structuredContent": structured,
    })
}

/// A result as the text an agent reads: compact JSON, since every character is a token it pays
/// for and indentation is a third of a pretty-printed reply.
fn text_of(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        _ => serde_json::to_string(v).unwrap_or_default(),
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

    #[test]
    fn a_message_that_is_not_a_request_answers_invalid_request() {
        let ping = json!({ "jsonrpc": "2.0", "id": 1, "method": "ping" });
        for (msg, id) in [
            (json!([ping]), Value::Null),
            (json!(42), Value::Null),
            (json!("ping"), Value::Null),
            (json!({ "jsonrpc": "2.0", "id": 9 }), json!(9)),
            (json!({ "jsonrpc": "2.0", "id": 3, "method": 5 }), json!(3)),
        ] {
            let reply = invalid_request(&msg).unwrap_or_else(|| panic!("{msg}"));
            assert_eq!(reply["error"]["code"], -32600, "{msg}");
            assert_eq!(reply["id"], id, "{msg}");
        }
        // Requests, notifications and replies to the server's own requests pass.
        let note = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
        let answer = json!({ "jsonrpc": "2.0", "id": 4, "result": {} });
        for msg in [ping, note, answer] {
            assert_eq!(invalid_request(&msg), None, "{msg}");
        }
    }
}

#[cfg(test)]
mod result_text_tests {
    use super::*;

    #[test]
    fn a_tool_result_reads_as_compact_json_of_its_structured_content() {
        let mut session = Session::new(Project::default());
        let mut ctx = Ctx::new(&mut session, Actor::agent("t"), std::env::temp_dir());
        let msg = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": { "name": "set_song", "arguments": { "tempo": 120 } } });
        let reply = handle(&mut ctx, &msg).unwrap();
        let text = reply["result"]["content"][0]["text"].as_str().unwrap();
        assert!(!text.contains('\n') && !text.contains("  "), "{text}");
        let parsed: Value = serde_json::from_str(text).unwrap();
        assert_eq!(parsed, reply["result"]["structuredContent"]);
    }

    #[test]
    fn inbox_and_recent_feedback_are_objects_on_the_wire() {
        let mut s = crate::testing::Studio::new();
        let inbox = s.rpc("tools/call", json!({ "name": "inbox", "arguments": {} }));
        assert_ne!(inbox["result"]["isError"], true, "{inbox}");
        let sc = &inbox["result"]["structuredContent"];
        assert!(
            sc.is_object(),
            "structuredContent must be a record: {inbox}"
        );
        assert!(sc["requests"].is_array(), "{inbox}");
        let feedback = s.rpc(
            "tools/call",
            json!({ "name": "recent_feedback", "arguments": {} }),
        );
        assert_ne!(feedback["result"]["isError"], true, "{feedback}");
        let sc = &feedback["result"]["structuredContent"];
        assert!(
            sc.is_object(),
            "structuredContent must be a record: {feedback}"
        );
        assert!(sc["feedback"].is_array(), "{feedback}");
    }

    #[test]
    fn a_result_that_is_not_an_object_is_wrapped() {
        let plain = tool_result(json!("plain"));
        assert_eq!(plain["structuredContent"], json!({ "text": "plain" }));
        assert_eq!(plain["content"][0]["text"], "plain");
        let array = tool_result(json!([1, 2]));
        assert_eq!(array["structuredContent"], json!({ "value": [1, 2] }));
        assert_eq!(array["content"][0]["text"], "[1,2]");
        let object = tool_result(json!({ "a": 1 }));
        assert_eq!(object["structuredContent"], json!({ "a": 1 }));
    }
}
