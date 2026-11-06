//! MCP over streamable HTTP at `/mcp` (JSON replies, one session id per initialize).

use crate::state::AppState;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::Value;
use studio_core::Actor;

pub fn router() -> Router<AppState> {
    Router::new().route(
        "/mcp",
        post(post_mcp).get(|| async { StatusCode::METHOD_NOT_ALLOWED }),
    )
}

async fn post_mcp(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(msg): Json<Value>,
) -> Response {
    let sid = headers
        .get("mcp-session-id")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let (reply, new_sid, changed) = {
        let mut s = st.studio.lock().unwrap();
        let name = sid
            .as_ref()
            .and_then(|id| s.mcp_clients.get(id))
            .cloned()
            .unwrap_or_else(|| "mcp".into());
        // An edit, or a save, new or open (which change the file the UI shows).
        let before = s.file_json();
        let data_dir = s.data_dir.clone();
        let (session, mut files) = s.files();
        let mut ctx = studio_mcp::Ctx {
            session,
            actor: Actor::agent(name),
            data_dir,
            files: Some(&mut files),
        };
        let reply = studio_mcp::handle(&mut ctx, &msg);
        let actor_name = ctx.actor.name;
        let mut new_sid = None;
        if msg.get("method").and_then(Value::as_str) == Some("initialize") {
            let id = format!("s{}", s.next_mcp);
            s.next_mcp += 1;
            s.mcp_clients.insert(id.clone(), actor_name);
            new_sid = Some(id);
        }
        (reply, new_sid, s.file_json() != before)
    };
    if changed {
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
