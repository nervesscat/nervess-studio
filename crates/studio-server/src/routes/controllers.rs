//! Hardware controllers, `/api/io/controllers*` and `/api/io/focus` (`studio_io::controllers`):
//!
//! - `GET /api/io/controllers` → `{scripts, focus, controllers}`: the controller scripts known,
//!   what the controllers' knobs and faders work now, and each connected controller with its
//!   script and what it controls.
//! - `POST /api/io/controllers/assign {port, script}`: `script` an id, `null` for none (plain
//!   MIDI), or `"auto"` to detect it by the port's name again.
//! - `POST /api/io/focus {track?, device?}`: the device the knobs control (the UI's selection).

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

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/io/controllers", get(controllers))
        .route("/api/io/controllers/assign", post(assign))
        .route("/api/io/focus", post(focus))
}

/// `{scripts, focus, controllers}`, as `GET /api/io/controllers` answers (and the MCP tools).
pub(crate) fn status(st: &AppState) -> Value {
    let live = &st.io.live;
    let mut v = serde_json::to_value(live.controllers()).unwrap_or(Value::Null);
    v["scripts"] = serde_json::to_value(live.controller_scripts()).unwrap_or(Value::Null);
    v
}

async fn controllers(State(st): State<AppState>) -> Response {
    Json(status(&st)).into_response()
}

#[derive(Deserialize)]
struct AssignBody {
    port: String,
    script: Option<String>,
}

async fn assign(State(st): State<AppState>, Json(b): Json<AssignBody>) -> Response {
    let choice = match b.script.as_deref() {
        Some("auto") => None,
        other => Some(other.map(String::from)),
    };
    if let Err(e) = st.io.live.assign_controller(&b.port, choice) {
        return error(StatusCode::BAD_REQUEST, e);
    }
    st.studio.lock().unwrap().session.note_event(
        &Actor::human(),
        Source::Ui,
        "controller_assign",
        json!({ "port": b.port, "script": b.script }),
    );
    Json(status(&st)).into_response()
}

#[derive(Deserialize)]
struct FocusBody {
    #[serde(default)]
    track: Option<Id>,
    #[serde(default)]
    device: Option<Id>,
}

async fn focus(State(st): State<AppState>, Json(b): Json<FocusBody>) -> Response {
    st.io.live.set_focus(b.track, b.device);
    Json(status(&st)).into_response()
}
