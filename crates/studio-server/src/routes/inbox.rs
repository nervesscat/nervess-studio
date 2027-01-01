//! The agent inbox, for the UI:
//! - `POST /api/inbox {text, track?}` posts a request to agents → the request.
//! - `POST /api/inbox/withdraw {id}` takes one back that no agent has handled → the request.
//! - `GET /api/inbox` → every request, oldest first, with its reply once an agent handled it.
//!
//! Requests and replies are taste events in the action log (`studio_log::inbox`); agents read
//! and answer them with the MCP tools `inbox` and `inbox_done`.

use super::error;
use crate::state::AppState;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use studio_core::{Actor, Id, Source};
use studio_log::inbox;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/inbox", get(get_inbox).post(post_inbox))
        .route("/api/inbox/withdraw", post(post_withdraw))
}

async fn get_inbox(State(st): State<AppState>) -> Response {
    let path = st.studio.lock().unwrap().data_dir.join("actions.jsonl");
    let list = tokio::task::spawn_blocking(move || inbox::read(&path))
        .await
        .unwrap_or_default();
    Json(list).into_response()
}

#[derive(Deserialize)]
struct PostBody {
    text: String,
    track: Option<Id>,
}

async fn post_inbox(State(st): State<AppState>, Json(body): Json<PostBody>) -> Response {
    let mut s = st.studio.lock().unwrap();
    let path = s.data_dir.join("actions.jsonl");
    match inbox::post(
        &mut s.session,
        &path,
        &Actor::human(),
        Source::Ui,
        &body.text,
        body.track,
    ) {
        Ok(r) => Json(r).into_response(),
        Err(e) => error(StatusCode::BAD_REQUEST, e),
    }
}

#[derive(Deserialize)]
struct WithdrawBody {
    id: u64,
}

async fn post_withdraw(State(st): State<AppState>, Json(body): Json<WithdrawBody>) -> Response {
    let mut s = st.studio.lock().unwrap();
    let path = s.data_dir.join("actions.jsonl");
    match inbox::withdraw(&mut s.session, &path, &Actor::human(), Source::Ui, body.id) {
        Ok(r) => Json(r).into_response(),
        Err(e) => error(StatusCode::CONFLICT, e),
    }
}
