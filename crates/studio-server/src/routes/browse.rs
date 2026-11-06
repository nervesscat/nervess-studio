//! Folders for the Open and Save dialogs, so they browse the disk the same way in a browser and
//! in the desktop shell:
//! - `GET /api/files/browse?dir=` → `{dir, parent, entries: [{name, path, kind, bytes,
//!   modified}], places: [{name, path}]}`: the subfolders (`kind` "folder") and `.nervess`
//!   projects ("project") of `dir` (default: the studio's projects folder), and the usual
//!   starting points.
//! - `POST /api/files/folder {path}` makes a folder (and its parents) → the listing of it.

use super::error;
use crate::state::AppState;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;
use std::path::PathBuf;
use studio_files::browse;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/files/browse", get(get_browse))
        .route("/api/files/folder", post(post_folder))
}

#[derive(Deserialize)]
struct BrowseQuery {
    dir: Option<String>,
}

fn listing(data_dir: PathBuf, dir: PathBuf) -> Response {
    match browse::list(&dir) {
        Ok(l) => {
            let mut v = json!(l);
            v["places"] = json!(browse::places(&data_dir));
            Json(v).into_response()
        }
        Err(e) => error(StatusCode::NOT_FOUND, format!("{}: {e}", dir.display())),
    }
}

async fn get_browse(State(st): State<AppState>, Query(q): Query<BrowseQuery>) -> Response {
    let data_dir = st.studio.lock().unwrap().data_dir.clone();
    let dir = match q.dir.filter(|d| !d.trim().is_empty()) {
        Some(d) => super::files::resolve(&data_dir, d.trim()),
        None => {
            let p = data_dir.join("projects");
            let _ = std::fs::create_dir_all(&p);
            p
        }
    };
    tokio::task::spawn_blocking(move || listing(data_dir, dir))
        .await
        .unwrap_or_else(|e| error(StatusCode::INTERNAL_SERVER_ERROR, e))
}

#[derive(Deserialize)]
struct FolderBody {
    path: String,
}

async fn post_folder(State(st): State<AppState>, Json(body): Json<FolderBody>) -> Response {
    if body.path.trim().is_empty() {
        return error(StatusCode::BAD_REQUEST, "path is empty");
    }
    let data_dir = st.studio.lock().unwrap().data_dir.clone();
    let dir = super::files::resolve(&data_dir, body.path.trim());
    if let Err(e) = std::fs::create_dir_all(&dir) {
        return error(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("{}: {e}", dir.display()),
        );
    }
    listing(data_dir, dir)
}
