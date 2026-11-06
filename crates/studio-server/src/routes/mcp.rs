//! MCP over streamable HTTP at `/mcp` (JSON replies, one session id per initialize).

use crate::state::AppState;
use crate::transport::{transport_msg, Audio, TransportStatus};
use axum::body::Bytes;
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

async fn post_mcp(State(st): State<AppState>, headers: HeaderMap, body: Bytes) -> Response {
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
/// like the UI's) and the open file. Built while the studio lock is held; the audio lock is only
/// ever taken after it, the studio's lock order.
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

    fn meters(&mut self) -> Result<studio_mcp::LiveMeters, String> {
        let monitor = self.st.audio.lock().unwrap().monitor();
        Ok(crate::transport::live_meters(&monitor))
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

    fn live_inputs(&self) -> Option<Value> {
        serde_json::to_value(self.st.io.live.status()).ok()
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
