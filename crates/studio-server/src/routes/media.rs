//! The open project's audio files under `/api/media`:
//! - `GET` → `{base, files, missing}`: every audio file its clips and frozen tracks play,
//!   `[{source, path, exists, bytes, uses, tracks}]`, the folder relative sources resolve in, and
//!   how many are missing.
//! - `POST search {folders?}` looks for the missing ones by name in `folders` (default: the
//!   project's folder and the one above, the data dir's projects and samples, ~/Music) and
//!   their subfolders → `{folders, found: [{source, candidates}]}`.
//! - `POST relink {links: [{from, to}]}` points every clip playing `from` at the file `to`
//!   (relative to the project's folder when inside it), all in one undo step → like `GET`.
//! - `POST consolidate {dry_run?}` copies every audio file from outside the project's folder
//!   into `<project folder>/Audio` and relinks the clips to the copies (one undo step) →
//!   `{copies, in_pool, missing, bytes, applied}`; 409 while the project has no file.
//! - `GET unused` → `[{path, bytes}]`: files in `Audio/` that neither the project nor any kept
//!   version of it plays; `POST unused/remove {paths}` deletes those → `{freed}`.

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
use studio_files::{consolidate, media};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/media", get(get_media))
        .route("/api/media/search", post(post_search))
        .route("/api/media/relink", post(post_relink))
        .route("/api/media/consolidate", post(post_consolidate))
        .route("/api/media/unused", get(get_unused))
        .route("/api/media/unused/remove", post(post_remove_unused))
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

/// The project, its file and its folder; `None` while it has no file.
fn with_file(st: &AppState) -> Option<(studio_core::Project, PathBuf, PathBuf)> {
    let s = st.studio.lock().unwrap();
    let file = s.path.clone()?;
    Some((s.session.project().clone(), file, s.sample_dir()))
}

#[derive(Deserialize, Default)]
struct ConsolidateBody {
    #[serde(default)]
    dry_run: bool,
}

async fn post_consolidate(
    State(st): State<AppState>,
    body: Option<Json<ConsolidateBody>>,
) -> Response {
    let dry_run = body.map(|Json(b)| b.dry_run).unwrap_or(false);
    let Some((project, _, dir)) = with_file(&st) else {
        return error(
            StatusCode::CONFLICT,
            "save the project first: its audio goes next to its file",
        );
    };
    let planned = tokio::task::spawn_blocking(move || {
        let plan = consolidate::plan(&project, &dir);
        if !dry_run {
            consolidate::copy(&plan)?;
        }
        Ok::<_, studio_files::Error>(plan)
    })
    .await;
    let plan = match planned {
        Ok(Ok(p)) => p,
        Ok(Err(e)) => return error(StatusCode::INTERNAL_SERVER_ERROR, e),
        Err(e) => return error(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    let commands = plan.commands();
    if !dry_run && !commands.is_empty() {
        let res =
            st.studio
                .lock()
                .unwrap()
                .session
                .execute_batch(&Actor::human(), Source::Ui, commands);
        if let Err(e) = res {
            return error(StatusCode::UNPROCESSABLE_ENTITY, e);
        }
        st.changed();
    }
    Json(json!({
        "bytes": plan.bytes(),
        "copies": plan.copies,
        "in_pool": plan.in_pool,
        "missing": plan.missing,
        "applied": !dry_run,
    }))
    .into_response()
}

async fn get_unused(State(st): State<AppState>) -> Json<Value> {
    let Some((project, file, dir)) = with_file(&st) else {
        return Json(json!([]));
    };
    let v = tokio::task::spawn_blocking(move || {
        json!(consolidate::unused(&project, Some(&file), &dir))
    })
    .await
    .unwrap_or(Value::Null);
    Json(v)
}

#[derive(Deserialize)]
struct RemoveBody {
    paths: Vec<PathBuf>,
}

async fn post_remove_unused(State(st): State<AppState>, Json(body): Json<RemoveBody>) -> Response {
    let Some((project, file, dir)) = with_file(&st) else {
        return error(StatusCode::CONFLICT, "the project has no file");
    };
    let paths = body.paths.clone();
    let removed = tokio::task::spawn_blocking(move || {
        consolidate::remove_unused(&project, Some(&file), &dir, &paths)
    })
    .await;
    match removed {
        Ok(Ok(freed)) => {
            st.studio.lock().unwrap().session.note_event(
                &Actor::human(),
                Source::Ui,
                "unused_audio_removed",
                json!({ "paths": body.paths, "freed": freed }),
            );
            Json(json!({ "freed": freed })).into_response()
        }
        Ok(Err(e)) => error(StatusCode::NOT_FOUND, e),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}
