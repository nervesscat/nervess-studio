//! Track freeze: `POST /api/tracks/freeze {track}` renders the track off the audio thread to
//! `frozen/<file>.wav` next to the project (in `<data>/projects` for an unsaved one) and runs
//! `FreezeTrack` with it → `{track, source}`; `POST /api/tracks/unfreeze {track}` runs
//! `UnfreezeTrack` (the file stays). Both are commands, so undo brings either back.

use super::error;
use crate::state::AppState;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;
use studio_core::{Actor, Command, Id, Source};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/tracks/freeze", post(post_freeze))
        .route("/api/tracks/unfreeze", post(post_unfreeze))
}

#[derive(Deserialize)]
struct TrackBody {
    track: Id,
}

async fn post_freeze(State(st): State<AppState>, Json(b): Json<TrackBody>) -> Response {
    let (project, sample_dir, relative, revision) = {
        let s = st.studio.lock().unwrap();
        (
            s.session.project().clone(),
            s.sample_dir(),
            s.path.is_some(),
            s.session.revision(),
        )
    };
    if project.track(b.track).is_none() {
        return error(StatusCode::NOT_FOUND, format!("no track {}", b.track));
    }
    let track = b.track;
    let done = tokio::task::spawn_blocking(move || {
        studio_mcp::tools::freeze::write_freeze(&project, &sample_dir, relative, track, revision)
    })
    .await;
    let source = match done {
        Ok(Ok(source)) => source,
        Ok(Err(e)) => return error(StatusCode::INTERNAL_SERVER_ERROR, e),
        Err(e) => return error(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    let command = Command::FreezeTrack {
        track,
        source: source.clone(),
    };
    run(&st, command, json!({ "track": track, "source": source }))
}

async fn post_unfreeze(State(st): State<AppState>, Json(b): Json<TrackBody>) -> Response {
    let command = Command::UnfreezeTrack { track: b.track };
    run(&st, command, json!({ "track": b.track }))
}

fn run(st: &AppState, command: Command, reply: serde_json::Value) -> Response {
    let res = st
        .studio
        .lock()
        .unwrap()
        .session
        .execute(&Actor::human(), Source::Ui, command);
    match res {
        Ok(_) => {
            st.changed();
            Json(reply).into_response()
        }
        Err(e) => error(StatusCode::UNPROCESSABLE_ENTITY, e),
    }
}
