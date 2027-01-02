//! MCP over streamable HTTP at `/mcp` (JSON replies, one session id per initialize).

use crate::state::AppState;
use crate::transport::{transport_msg, Audio, TransportStatus};
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use studio_core::{Action, Actor, Project, Source};

pub fn router() -> Router<AppState> {
    Router::new().route(
        "/mcp",
        post(post_mcp).get(|| async { StatusCode::METHOD_NOT_ALLOWED }),
    )
}

async fn post_mcp(State(st): State<AppState>, headers: HeaderMap, body: Bytes) -> Response {
    // A tool can take seconds (`render_and_analyze` renders the song): on the blocking pool, so
    // the runtime's workers and timers (the playhead and meter pushes) keep going meanwhile.
    match tokio::task::spawn_blocking(move || call(&st, headers, body)).await {
        Ok(r) => r,
        Err(e) if e.is_panic() => std::panic::resume_unwind(e.into_panic()),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

/// Tools that only read the project but take long to answer. They run on a copy of the project
/// taken under the studio lock, outside it, so an edit or Play does not wait for them.
const DETACHED: &[&str] = &["render_and_analyze"];

fn call(st: &AppState, headers: HeaderMap, body: Bytes) -> Response {
    // Parsed by hand rather than with axum's `Json` so that a body that is not JSON (or comes
    // without a JSON content type) gets a JSON-RPC parse error, as over stdio, not plain text.
    let msg: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(e) => {
            let err = serde_json::json!({
                "jsonrpc": "2.0",
                "id": null,
                "error": { "code": -32700, "message": format!("Parse error: {e}") },
            });
            return (StatusCode::BAD_REQUEST, Json(err)).into_response();
        }
    };
    let sid = headers
        .get("mcp-session-id")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    if let Some(reply) = detached(st, &msg, sid.as_deref()) {
        return match reply {
            Some(reply) => Json(reply).into_response(),
            None => StatusCode::ACCEPTED.into_response(),
        };
    }
    let initialize = msg.get("method").and_then(Value::as_str) == Some("initialize");
    let (reply, new_sid, loaded, changed) = {
        let mut s = st.studio.lock().unwrap();
        let known = sid.as_ref().map(|id| s.mcp_clients.get(id).cloned());
        // A session this studio never gave (an id kept from before a restart): 404, so the
        // client initializes again, rather than its edits logged under no name, or another's.
        if let (Some(None), false) = (&known, initialize) {
            drop(s);
            let err = serde_json::json!({
                "jsonrpc": "2.0",
                "id": msg.get("id").cloned().unwrap_or(Value::Null),
                "error": { "code": -32001, "message": "unknown MCP session: initialize again" },
            });
            return (StatusCode::NOT_FOUND, Json(err)).into_response();
        }
        let name = known.flatten().unwrap_or_else(|| "mcp".into());
        // An edit, or a save, open or new (which change the file the UI shows).
        let before = s.file_json();
        let data_dir = s.data_dir.clone();
        let studio = &mut *s;
        let mut host = Host {
            st: &st,
            path: &mut studio.path,
            saved_revision: &mut studio.saved_revision,
            untitled_autosave: &mut studio.untitled_autosave,
            data_dir: data_dir.clone(),
            loaded: false,
        };
        let mut ctx = studio_mcp::Ctx::new(&mut studio.session, Actor::agent(name), data_dir);
        ctx.host = Some(&mut host);
        let reply = studio_mcp::handle(&mut ctx, &msg);
        let actor_name = ctx.actor.name.clone();
        drop(ctx);
        let loaded = host.loaded;
        if loaded {
            studio.opened();
        }
        let mut new_sid = None;
        if initialize {
            let id = format!("s{}-{}", boot_id(), s.next_mcp);
            s.next_mcp += 1;
            s.mcp_clients.insert(id.clone(), actor_name);
            new_sid = Some(id);
        }
        (reply, new_sid, loaded, s.file_json() != before)
    };
    if loaded {
        st.loaded();
    } else if changed {
        st.changed();
    }
    let mut resp = match reply {
        Some(r) => Json(r).into_response(),
        None => StatusCode::ACCEPTED.into_response(),
    };
    if let Some(id) = new_sid.and_then(|id| HeaderValue::from_str(&id).ok()) {
        resp.headers_mut().insert("mcp-session-id", id);
    }
    resp
}

/// One detached tool at a time, as the studio lock once made them: renders of one revision write
/// one file, and their memory is not multiplied. Edits never wait for this.
static RENDER_TURN: Mutex<()> = Mutex::new(());

/// Answers a [`DETACHED`] tool call on a copy of the project, outside the studio lock, then
/// logs what the tool logged into the studio's session. `None` for any other message, and for a
/// session this studio never gave (the normal path answers that); `Some(None)` for a
/// notification, which has no reply.
fn detached(st: &AppState, msg: &Value, sid: Option<&str>) -> Option<Option<Value>> {
    if msg.get("method").and_then(Value::as_str) != Some("tools/call") {
        return None;
    }
    let name = msg.pointer("/params/name").and_then(Value::as_str)?;
    if !DETACHED.contains(&name) {
        return None;
    }
    let _turn = RENDER_TURN.lock().unwrap_or_else(|e| e.into_inner());
    let recorded = Arc::new(Mutex::new(Vec::new()));
    let (actor, mut copy, data_dir) = {
        let s = st.studio.lock().unwrap();
        let actor = match sid {
            Some(id) => s.mcp_clients.get(id)?.clone(),
            None => "mcp".into(),
        };
        let copy = s.session.snapshot(Box::new(Recorded(recorded.clone())));
        (actor, copy, s.data_dir.clone())
    };
    let reply = {
        let mut ctx = studio_mcp::Ctx::new(&mut copy, Actor::agent(&actor), data_dir);
        studio_mcp::handle(&mut ctx, msg)
    };
    let logged = std::mem::take(&mut *recorded.lock().unwrap());
    let mut s = st.studio.lock().unwrap();
    for (actor, source, action) in logged {
        match action {
            Action::Event { what, detail } => s.session.note_event(&actor, source, &what, detail),
            // A detached tool only reads; an edit here would be lost, so it is said loudly.
            other => tracing::error!("a detached tool logged {other:?}, not an event"),
        }
    }
    Some(reply)
}

/// Keeps what a detached tool logged, for [`detached`] to replay into the studio's session.
struct Recorded(Arc<Mutex<Vec<(Actor, Source, Action)>>>);

impl studio_core::ActionSink for Recorded {
    fn record(&mut self, actor: &Actor, source: Source, action: &Action, _: &Project) {
        self.0
            .lock()
            .unwrap()
            .push((actor.clone(), source, action.clone()));
    }
}

/// Differs from one studio process to the next, so a session id from before a restart is never
/// given again.
fn boot_id() -> &'static str {
    static ID: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ID.get_or_init(|| {
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        format!("{:x}{:x}", t.as_nanos() as u64, std::process::id())
    })
}

