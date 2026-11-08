//! Two more file actions under `/api/files`:
//! - `POST save-copy {path}` writes the project to another file and leaves it as it was: the
//!   open file, the unsaved mark and the recent list do not change → `{path}`.
//! - `POST revert` opens the project's file again, dropping the changes since it was saved
//!   (they are autosaved first, so even that can be taken back) → the file status; 409 while
//!   the project has no file.

use super::error;
use super::files::{autosave_if_dirty, resolve};
use crate::state::AppState;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;
use studio_core::{Actor, Source};
use studio_files::project as files;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/files/save-copy", post(post_save_copy))
        .route("/api/files/revert", post(post_revert))
}

#[derive(Deserialize)]
struct PathBody {
    path: String,
}

async fn post_save_copy(State(st): State<AppState>, Json(body): Json<PathBody>) -> Response {
    if body.path.trim().is_empty() {
        return error(StatusCode::BAD_REQUEST, "path is empty");
    }
    let (project, data_dir, current) = {
        let s = st.studio.lock().unwrap();
        (
            s.session.project().clone(),
            s.data_dir.clone(),
            s.path.clone(),
        )
    };
    let path = files::with_extension(&resolve(&data_dir, body.path.trim()));
    if current.as_deref() == Some(path.as_path()) {
        return error(
            StatusCode::CONFLICT,
            "that is the project's own file: use save",
        );
    }
    let written = {
        let path = path.clone();
        tokio::task::spawn_blocking(move || files::save(&path, &project)).await
    };
    match written {
        Ok(Ok(p)) => {
            st.studio.lock().unwrap().session.note_event(
                &Actor::human(),
                Source::Ui,
                "project_copy_saved",
                json!({ "path": p }),
            );
            Json(json!({ "path": p })).into_response()
        }
        Ok(Err(e)) => error(StatusCode::UNPROCESSABLE_ENTITY, e),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn post_revert(State(st): State<AppState>) -> Response {
    let Some(path) = st.studio.lock().unwrap().path.clone() else {
        return error(
            StatusCode::CONFLICT,
            "the project has no file to go back to",
        );
    };
    let opened = {
        let path = path.clone();
        tokio::task::spawn_blocking(move || files::open(&path)).await
    };
    let project = match opened {
        Ok(Ok(p)) => p,
        Ok(Err(e)) => return error(StatusCode::UNPROCESSABLE_ENTITY, e),
        Err(e) => return error(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    let status = {
        let mut s = st.studio.lock().unwrap();
        autosave_if_dirty(&mut s);
        s.load(project, Some(path.clone()), &Actor::human(), Source::Ui);
        s.session.note_event(
            &Actor::human(),
            Source::Ui,
            "project_reverted",
            json!({ "path": path }),
        );
        s.file_json()
    };
    st.loaded();
    Json(status).into_response()
}
