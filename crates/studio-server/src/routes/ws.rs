//! `/ws`: the project on connect and after every change (`{type:"project", project}`), plus the
//! live messages (`{type:"transport"}`, `{type:"meters"}`) as they come.

use crate::state::AppState;
use crate::transport::{transport_msg, Timing};
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::response::Response;
use axum::routing::get;
use axum::Router;
use serde_json::json;
use tokio::sync::broadcast::error::RecvError;

pub fn router() -> Router<AppState> {
    Router::new().route("/ws", get(ws))
}

async fn ws(State(st): State<AppState>, upgrade: WebSocketUpgrade) -> Response {
    upgrade.on_upgrade(move |socket| session(st, socket))
}

async fn send(socket: &mut WebSocket, text: String) -> bool {
    socket.send(Message::Text(text.into())).await.is_ok()
}

fn project_msg(st: &AppState) -> String {
    json!({ "type": "project", "project": st.studio.lock().unwrap().project_json() }).to_string()
}

async fn session(st: AppState, mut socket: WebSocket) {
    let mut changes = st.changes.subscribe();
    let mut live = st.live.subscribe();
    if !send(&mut socket, project_msg(&st)).await {
        return;
    }
    let timing = Timing::of(st.studio.lock().unwrap().session.project());
    let status = st.transport.lock().unwrap().status(timing);
    if !send(&mut socket, transport_msg(status).to_string()).await {
        return;
    }
    loop {
        let out = tokio::select! {
            r = changes.recv() => match r {
                // Lagged: the latest project is all that matters.
                Ok(_) | Err(RecvError::Lagged(_)) => project_msg(&st),
                Err(RecvError::Closed) => return,
            },
            r = live.recv() => match r {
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