/// The studio as the MCP tools see it: the shared transport (moves are broadcast to every socket
/// like the UI's) and the open file. Built while the studio lock is held; the audio lock is only
/// ever taken after it, the studio's lock order.
struct Host<'a> {
    st: &'a AppState,
    path: &'a mut Option<std::path::PathBuf>,
    saved_revision: &'a mut u64,
    /// As in [`crate::state::Studio`].
    untitled_autosave: &'a mut Option<std::path::PathBuf>,
    data_dir: std::path::PathBuf,
    /// The project was replaced (open, new): the transport goes back to the top.
    loaded: bool,
}

impl studio_mcp::Host for Host<'_> {
    fn transport(
        &mut self,
        project: &studio_core::Project,
        action: studio_mcp::TransportAction,
    ) -> Result<studio_mcp::TransportStatus, String> {
        let s = transport_action(&mut self.st.audio.lock().unwrap(), project, action)?;
        if action != studio_mcp::TransportAction::Status {
            self.st.broadcast(&transport_msg(s));
        }
        Ok(studio_mcp::TransportStatus {
            playing: s.playing,
            position_beats: s.position_beats,
        })
    }

    fn project_file(&self) -> Option<std::path::PathBuf> {
        self.path.clone()
    }

    fn set_project_file(&mut self, path: Option<std::path::PathBuf>, revision: u64) {
        *self.path = path;
        *self.saved_revision = revision;
    }

    fn autosave_target(&mut self, project: &studio_core::Project) -> Option<std::path::PathBuf> {
        let free = || studio_files::project::free_autosave_path(&self.data_dir, project);
        Some(self.untitled_autosave.get_or_insert_with(free).clone())
    }

    fn project_loaded(&mut self) {
        self.loaded = true;
    }

    fn audio_status(&mut self) -> Result<serde_json::Value, String> {
        Ok(super::transport::audio_json(self.st))
    }

    fn record_settings(&mut self, patch: &serde_json::Value) -> Result<serde_json::Value, String> {
        let live = &self.st.io.live;
        let s = live.settings().patched(patch)?;
        if patch.as_object().is_some_and(|o| !o.is_empty()) {
            live.set_settings(s);
            self.st.broadcast(&self.st.io.status_msg());
        }
        let st = live.status();
        serde_json::to_value(serde_json::json!({ "settings": s, "monitoring": st.monitoring }))
            .map_err(|e| e.to_string())
    }

    fn performance(&mut self, set: Option<&str>) -> Result<serde_json::Value, String> {
        match set {
            Some(name) => {
                super::profile::change(self.st, name, Some(&crate::config::active_file()))
            }
            None => Ok(super::profile::status(self.st)),
        }
    }

    fn meters(&mut self) -> Result<studio_mcp::LiveMeters, String> {
        let monitor = self.st.audio.lock().unwrap().monitor();
        Ok(crate::transport::live_meters(&monitor))
    }

    fn cpu(&mut self) -> Result<studio_mcp::LiveCpu, String> {
        let monitor = self.st.audio.lock().unwrap().monitor();
        Ok(crate::transport::live_cpu(&monitor))
    }

    fn audition(
        &mut self,
        track: studio_core::Id,
        pitches: &[u8],
        velocity: f32,
        seconds: f64,
    ) -> Result<(), String> {
        {
            let mut a = self.st.audio.lock().unwrap();
            for &p in pitches {
                a.note_on(track, p, velocity);
            }
        }
        let st = self.st.clone();
        let release = pitches.to_vec();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs_f64(seconds)).await;
            let mut a = st.audio.lock().unwrap();
            for p in release {
                a.note_off(track, p);
            }
        });
        Ok(())
    }

    /// Lock order holds: the studio lock is held here, then `Live`'s, then the audio lock.
    fn capture_midi(
        &mut self,
        track: Option<studio_core::Id>,
        start: Option<studio_core::Beats>,
    ) -> Result<Option<studio_mcp::CapturedMidi>, String> {
        let cap = self
            .st
            .io
            .live
            .capture(track, start)
            .map_err(|e| e.to_string())?;
        if cap.is_some() {
            self.st.broadcast(&self.st.io.status_msg());
        }
        Ok(cap.map(|c| studio_mcp::CapturedMidi {
            commands: c.commands,
            detail: c.detail,
        }))
    }

    fn capture_notes(&mut self) -> Option<usize> {
        Some(self.st.io.live.capture_notes())
    }

    fn controllers(&mut self) -> Result<serde_json::Value, String> {
        Ok(super::controllers::status(self.st))
    }

    fn assign_controller(
        &mut self,
        port: &str,
        script: Option<Option<String>>,
    ) -> Result<serde_json::Value, String> {
        self.st
            .io
            .live
            .assign_controller(port, script)
            .map_err(|e| e.to_string())?;
        Ok(super::controllers::status(self.st))
    }

    fn focus_controllers(
        &mut self,
        track: Option<studio_core::Id>,
        device: Option<studio_core::Id>,
    ) -> Result<serde_json::Value, String> {
        self.st.io.live.set_focus(track, device);
        Ok(super::controllers::status(self.st))
    }

    fn live_inputs(&self) -> Option<Value> {
        serde_json::to_value(self.st.io.live.status()).ok()
    }

    fn midi_io(&mut self, what: &str, args: &Value) -> Result<Value, String> {
        let io = &self.st.io;
        let outputs = || {
            json!({
                "ports": io.midi_out.ports(),
                "open": io.midi_out.open_ports(),
                "clock_out": io.live.status().clock_out,
            })
        };
        match what {
            "outputs" => Ok(outputs()),
            "clock_out" => {
                let port = args
                    .get("port")
                    .and_then(Value::as_str)
                    .filter(|p| !p.is_empty())
                    .map(str::to_string);
                if let Some(p) = &port {
                    if !io.midi_out.ports().iter().any(|o| &o.id == p) {
                        return Err(format!("no MIDI output {p:?} (see list_midi_outputs)"));
                    }
                }
                io.live.set_clock_out(port);
                self.st.broadcast(&io.status_msg());
                Ok(outputs())
            }
            "mtc_out" => {
                let rate = match args.get("mtc").and_then(Value::as_str) {
                    None => None,
                    Some(name) => Some(
                        studio_io::sync::MtcRate::from_name(name)
                            .ok_or(format!("mtc {name:?}: one of 24, 25, 29.97, 30"))?,
                    ),
                };
                io.live.set_clock_out_mtc(rate);
                self.st.broadcast(&io.status_msg());
                Ok(outputs())
            }
            "clock_in" => {
                let port = args
                    .get("port")
                    .and_then(Value::as_str)
                    .filter(|p| !p.is_empty())
                    .map(str::to_string);
                if let Some(p) = &port {
                    if !io.live.status().midi_inputs.iter().any(|i| &i.id == p) {
                        return Err(format!("no MIDI input {p:?} (see list_inputs)"));
                    }
                }
                io.live.set_clock_in(port);
                self.st.broadcast(&io.status_msg());
                Ok(json!({ "clock_in": io.live.status().clock_in }))
            }
            "timecode_in" => {
                let follow = args.get("follow").and_then(Value::as_bool).unwrap_or(false);
                if follow && io.live.status().clock_in.is_none() {
                    return Err("choose a clock input (set_midi_clock_in with a port) first".into());
                }
                io.live.set_timecode_follow(follow);
                self.st.broadcast(&io.status_msg());
                Ok(json!({ "clock_in": io.live.status().clock_in }))
            }
            "input_route" => {
                let id = args
                    .get("id")
                    .and_then(Value::as_str)
                    .ok_or("`id`: the MIDI input (see list_inputs)")?
                    .to_string();
                let mut route = args.clone();
                if let Some(o) = route.as_object_mut() {
                    o.remove("id");
                }
                let route: studio_io::input_route::InputRoute =
                    serde_json::from_value(route).map_err(|e| e.to_string())?;
                io.live
                    .set_input_route(&id, route)
                    .map_err(|e| e.to_string())?;
                self.st.broadcast(&io.status_msg());
                let st = io.live.status();
                let port = st.midi_inputs.into_iter().find(|p| p.id == id);
                Ok(json!({ "input": port }))
            }
            "monitor" => {
                let since = args.get("since").and_then(Value::as_u64).unwrap_or(0);
                serde_json::to_value(io.live.midi_monitor(since)).map_err(|e| e.to_string())
            }
            other => Err(format!("unknown MIDI request {other}")),
        }
    }
}

