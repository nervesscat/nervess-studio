//! Project files under `/api/files`:
//! - `GET current` → `{path, name, dirty, revision, projects_dir, recovery}` (`recovery`: a newer
//!   autosave of this project, `{path, name, at}`, or null); `GET recent`, `GET autosaves` → `[{path, name, at}]`
//! - `POST new {name?}`, `POST open {path}`, `POST recover` (open the newer autosave, keeping the
//!   file it belongs to, unsaved), `POST save`, `POST save-as {path}` → the file status.
//!
//! Relative paths resolve inside `<data>/projects`. Replacing a project with unsaved changes
//! autosaves it first, so nothing is lost. Saving is not an edit: it is logged as an event.

use super::error;
use crate::state::{AppState, Studio};
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use studio_core::{Actor, Project, Source};
use studio_files::project as files;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/files/current", get(get_current))
        .route("/api/files/recent", get(get_recent))
        .route("/api/files/recent/forget", post(post_forget_recent))
        .route("/api/files/autosaves", get(get_autosaves))
        .route("/api/files/backups", get(get_backups))
        .route("/api/files/new", post(post_new))
        .route("/api/files/open", post(post_open))
        .route("/api/files/recover", post(post_recover))
        .route("/api/files/save", post(post_save))
        .route("/api/files/save-as", post(post_save_as))
}

/// A path from a request: absolute as given, relative inside `<data>/projects`.
pub fn resolve(data_dir: &Path, path: &str) -> PathBuf {
    let p = PathBuf::from(path.trim());
    if p.is_absolute() {
        p
    } else {
        data_dir.join("projects").join(p)
    }
}

/// Autosaves the open project if it has unsaved changes (before it is replaced, at shutdown).
pub fn autosave_if_dirty(s: &mut Studio) {
    if !s.dirty() || s.autosaved_revision == s.session.revision() {
        return;
    }
    let to = s.autosave_target();
    match files::autosave_at(&to, s.path.as_deref(), s.session.project()) {
        Ok(_) => {
            let r = s.session.revision();
            s.mark_autosaved(r);
        }
        Err(e) => tracing::error!("autosave failed: {e}"),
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

#[derive(Deserialize, Default)]
struct ForgetBody {
    path: Option<String>,
}

/// Takes one project off the recent list (`{path}`), or clears it (`{}`); answers the list.
async fn post_forget_recent(
    State(st): State<AppState>,
    body: Option<Json<ForgetBody>>,
) -> Response {
    let body = body.map(|Json(b)| b).unwrap_or_default();
    let dir = st.studio.lock().unwrap().data_dir.clone();
    let path = body.path.as_deref().map(|p| resolve(&dir, p));
    match files::forget_recent(&dir, path.as_deref()) {
        Ok(()) => Json(json!(files::recent(&dir))).into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn get_autosaves(State(st): State<AppState>) -> Json<Value> {
    let dir = st.studio.lock().unwrap().data_dir.clone();
    Json(json!(files::autosaves(&dir)))
}

/// The open project's backups (the versions its saves replaced), newest first; none while it
/// has no file.
async fn get_backups(State(st): State<AppState>) -> Json<Value> {
    let path = st.studio.lock().unwrap().path.clone();
    Json(json!(path.map(|p| files::backups(&p)).unwrap_or_default()))
}

#[derive(Deserialize, Default)]
struct NewBody {
    name: Option<String>,
}

async fn post_new(State(st): State<AppState>, body: Option<Json<NewBody>>) -> Json<Value> {
    let body = body.map(|Json(b)| b).unwrap_or_default();
    let mut project = Project::default();
    if let Some(name) = body.name.filter(|n| !n.trim().is_empty()) {
        project.name = name.trim().into();
    }
    let status = {
        let mut s = st.studio.lock().unwrap();
        autosave_if_dirty(&mut s);
        s.load(project, None, &Actor::human(), Source::Ui);
        s.file_json()
    };
    st.loaded();
    Json(status)
}

#[derive(Deserialize)]
struct PathBody {
    path: String,
}

async fn post_open(State(st): State<AppState>, Json(body): Json<PathBody>) -> Response {
    let data_dir = st.studio.lock().unwrap().data_dir.clone();
    let path = resolve(&data_dir, &body.path);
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
        autosave_if_dirty(&mut s);
        let name = project.name.clone();
        s.load(project, Some(path.clone()), &Actor::human(), Source::Ui);
        if let Err(e) = files::add_recent(&s.data_dir, &path, &name) {
            tracing::warn!("recent projects: {e}");
        }
        s.file_json()
    };
    st.loaded();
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
    st.loaded();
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
    let path = resolve(&data_dir, &body.path);
    if name_after_file(&st, &path) {
        st.changed();
    }
    save_to(&st, path).await
}

/// A project still called "Untitled" takes the name it is saved under ("My Song.nervess" →
/// "My Song"), so the title bar and the export's file name follow, as in other DAWs. A project
/// the human or an agent named keeps its name. The rename is a command (one undo step).
fn name_after_file(st: &AppState, path: &Path) -> bool {
    let Some(stem) = files::with_extension(path)
        .file_stem()
        .map(|s| s.to_string_lossy().trim().to_string())
    else {
        return false;
    };
    let mut s = st.studio.lock().unwrap();
    if stem.is_empty() || s.session.project().name != Project::default().name {
        return false;
    }
    let rename = studio_core::Command::SetProjectName { name: stem };
    s.session
        .execute(&Actor::human(), Source::Ui, rename)
        .is_ok()
}

async fn save_to(st: &AppState, path: PathBuf) -> Response {
    // Plugins' latest state goes into the project first.
    let studio = st.studio.clone();
    if let Ok(true) =
        tokio::task::spawn_blocking(move || crate::plugins::flush_states(&studio)).await
    {
        st.changed();
    }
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
        // Saved: the autosave it had while untitled is saved work now.
        if let Some(auto) = s.untitled_autosave.take() {
            let _ = studio_files::recovery::discard(&s.data_dir, &auto);
        }
        s.path = Some(path.clone());
        // Edits made while writing keep the project dirty.
        s.saved_revision = revision;
        s.autosaved_at = None;
        if let Err(e) = files::add_recent(&s.data_dir, &path, &name) {
            tracing::warn!("recent projects: {e}");
        }
        s.session.note_event(
            &Actor::human(),
            Source::Ui,
            "project_saved",
            json!({ "path": path }),
        );
        s.file_json()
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
