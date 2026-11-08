//! The undo history: `GET /api/history` lists every step that can be undone or redone, with its
//! label, who made it and when; `POST /api/history/jump {position}` undoes or redoes until the
//! session stands there, in one request (each step is still logged as an undo or a redo).

use crate::state::AppState;
use axum::extract::State;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use studio_core::{Actor, Source};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/history", get(get_history))
        .route("/api/history/jump", post(post_jump))
}

/// `{position, steps, truncated, revision}`: `position` steps are applied.
fn history_json(st: &AppState) -> Value {
    let s = st.studio.lock().unwrap();
    let mut h = serde_json::to_value(s.session.history()).unwrap_or_default();
    h["revision"] = json!(s.session.revision());
    h
}

async fn get_history(State(st): State<AppState>) -> Json<Value> {
    Json(history_json(&st))
}

#[derive(Deserialize)]
struct JumpBody {
    position: usize,
}

async fn post_jump(State(st): State<AppState>, Json(b): Json<JumpBody>) -> Json<Value> {
    let moved = st
        .studio
        .lock()
        .unwrap()
        .session
        .jump(&Actor::human(), Source::Ui, b.position);
    if moved > 0 {
        st.changed();
    }
    let mut h = history_json(&st);
    h["moved"] = json!(moved);
    Json(h)
}
