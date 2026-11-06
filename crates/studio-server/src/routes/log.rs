//! The human's privacy controls over the action log.
//!
//! - `GET /api/log/privacy` → `{paused}`
//! - `POST /api/log/privacy {paused}` → `{paused}`: pause or resume logging.
//! - `POST /api/log/forget {since_ms, until_ms?, confirm?}`: without `confirm`, a preview
//!   `{preview: true, entries, by_action, first_seq, last_seq}`; with it, deletes that range
//!   of the log (rotated files included) → `{forgotten: {entries, first_seq, last_seq}}`.

use super::error;
use crate::state::AppState;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;
use studio_core::{Actor, Source};
use studio_log::privacy;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/log/privacy", get(get_privacy).post(post_privacy))
        .route("/api/log/forget", post(post_forget))
}

fn log_path(st: &AppState) -> std::path::PathBuf {
    st.studio.lock().unwrap().data_dir.join("actions.jsonl")
}

async fn get_privacy(State(st): State<AppState>) -> Response {
    Json(json!({ "paused": privacy::is_paused(&log_path(&st)) })).into_response()
}

#[derive(Deserialize)]
struct PrivacyBody {
    paused: bool,
}

async fn post_privacy(State(st): State<AppState>, Json(body): Json<PrivacyBody>) -> Response {
    let path = log_path(&st);
    let mut s = st.studio.lock().unwrap();
    match privacy::set_paused(
        &mut s.session,
        &Actor::human(),
        Source::Ui,
        &path,
        body.paused,
    ) {
        Ok(paused) => Json(json!({ "paused": paused })).into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

#[derive(Deserialize)]
struct ForgetBody {
    since_ms: u64,
    until_ms: Option<u64>,
    #[serde(default)]
    confirm: bool,
}

async fn post_forget(State(st): State<AppState>, Json(body): Json<ForgetBody>) -> Response {
    let until = body.until_ms.unwrap_or(u64::MAX);
    if body.since_ms > until {
        return error(StatusCode::BAD_REQUEST, "since_ms is after until_ms");
    }
    let path = log_path(&st);
    if !body.confirm {
        let mut v =
            serde_json::to_value(privacy::preview(&path, body.since_ms, until)).unwrap_or_default();
        v["preview"] = json!(true);
        return Json(v).into_response();
    }
    let mut s = st.studio.lock().unwrap();
    match privacy::forget_for(
        &mut s.session,
        &Actor::human(),
        Source::Ui,
        &path,
        body.since_ms,
        until,
    ) {
        Ok(gone) => Json(json!({ "forgotten": gone })).into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}
