//! Previous versions of the open project under `/api/files/versions`:
//! - `GET` → `[{path, at, summary}]`, newest first (`summary`: name, tempo, length, tracks,
//!   clips and a thumbnail; null when unreadable); empty while the project has no file.
//! - `POST restore {path}` opens one of them as unsaved changes to the open file: saving writes
//!   it there (and keeps the version it replaces as a backup in turn), so nothing is lost.
//!   Unsaved changes of the project being replaced are autosaved first. Answers the file status.

use super::error;
use super::files::autosave_if_dirty;
use crate::state::AppState;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::PathBuf;
use studio_core::{Actor, Source};
use studio_files::{project as files, versions};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/files/versions", get(get_versions))
        .route("/api/files/versions/restore", post(post_restore))
}

async fn get_versions(State(st): State<AppState>) -> Json<Value> {
    let path = st.studio.lock().unwrap().path.clone();
    let list = match path {
        Some(p) => tokio::task::spawn_blocking(move || versions::versions(&p))
            .await
            .unwrap_or_default(),
        None => Vec::new(),
    };
    Json(json!(list))
}

#[derive(Deserialize)]
struct RestoreBody {
    path: PathBuf,
}

async fn post_restore(State(st): State<AppState>, Json(body): Json<RestoreBody>) -> Response {
    let Some(file) = st.studio.lock().unwrap().path.clone() else {
        return error(
            StatusCode::CONFLICT,
            "the project has no file, so no versions",
        );
    };
    if !versions::is_version_of(&file, &body.path) {
        return error(
            StatusCode::NOT_FOUND,
            "not a previous version of the open project",
        );
    }
    let opened = {
        let b = body.path.clone();
        tokio::task::spawn_blocking(move || files::open(&b)).await
    };
    let project = match opened {
        Ok(Ok(p)) => p,
        Ok(Err(e)) => return error(StatusCode::UNPROCESSABLE_ENTITY, e),
        Err(e) => return error(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    let status = {
        let mut s = st.studio.lock().unwrap();
        autosave_if_dirty(&mut s);
        s.load(project, Some(file), &Actor::human(), Source::Ui);
        s.saved_revision = s.session.revision().wrapping_sub(1);
        s.session.note_event(
            &Actor::human(),
            Source::Ui,
            "version_restored",
            json!({ "backup": body.path }),
        );
        s.file_json()
    };
    st.loaded();
    Json(status).into_response()
}
