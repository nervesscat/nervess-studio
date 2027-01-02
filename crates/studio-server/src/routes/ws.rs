//! `/ws`: the project on connect and after every change (`{type:"project", project}`), plus the
//! live messages (`{type:"transport"}`, `{type:"meters"}`) as they come.

use crate::state::AppState;
use crate::transport::transport_msg;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::response::Response;
use axum::routing::get;
use axum::Router;
use serde_json::json;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::broadcast::error::{RecvError, TryRecvError};

/// How long a socket waits for more changes before sending the project.
const COALESCE: Duration = Duration::from_millis(8);

pub fn router() -> Router<AppState> {
    Router::new().route("/ws", get(ws))
}

/// The largest message a client may send. The socket is server-to-client (clients only ping
/// and close), so anything bigger is a client misbehaving, not a reason to buffer megabytes.
pub const MAX_CLIENT_MESSAGE: usize = 64 * 1024;

async fn ws(State(st): State<AppState>, upgrade: WebSocketUpgrade) -> Response {
    upgrade
        .max_message_size(MAX_CLIENT_MESSAGE)
        .max_frame_size(MAX_CLIENT_MESSAGE)
        .on_upgrade(move |socket| session(st, socket))
}

async fn send(socket: &mut WebSocket, text: String) -> bool {
    socket.send(Message::Text(text.into())).await.is_ok()
}

/// What the project message says besides the model: when all of it and the revision are the
/// same, the message is the same, so every socket sends the one already written.
#[derive(Clone, PartialEq)]
struct MsgKey {
    studio: usize,
    revision: u64,
    can_undo: bool,
    can_redo: bool,
    undo_label: Option<String>,
    redo_label: Option<String>,
    path: Option<std::path::PathBuf>,
    dirty: bool,
    opened_at_ms: u64,
}

/// The last project message written, shared by every socket.
static LAST: Mutex<Option<(MsgKey, Arc<str>)>> = Mutex::new(None);

/// The `{type:"project"}` message: written once per change for every socket, straight from the
/// model (no `Value` tree), and outside the studio lock (the model is copied under it).
fn project_msg(st: &AppState) -> Arc<str> {
    let (key, project) = {
        let s = st.studio.lock().unwrap();
        let key = MsgKey {
            studio: Arc::as_ptr(&st.studio) as usize,
            revision: s.session.revision(),
            can_undo: s.session.can_undo(),
            can_redo: s.session.can_redo(),
            undo_label: s.session.undo_label().map(str::to_string),
            redo_label: s.session.redo_label().map(str::to_string),
            path: s.path.clone(),
            dirty: s.dirty(),
            opened_at_ms: s.opened_at_ms,
        };
        if let Some((k, text)) = LAST.lock().unwrap().as_ref() {
            if *k == key {
                return text.clone();
            }
        }
        (key, s.session.project().clone())
    };
    let text: Arc<str> = write_project_msg(&key, &project).into();
    *LAST.lock().unwrap() = Some((key, text.clone()));
    text
}

/// Writes f32 numbers as `serde_json::Value` does (widened to f64), so the message is the
/// same JSON as the one built through a `Value`, number for number.
struct WideFloats;

impl serde_json::ser::Formatter for WideFloats {
    fn write_f32<W: ?Sized + std::io::Write>(&mut self, w: &mut W, v: f32) -> std::io::Result<()> {
        serde_json::ser::CompactFormatter.write_f64(w, f64::from(v))
    }
}

fn write_project_msg(key: &MsgKey, project: &studio_core::Project) -> String {
    #[derive(serde::Serialize)]
    struct Msg<'a> {
        r#type: &'static str,
        project: Body<'a>,
    }
    #[derive(serde::Serialize)]
    struct Body<'a> {
        #[serde(flatten)]
        project: &'a studio_core::Project,
        revision: u64,
        can_undo: bool,
        can_redo: bool,
        undo_label: &'a Option<String>,
        redo_label: &'a Option<String>,
        file: serde_json::Value,
    }
    let msg = Msg {
        r#type: "project",
        project: Body {
            project,
            revision: key.revision,
            can_undo: key.can_undo,
            can_redo: key.can_redo,
            undo_label: &key.undo_label,
            redo_label: &key.redo_label,
            file: json!({ "path": key.path, "dirty": key.dirty, "opened_at_ms": key.opened_at_ms }),
        },
    };
    let mut out = Vec::with_capacity(256 * 1024);
    let mut ser = serde_json::Serializer::with_formatter(&mut out, WideFloats);
    serde::Serialize::serialize(&msg, &mut ser).expect("a project always serialises");
    String::from_utf8(out).expect("serde_json writes UTF-8")
}

