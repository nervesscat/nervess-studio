//! MCP over streamable HTTP at `/mcp` (JSON replies, one session id per initialize).

use crate::state::AppState;
use crate::transport::{transport_msg, Timing, Transport, TransportStatus};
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
    let (reply, new_sid, edited) = {
        let mut s = st.studio.lock().unwrap();
        let name = sid
            .as_ref()
            .and_then(|id| s.mcp_clients.get(id))
            .cloned()
            .unwrap_or_else(|| "mcp".into());
        let rev = s.session.revision();
        let data_dir = s.data_dir.clone();
        let studio = &mut *s;
        let mut host = Host {
            st: &st,
            path: &mut studio.path,
            saved_revision: &mut studio.saved_revision,
        };
        let mut ctx = studio_mcp::Ctx::new(&mut studio.session, Actor::agent(name), data_dir);
        ctx.host = Some(&mut host);
        let reply = studio_mcp::handle(&mut ctx, &msg);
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

/// The studio as the MCP tools see it: the shared transport (moves are broadcast to every socket
/// like the UI's) and the open file. Built while the studio lock is held; the transport lock is
/// only ever taken after it.
struct Host<'a> {
    st: &'a AppState,
    path: &'a mut Option<std::path::PathBuf>,
    saved_revision: &'a mut u64,
}

impl studio_mcp::Host for Host<'_> {
    fn transport(
        &mut self,
        project: &studio_core::Project,
        action: studio_mcp::TransportAction,
    ) -> Result<studio_mcp::TransportStatus, String> {
        let s = transport_action(&mut self.st.transport.lock().unwrap(), project, action)?;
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
}

/// Applies an MCP transport action to the studio's transport.
pub(crate) fn transport_action(
    t: &mut Transport,
    project: &studio_core::Project,
    action: studio_mcp::TransportAction,
) -> Result<TransportStatus, String> {
    use studio_mcp::TransportAction::*;
    let timing = Timing::of(project);
    Ok(match action {
        Status => t.status(timing),
        Play => t.play(timing),
        Stop => t.stop(timing),
        Seek(b) if b.is_finite() => t.seek(timing, b),
        Seek(_) => return Err("seek needs a finite position".into()),
    })
}
