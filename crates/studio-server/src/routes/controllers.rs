//! Hardware controllers, `/api/io/controllers*` and `/api/io/focus` (`studio_io::controllers`):
//!
//! - `GET /api/io/controllers` → `{scripts, focus, controllers}`: the controller scripts known,
//!   what the controllers' knobs and faders work now, and each connected controller with its
//!   script and what it controls.
//! - `POST /api/io/controllers/assign {port, script}`: `script` an id, `null` for none (plain
//!   MIDI), or `"auto"` to detect it by the port's name again.
//! - `GET /api/io/controllers/scripts/{id}` → a script in full; `POST /api/io/controllers/scripts
//!   {script}` adds or replaces one and saves it with the user's scripts (`<data>/controllers`).
//!   The socket pushes `{type:"controllers", ...}` (the same as `GET`) when anything changes.
//! - `POST /api/io/controllers/velocity {port, curve}`: `"linear"`, `"soft"`, `"hard"`,
//!   `{"fixed": 1-127}`, or `null` for the script's own.
//! - `POST /api/io/controllers/takeover {port, mode}`: `"pickup"`, `"scale"`, `"jump"`, or
//!   `null` for the default.
//! - `POST /api/io/focus {track?, device?}`: the device the knobs control (the UI's selection).

use super::error;
use crate::state::AppState;
use axum::extract::{Path, State};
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
        .route("/api/io/controllers/scripts", post(save_script))
        .route("/api/io/controllers/scripts/{id}", get(get_script))
        .route("/api/io/controllers/velocity", post(velocity))
        .route("/api/io/controllers/takeover", post(takeover))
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

async fn get_script(State(st): State<AppState>, Path(id): Path<String>) -> Response {
    match st.io.live.controller_script(&id) {
        Some(p) => Json(p).into_response(),
        None => error(
            StatusCode::NOT_FOUND,
            format!("no controller script {id:?}"),
        ),
    }
}

#[derive(Deserialize)]
struct ScriptBody {
    script: studio_io::controllers::ControllerProfile,
}

async fn save_script(State(st): State<AppState>, Json(b): Json<ScriptBody>) -> Response {
    let id = b.script.id.clone();
    if let Err(e) = st
        .io
        .live
        .save_controller_script(&st.io.scripts_dir, b.script)
    {
        return error(StatusCode::BAD_REQUEST, e);
    }
    st.studio.lock().unwrap().session.note_event(
        &Actor::human(),
        Source::Ui,
        "controller_script_save",
        json!({ "id": id }),
    );
    let msg = st.io.controllers_msg();
    st.broadcast(&msg);
    Json(status(&st)).into_response()
}

#[derive(Deserialize)]
struct VelocityBody {
    port: String,
    curve: Option<studio_io::controllers::VelocityCurve>,
}

async fn velocity(State(st): State<AppState>, Json(b): Json<VelocityBody>) -> Response {
    st.io.live.set_velocity_curve(&b.port, b.curve);
    st.studio.lock().unwrap().session.note_event(
        &Actor::human(),
        Source::Ui,
        "controller_velocity",
        json!({ "port": b.port, "curve": b.curve }),
    );
    Json(status(&st)).into_response()
}

#[derive(Deserialize)]
struct TakeoverBody {
    port: String,
    mode: Option<studio_io::controllers::Takeover>,
}

async fn takeover(State(st): State<AppState>, Json(b): Json<TakeoverBody>) -> Response {
    st.io.live.set_takeover(&b.port, b.mode);
    Json(status(&st)).into_response()
}