/// `{type:"shutdown"}`: sent to every socket when the studio stops, before it closes them.
pub const SHUTDOWN_MSG: &str = r#"{"type":"shutdown"}"#;

/// A client's view: `{"type":"view","spectrum":bool}` says whether it shows a spectrum. The
/// engine analyses the master's spectrum only while one is on screen in the profiles that
/// do not always analyse it.
fn spectrum_shown(text: &str) -> Option<bool> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    if v.get("type")?.as_str()? != "view" {
        return None;
    }
    v.get("spectrum")?.as_bool()
}

async fn session(st: AppState, socket: WebSocket) {
    let mut shown = false;
    session_loop(&st, socket, &mut shown).await;
    // A socket that goes away with a spectrum on screen takes its view with it.
    if shown {
        crate::transport::spectrum_view(&st, false);
    }
}

async fn session_loop(st: &AppState, mut socket: WebSocket, shown: &mut bool) {
    let st = st.clone();
    let mut changes = st.changes.subscribe();
    let mut live = st.live.subscribe();
    if !send(&mut socket, project_msg(&st).to_string()).await {
        return;
    }
    let status = st.audio.lock().unwrap().status();
    if !send(&mut socket, transport_msg(status).to_string()).await {
        return;
    }
    loop {
        let out = tokio::select! {
            r = changes.recv() => match r {
                // Lagged: the latest project is all that matters.
                Ok(_) | Err(RecvError::Lagged(_)) => {
                    // A burst of edits (a drag, a knob sweep, an agent's batch of calls) sends
                    // the project once, as it stands after the burst.
                    tokio::time::sleep(COALESCE).await;
                    while !matches!(changes.try_recv(), Err(TryRecvError::Empty | TryRecvError::Closed)) {}
                    project_msg(&st).to_string()
                }
                Err(RecvError::Closed) => return,
            },
            r = live.recv() => match r {
                // The studio is stopping: say so, then close.
                Ok(msg) if &*msg == SHUTDOWN_MSG => {
                    send(&mut socket, msg.to_string()).await;
                    let _ = socket.send(Message::Close(None)).await;
                    return;
                }
                Ok(msg) => msg.to_string(),
                // Dropped live messages are stale anyway; the next one is coming.
                Err(RecvError::Lagged(_)) => continue,
                Err(RecvError::Closed) => return,
            },
            m = socket.recv() => match m {
                None | Some(Err(_)) => return,
                Some(Ok(Message::Text(text))) => {
                    if let Some(now) = spectrum_shown(&text) {
                        if now != *shown {
                            *shown = now;
                            crate::transport::spectrum_view(&st, now);
                        }
                    }
                    continue;
                }
                Some(Ok(_)) => continue,
            },
        };
        if !send(&mut socket, out).await {
            return;
        }
    }
}

#[cfg(test)]
mod project_msg_tests {
    use super::*;
    use crate::state::Studio;
    use studio_core::{Actor, Command, Session, Source};

    #[test]
    fn the_written_message_is_the_json_the_value_tree_made() {
        let demo = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../demos/funk-night-shift-boogie/funk-night-shift-boogie.nervess");
        let project = studio_files::project::open(&demo).unwrap();
        let track = project.tracks[0].id;
        let mut s = Studio::new(Session::new(project), std::env::temp_dir());
        s.session
            .execute(
                &Actor::human(),
                Source::Ui,
                Command::SetTrackVolume {
                    track,
                    volume_db: -3.3,
                },
            )
            .unwrap();
        let old = json!({ "type": "project", "project": s.project_json() });
        let key = MsgKey {
            studio: 0,
            revision: s.session.revision(),
            can_undo: s.session.can_undo(),
            can_redo: s.session.can_redo(),
            undo_label: s.session.undo_label().map(str::to_string),
            redo_label: s.session.redo_label().map(str::to_string),
            path: s.path.clone(),
            dirty: s.dirty(),
            opened_at_ms: s.opened_at_ms,
        };
        let new: serde_json::Value =
            serde_json::from_str(&write_project_msg(&key, s.session.project())).unwrap();
        assert_eq!(new, old);
        // Number for number, as text too: only the order of keys differs.
        assert_eq!(new.to_string(), old.to_string());
    }
}