/// Applies an MCP transport action to the studio's transport.
pub(crate) fn transport_action(
    a: &mut Audio,
    _project: &studio_core::Project,
    action: studio_mcp::TransportAction,
) -> Result<TransportStatus, String> {
    use studio_mcp::TransportAction::*;
    Ok(match action {
        Status => a.status(),
        Play => a.play(),
        Stop => a.stop(),
        Seek(b) if b.is_finite() => a.seek(b),
        Seek(_) => return Err("seek needs a finite position".into()),
    })
}
#[cfg(test)]
mod tests {
    use crate::routes;
    use crate::state::{AppState, Studio};
    use crate::transport::Transport;
    use axum::body::{to_bytes, Body};
    use axum::http::{Request, StatusCode};
    use serde_json::Value;
    use studio_core::{Project, Session};
    use tower::ServiceExt;

    async fn post(body: &'static str, json_type: bool) -> (StatusCode, Value) {
        let dir = std::env::temp_dir().join(format!("studio-mcp-parse-{}", std::process::id()));
        let session = Session::new(Project::default());
        let app = routes::app(AppState::new(
            Studio::new(session, dir),
            Transport::new(),
            None,
        ));
        let mut req = Request::builder().method("POST").uri("/mcp");
        if json_type {
            req = req.header("content-type", "application/json");
        }
        let resp = app
            .oneshot(req.body(Body::from(body)).unwrap())
            .await
            .unwrap();
        let status = resp.status();
        let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    #[tokio::test]
    async fn an_unknown_session_gets_404_and_a_known_one_its_name() {
        let dir = std::env::temp_dir().join(format!("studio-mcp-sid-{}", std::process::id()));
        let app = routes::app(AppState::new(
            Studio::new(Session::new(Project::default()), dir),
            Transport::new(),
            None,
        ));
        let send = |sid: Option<String>, body: Value| {
            let mut req = Request::builder()
                .method("POST")
                .uri("/mcp")
                .header("content-type", "application/json");
            if let Some(sid) = sid {
                req = req.header("mcp-session-id", sid);
            }
            app.clone()
                .oneshot(req.body(Body::from(body.to_string())).unwrap())
        };
        let init = serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": { "protocolVersion": "2025-06-18", "capabilities": {},
                "clientInfo": { "name": "alice", "version": "1" } } });
        let resp = send(None, init.clone()).await.unwrap();
        let sid = resp.headers()["mcp-session-id"]
            .to_str()
            .unwrap()
            .to_string();
        // Not the plain counter a restarted studio would give out again.
        assert_ne!(sid, "s1");

        let ping = serde_json::json!({ "jsonrpc": "2.0", "id": 2, "method": "ping" });
        let resp = send(Some("s1".into()), ping.clone()).await.unwrap();
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
        let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let reply: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(reply["id"], 2);
        assert!(reply["error"]["code"].is_number());

        assert_eq!(
            send(Some(sid), ping.clone()).await.unwrap().status(),
            StatusCode::OK
        );
        assert_eq!(send(None, ping).await.unwrap().status(), StatusCode::OK);
        // An initialize that still carries a stale id starts a new session.
        let resp = send(Some("s1".into()), init).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        assert!(resp.headers().contains_key("mcp-session-id"));
    }

    #[tokio::test]
    async fn a_body_that_is_not_json_gets_a_json_rpc_parse_error() {
        let (status, reply) = post("not json", true).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(reply["jsonrpc"], "2.0");
        assert_eq!(reply["id"], Value::Null);
        assert_eq!(reply["error"]["code"], -32700);

        // A client that leaves out the content type still gets an answer.
        let ping = r#"{"jsonrpc":"2.0","id":7,"method":"ping"}"#;
        let (status, reply) = post(ping, false).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(reply["id"], 7);
    }
}

