//! MCP over streamable HTTP at `/mcp` (JSON replies, one session id per initialize): studio-mcp's
//! tools plus the live ones ([`super::live_tools`]: transport, meters, audition).

use crate::state::AppState;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::{json, Value};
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
    let (reply, new_sid, edited) = {
        let mut s = st.studio.lock().unwrap();
        let name = sid
            .as_ref()
            .and_then(|id| s.mcp_clients.get(id))
            .cloned()
            .unwrap_or_else(|| "mcp".into());
        let rev = s.session.revision();
        let data_dir = s.data_dir.clone();
        let mut ctx = studio_mcp::Ctx {
            session: &mut s.session,
            actor: Actor::agent(name),
            data_dir,
        };
        let method = msg.get("method").and_then(Value::as_str);
        let live = (method == Some("tools/call"))
            .then(|| msg["params"]["name"].as_str())
            .flatten()
            .filter(|n| super::live_tools::handles(n));
        if let Some(tool) = live {
            let actor = ctx.actor.clone();
            drop(s);
            let args = msg["params"].get("arguments").cloned().unwrap_or(json!({}));
            let result = match super::live_tools::call(&st, &actor, tool, &args) {
                Ok(v) => json!({
                    "content": [{ "type": "text", "text": v.to_string() }],
                    "structuredContent": v,
                }),
                Err(e) => json!({ "content": [{ "type": "text", "text": e }], "isError": true }),
            };
            let reply = json!({ "jsonrpc": "2.0", "id": msg.get("id").cloned().unwrap_or(Value::Null), "result": result });
            return Json(reply).into_response();
        }
        let mut reply = studio_mcp::handle(&mut ctx, &msg);
        if method == Some("tools/list") {
            if let Some(tools) = reply
                .as_mut()
                .and_then(|r| r["result"]["tools"].as_array_mut())
            {
                tools.extend(super::live_tools::list());
            }
        }
        let actor_name = ctx.actor.name.clone();
        let mut new_sid = None;
        if msg.get("method").and_then(Value::as_str) == Some("initialize") {
            let id = format!("s{}", s.next_mcp);
            s.next_mcp += 1;
            s.mcp_clients.insert(id.clone(), actor_name);
            new_sid = Some(id);
        }
        (reply, new_sid, s.session.revision() != rev)
    };
    if edited {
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
