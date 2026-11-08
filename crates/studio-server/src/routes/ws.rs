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

fn project_msg(st: &AppState) -> String {
    json!({ "type": "project", "project": st.studio.lock().unwrap().project_json() }).to_string()
}

/// `{type:"shutdown"}`: sent to every socket when the studio stops, before it closes them.
pub const SHUTDOWN_MSG: &str = r#"{"type":"shutdown"}"#;

async fn session(st: AppState, mut socket: WebSocket) {
    let mut changes = st.changes.subscribe();
    let mut live = st.live.subscribe();
    if !send(&mut socket, project_msg(&st)).await {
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
                    project_msg(&st)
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
            m = socket.recv() => if m.is_none_or(|m| m.is_err()) { return } else { continue },
        };
        if !send(&mut socket, out).await {
            return;
        }
    }
}