#[cfg(test)]
mod detached_tests {
    use super::*;
    use crate::state::Studio;
    use crate::transport::{Audio, AudioMode};
    use studio_core::{Command, Session, TrackKind};

    struct Log(Arc<Mutex<Vec<Action>>>);

    impl studio_core::ActionSink for Log {
        fn record(&mut self, _: &Actor, _: Source, a: &Action, _: &Project) {
            self.0.lock().unwrap().push(a.clone());
        }
    }

    #[test]
    fn a_render_runs_on_a_copy_and_its_event_lands_in_the_studio_log() {
        let dir = std::env::temp_dir().join(format!("studio-mcp-detached-{}", std::process::id()));
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut session = Session::new(Project::default()).with_sink(Box::new(Log(log.clone())));
        session
            .execute(
                &Actor::human(),
                Source::Ui,
                Command::AddTrack {
                    name: "Lead".into(),
                    kind: TrackKind::Instrument,
                    color: None,
                    index: None,
                },
            )
            .unwrap();
        let revision = session.revision();
        let st = AppState::new(
            Studio::new(session, dir.clone()),
            Audio::open(AudioMode::Silent),
            None,
        );
        let msg = json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {
            "name": "render_and_analyze",
            "arguments": { "seconds": 0.5, "envelope": "none", "write_wav": true },
        } });
        let reply = detached(&st, &msg, None).unwrap().unwrap();
        assert!(
            reply.get("error").is_none() && reply["result"]["isError"].is_null(),
            "{reply}"
        );
        let out = &reply["result"]["structuredContent"];
        assert_eq!(out["seconds"], json!(0.5));
        // The file is named by the studio's revision, as the tool names it on the session.
        assert!(out["wav"]
            .as_str()
            .unwrap()
            .ends_with(&format!("render-r{revision}.wav")));
        let s = st.studio.lock().unwrap();
        assert_eq!(s.session.revision(), revision, "a render changes no edit");
        let events: Vec<_> = log
            .lock()
            .unwrap()
            .iter()
            .filter_map(|a| match a {
                Action::Event { what, .. } => Some(what.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(
            events,
            ["render"],
            "the event is logged once, by the studio's session"
        );
        drop(s);
        // Renders of one revision that run at once write one file, so each render is the file
        // the last one left whole: none is a mix of two.
        // An empty project renders silence, so the renders differ by length, not by content.
        let wav = |seconds: f64| {
            let msg = json!({ "jsonrpc": "2.0", "id": 6, "method": "tools/call", "params": {
                "name": "render_and_analyze",
                "arguments": { "seconds": seconds, "envelope": "none", "write_wav": true },
            } });
            let reply = detached(&st, &msg, None).unwrap().unwrap();
            let path = reply["result"]["structuredContent"]["wav"]
                .as_str()
                .unwrap()
                .to_string();
            // Read in turn, as a render writes: a file another render is still writing is never read.
            let _turn = RENDER_TURN.lock().unwrap_or_else(|e| e.into_inner());
            std::fs::read(path).unwrap()
        };
        let refs = [wav(0.3), wav(0.4)];
        assert_ne!(refs[0], refs[1], "the two renders differ");
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    for i in 0..3 {
                        let got = wav(if i % 2 == 0 { 0.3 } else { 0.4 });
                        assert!(
                            got == refs[0] || got == refs[1],
                            "a file that is neither render"
                        );
                    }
                });
            }
        });
        // Anything else is not detached: the normal path answers it.
        let other = json!({ "jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": { "name": "describe_project" } });
        assert!(detached(&st, &other, None).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
