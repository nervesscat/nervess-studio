//! The open project's audio files under `/api/media`:
//! - `GET` → `{base, files, missing}`: every audio file its clips and frozen tracks play,
//!   `[{source, path, exists, bytes, uses, tracks}]`, the folder relative sources resolve in, and
//!   how many are missing.
//! - `POST search {folders?}` looks for the missing ones by name in `folders` (default: the
//!   project's folder and the one above, the data dir's projects and samples, ~/Music) and
//!   their subfolders → `{folders, found: [{source, candidates}]}`.
//! - `POST relink {links: [{from, to}]}` points every clip playing `from` at the file `to`
//!   (relative to the project's folder when inside it), all in one undo step → like `GET`.

use super::error;
use crate::state::AppState;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::PathBuf;
use studio_core::{Actor, Command, Source};
use studio_files::media;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/media", get(get_media))
        .route("/api/media/search", post(post_search))
        .route("/api/media/relink", post(post_relink))
}

fn media_json(base: &std::path::Path, files: Vec<media::MediaFile>) -> Value {
    let missing = files.iter().filter(|f| !f.exists).count();
    json!({ "base": base, "files": files, "missing": missing })
}

async fn get_media(State(st): State<AppState>) -> Json<Value> {
    let (project, base) = {
        let s = st.studio.lock().unwrap();
        (s.session.project().clone(), s.sample_dir())
    };
    let v = tokio::task::spawn_blocking(move || media_json(&base, media::pool(&project, &base)))
        .await
        .unwrap_or(Value::Null);
    Json(v)
}

#[derive(Deserialize, Default)]
struct SearchBody {
    folders: Option<Vec<PathBuf>>,
}

async fn post_search(State(st): State<AppState>, body: Option<Json<SearchBody>>) -> Json<Value> {
    let body = body.map(|Json(b)| b).unwrap_or_default();
    let (project, base, data) = {
        let s = st.studio.lock().unwrap();
        (
            s.session.project().clone(),
            s.sample_dir(),
            s.data_dir.clone(),
        )
    };
    let v = tokio::task::spawn_blocking(move || {
        let folders = body
            .folders
            .filter(|f| !f.is_empty())
            .unwrap_or_else(|| media::default_folders(&base, &data));
        let sources: Vec<String> = media::missing(&project, &base)
            .into_iter()
            .map(|m| m.source)
            .collect();
        json!({ "folders": folders, "found": media::search(&sources, &folders) })
    })
    .await
    .unwrap_or(Value::Null);
    Json(v)
}

#[derive(Deserialize)]
struct Link {
    from: String,
    to: PathBuf,
}

#[derive(Deserialize)]
struct RelinkBody {
    links: Vec<Link>,
}

async fn post_relink(State(st): State<AppState>, Json(body): Json<RelinkBody>) -> Response {
    if body.links.is_empty() {
        return error(StatusCode::BAD_REQUEST, "no links");
    }
    if let Some(l) = body.links.iter().find(|l| !l.to.is_file()) {
        return error(
            StatusCode::NOT_FOUND,
            format!("{} is not a file", l.to.display()),
        );
    }
    let res = {
        let mut s = st.studio.lock().unwrap();
        let base = s.sample_dir();
        let commands: Vec<Command> = body
            .links
            .iter()
            .map(|l| Command::RelinkAudio {
                from: l.from.clone(),
                to: media::source_for(&base, &l.to),
            })
            .collect();
        s.session
            .execute_batch(&Actor::human(), Source::Ui, commands)
            .map(|_| (s.session.project().clone(), base))
    };
    match res {
        Ok((project, base)) => {
            st.changed();
            Json(media_json(&base, media::pool(&project, &base))).into_response()
        }
        Err(e) => error(StatusCode::UNPROCESSABLE_ENTITY, e),
    }
}
