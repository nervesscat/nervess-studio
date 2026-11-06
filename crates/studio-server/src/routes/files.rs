//! Project files under `/api/files`:
//! - `GET current` → `{path, name, dirty, revision, projects_dir, recovery}` (`recovery`: a newer
//!   autosave of this project, `{path, name, at}`, or null); `GET recent`, `GET autosaves` → `[{path, name, at}]`
//! - `POST new {name?}`, `POST open {path}`, `POST recover` (open the newer autosave, keeping the
//!   file it belongs to, unsaved), `POST save`, `POST save-as {path}` → the file status.
//!
//! Relative paths resolve inside `<data>/projects`. Replacing a project with unsaved changes
//! autosaves it first, so nothing is lost. Saving is not an edit: it is logged as an event.

use super::error;
use crate::project_files;
use crate::state::{AppState, Studio};
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::PathBuf;
use studio_core::{Actor, Source};
use studio_files::project as files;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/files/current", get(get_current))
        .route("/api/files/recent", get(get_recent))
        .route("/api/files/autosaves", get(get_autosaves))
        .route("/api/files/new", post(post_new))
        .route("/api/files/open", post(post_open))
        .route("/api/files/recover", post(post_recover))
        .route("/api/files/save", post(post_save))
        .route("/api/files/save-as", post(post_save_as))
}

pub use crate::project_files::resolve;

/// Autosaves the open project if it has unsaved changes (before it is replaced, at shutdown).
pub fn autosave_if_dirty(s: &mut Studio) {
    let (session, mut files) = s.files();
    files.autosave_if_dirty(session);
}

/// Autosaves every minute while the project has unsaved changes.
pub async fn autosave_loop(st: AppState) {
    let mut tick = tokio::time::interval(std::time::Duration::from_secs(60));
    tick.tick().await;
    loop {
        tick.tick().await;
        let job = {
            let s = st.studio.lock().unwrap();
            (s.dirty() && s.autosaved_revision != s.session.revision()).then(|| {
                (
                    s.data_dir.clone(),
                    s.path.clone(),
                    s.session.project().clone(),
                    s.session.revision(),
                )
            })
        };
        let Some((data_dir, path, project, revision)) = job else {
            continue;
        };
        let written = tokio::task::spawn_blocking(move || {
            files::autosave(&data_dir, path.as_deref(), &project)
        })
        .await;
        match written {
            Ok(Ok(_)) => st.studio.lock().unwrap().autosaved_revision = revision,
            Ok(Err(e)) => eprintln!("autosave failed: {e}"),
            Err(e) => eprintln!("autosave failed: {e}"),
        }
    }
}

async fn get_current(State(st): State<AppState>) -> Json<Value> {
    let s = st.studio.lock().unwrap();
    let mut v = s.file_json();
    v["projects_dir"] = json!(s.data_dir.join("projects"));
    v["recovery"] = json!(files::recovery(
        &s.data_dir,
        s.path.as_deref(),
        s.session.project()
    ));
    Json(v)
}

async fn get_recent(State(st): State<AppState>) -> Json<Value> {
    let dir = st.studio.lock().unwrap().data_dir.clone();
    Json(json!(files::recent(&dir)))
}

async fn get_autosaves(State(st): State<AppState>) -> Json<Value> {
    let dir = st.studio.lock().unwrap().data_dir.clone();
    Json(json!(files::autosaves(&dir)))
}

#[derive(Deserialize, Default)]
struct NewBody {
    name: Option<String>,
}

async fn post_new(State(st): State<AppState>, body: Option<Json<NewBody>>) -> Json<Value> {
    let body = body.map(|Json(b)| b).unwrap_or_default();
    let project = project_files::new_project(body.name.as_deref());
    let status = {
        let mut s = st.studio.lock().unwrap();
        let (session, mut files) = s.files();
        files.replace(session, project, None, &Actor::human(), Source::Ui)
    };
    st.changed();
    Json(status)
}

#[derive(Deserialize)]
struct PathBody {
    path: String,
}

async fn post_open(State(st): State<AppState>, Json(body): Json<PathBody>) -> Response {
    let data_dir = st.studio.lock().unwrap().data_dir.clone();
    let path = project_files::resolve_existing(&data_dir, &body.path);
    let opened = {
        let path = path.clone();
        tokio::task::spawn_blocking(move || files::open(&path)).await
    };
    let project = match opened {
        Ok(Ok(p)) => p,
        Ok(Err(e)) => return error(status_of(&e), e),
        Err(e) => return error(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    let status = {
        let mut s = st.studio.lock().unwrap();
        let (session, mut files) = s.files();
        files.replace(session, project, Some(path), &Actor::human(), Source::Ui)
    };
    st.changed();
    Json(status).into_response()
}

async fn post_recover(State(st): State<AppState>) -> Response {
    let (found, path) = {
        let s = st.studio.lock().unwrap();
        let found = files::recovery(&s.data_dir, s.path.as_deref(), s.session.project());
        (found, s.path.clone())
    };
    let Some(found) = found else {
        return error(StatusCode::NOT_FOUND, "no newer autosave of this project");
    };
    let project = match files::open(&found.path) {
        Ok(p) => p,
        Err(e) => return error(status_of(&e), e),
    };
    let status = {
        let mut s = st.studio.lock().unwrap();
        s.load(project, path, &Actor::human(), Source::Ui);
        // Recovered work is not saved yet.
        s.saved_revision = s.session.revision().wrapping_sub(1);
        s.file_json()
    };
    st.changed();
    Json(status).into_response()
}

async fn post_save(State(st): State<AppState>) -> Response {
    let path = st.studio.lock().unwrap().path.clone();
    match path {
        Some(p) => save_to(&st, p).await,
        None => error(
            StatusCode::CONFLICT,
            "the project has no file yet: use save-as",
        ),
    }
}

async fn post_save_as(State(st): State<AppState>, Json(body): Json<PathBody>) -> Response {
    if body.path.trim().is_empty() {
        return error(StatusCode::BAD_REQUEST, "path is empty");
    }
    let data_dir = st.studio.lock().unwrap().data_dir.clone();
    save_to(&st, resolve(&data_dir, &body.path)).await
}

async fn save_to(st: &AppState, path: PathBuf) -> Response {
    let (project, revision) = {
        let s = st.studio.lock().unwrap();
        (s.session.project().clone(), s.session.revision())
    };
    let name = project.name.clone();
    let saved = tokio::task::spawn_blocking(move || files::save(&path, &project)).await;
    let path = match saved {
        Ok(Ok(p)) => p,
        Ok(Err(e)) => return error(status_of(&e), e),
        Err(e) => return error(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    let status = {
        let mut s = st.studio.lock().unwrap();
        let (session, mut files) = s.files();
        files.saved(session, path, revision, &name, &Actor::human(), Source::Ui)
    };
    st.changed();
    Json(status).into_response()
}

fn status_of(e: &studio_files::Error) -> StatusCode {
    match e {
        studio_files::Error::Io { source, .. } if source.kind() == std::io::ErrorKind::NotFound => {
            StatusCode::NOT_FOUND
        }
        studio_files::Error::Io { .. } => StatusCode::INTERNAL_SERVER_ERROR,
        _ => StatusCode::UNPROCESSABLE_ENTITY,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn relative_paths_go_in_the_projects_folder() {
        let data = Path::new("/data");
        assert_eq!(
            resolve(data, "song.nervess"),
            PathBuf::from("/data/projects/song.nervess")
        );
        assert_eq!(
            resolve(data, "/abs/x.nervess"),
            PathBuf::from("/abs/x.nervess")
        );
    }
}
