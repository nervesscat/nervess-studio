//! Hosted plugins as the UI drives them:
//! - `GET /api/plugins/running` → `{running: [{device, kind, latency, has_editor, editor_open}]}`.
//! - `POST /api/plugins/editor {device, open}` opens or closes a hosted device's own editor
//!   window → `{device, editor_open}`. Opening is logged as a taste event.

use super::error;
use crate::state::AppState;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use studio_core::{Actor, Id, Source};
use studio_host::live;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/plugins/running", get(get_running))
        .route("/api/plugins/editor", post(post_editor))
}

async fn get_running() -> Json<Value> {
    let running = tokio::task::spawn_blocking(|| {
        live::running()
            .into_iter()
            .map(|r| {
                json!({
                    "device": r.tag,
                    "kind": r.kind,
                    "latency": r.latency,
                    "has_editor": live::has_editor(r.tag),
                    "editor_open": live::editor_open(r.tag),
                })
            })
            .collect::<Vec<_>>()
    })
    .await
    .unwrap_or_default();
    Json(json!({ "running": running }))
}

#[derive(Deserialize)]
struct EditorBody {
    device: Id,
    open: bool,
}

async fn post_editor(State(st): State<AppState>, Json(b): Json<EditorBody>) -> Response {
    let kind = {
        let s = st.studio.lock().unwrap();
        match s.session.project().device(b.device) {
            None => return error(StatusCode::NOT_FOUND, format!("no device {}", b.device)),
            Some(d) if !studio_host::is_hosted_kind(&d.kind) => {
                return error(
                    StatusCode::BAD_REQUEST,
                    format!("device {} ({}) is not a plugin", b.device, d.kind),
                )
            }
            Some(d) => d.kind.clone(),
        }
    };
    let (device, open) = (b.device, b.open);
    let result = tokio::task::spawn_blocking(move || {
        if open {
            live::open_editor(device)?;
        } else {
            live::close_editor(device);
        }
        Ok::<bool, String>(live::editor_open(device))
    })
    .await;
    match result {
        Ok(Ok(editor_open)) => {
            if open {
                st.studio.lock().unwrap().session.note_event(
                    &Actor::human(),
                    Source::Ui,
                    "plugin_editor_opened",
                    json!({ "device": device, "kind": kind }),
                );
            }
            Json(json!({ "device": device, "editor_open": editor_open })).into_response()
        }
        Ok(Err(e)) => error(StatusCode::CONFLICT, e),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}
