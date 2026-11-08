//! Unsaved work and autosave settings under `/api/files`:
//! - `GET unsaved` → `{crashed, items}`: `crashed` is the last session that did not stop cleanly
//!   (`{pid, started}`, until dismissed) or null; `items` the autosaves newer than their project
//!   file, `[{autosave, source, name, at, saved_at, tracks, clips}]`, newest first.
//! - `POST unsaved/open {autosave}` opens one, as unsaved changes to its file (`source`), and
//!   answers the file status; `POST unsaved/discard {autosave?}` deletes one (or all) and
//!   answers the list; `POST unsaved/dismiss` forgets the crash, keeping the autosaves.
//! - `GET autosave-settings` → `{enabled, interval_secs, idle_secs, backups_keep}`; `POST` the same (any
//!   subset) to change them.

use super::error;
use super::files::autosave_if_dirty;
use crate::autosave::{self, Settings};
use crate::state::AppState;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use studio_core::{Actor, Source};
use studio_files::{project as files, recovery};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/files/unsaved", get(get_unsaved))
        .route("/api/files/unsaved/open", post(post_open))
        .route("/api/files/unsaved/discard", post(post_discard))
        .route("/api/files/unsaved/dismiss", post(post_dismiss))
        .route(
            "/api/files/autosave-settings",
            get(get_settings).post(post_settings),
        )
}

fn data_dir(st: &AppState) -> PathBuf {
    st.studio.lock().unwrap().data_dir.clone()
}

pub fn unsaved_json(data_dir: &Path) -> Value {
    json!({
        "crashed": recovery::crashed(data_dir),
        "items": recovery::unsaved_work(data_dir),
    })
}

async fn get_unsaved(State(st): State<AppState>) -> Json<Value> {
    Json(unsaved_json(&data_dir(&st)))
}

#[derive(Deserialize, Default)]
struct AutosaveBody {
    autosave: Option<PathBuf>,
}

async fn post_open(State(st): State<AppState>, Json(body): Json<AutosaveBody>) -> Response {
    let dir = data_dir(&st);
    let Some(auto) = body.autosave else {
        return error(StatusCode::BAD_REQUEST, "autosave is missing");
    };
    if !recovery::is_autosave(&dir, &auto) {
        return error(StatusCode::NOT_FOUND, "no such autosave");
    }
    let opened = {
        let auto = auto.clone();
        tokio::task::spawn_blocking(move || files::open(&auto)).await
    };
    let project = match opened {
        Ok(Ok(p)) => p,
        Ok(Err(e)) => return error(StatusCode::UNPROCESSABLE_ENTITY, e),
        Err(e) => return error(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    let source = recovery::meta(&auto).and_then(|m| m.source);
    let status = {
        let mut s = st.studio.lock().unwrap();
        // The project being replaced keeps its own unsaved changes.
        if s.path != source || s.session.project().name != project.name {
            autosave_if_dirty(&mut s);
        }
        let untitled = source.is_none();
        s.load(project, source, &Actor::human(), Source::Ui);
        // Never saved: it keeps autosaving where it was found.
        if untitled {
            s.untitled_autosave = Some(auto.clone());
        }
        // Recovered work is not saved yet; it is already autosaved.
        s.saved_revision = s.session.revision().wrapping_sub(1);
        s.autosaved_revision = s.session.revision();
        s.session.note_event(
            &Actor::human(),
            Source::Ui,
            "unsaved_work_recovered",
            json!({ "autosave": auto }),
        );
        s.file_json()
    };
    recovery::dismiss_crash(&dir);
    st.loaded();
    Json(status).into_response()
}

async fn post_discard(State(st): State<AppState>, body: Option<Json<AutosaveBody>>) -> Response {
    let dir = data_dir(&st);
    let body = body.map(|Json(b)| b).unwrap_or_default();
    let targets: Vec<PathBuf> = match body.autosave {
        Some(p) => vec![p],
        None => recovery::unsaved_work(&dir)
            .into_iter()
            .map(|u| u.autosave)
            .collect(),
    };
    for t in &targets {
        if let Err(e) = recovery::discard(&dir, t) {
            return error(StatusCode::NOT_FOUND, e);
        }
    }
    if recovery::unsaved_work(&dir).is_empty() {
        recovery::dismiss_crash(&dir);
    }
    st.studio.lock().unwrap().session.note_event(
        &Actor::human(),
        Source::Ui,
        "unsaved_work_discarded",
        json!({ "autosaves": targets }),
    );
    Json(unsaved_json(&dir)).into_response()
}

async fn post_dismiss(State(st): State<AppState>) -> Json<Value> {
    let dir = data_dir(&st);
    recovery::dismiss_crash(&dir);
    Json(unsaved_json(&dir))
}

async fn get_settings(State(st): State<AppState>) -> Json<Value> {
    Json(json!(autosave::load_settings(&data_dir(&st))))
}

#[derive(Deserialize)]
struct SettingsBody {
    enabled: Option<bool>,
    interval_secs: Option<u64>,
    idle_secs: Option<u64>,
    backups_keep: Option<usize>,
}

async fn post_settings(State(st): State<AppState>, Json(body): Json<SettingsBody>) -> Response {
    let dir = data_dir(&st);
    let cur = autosave::load_settings(&dir);
    let next = Settings {
        enabled: body.enabled.unwrap_or(cur.enabled),
        interval_secs: body.interval_secs.unwrap_or(cur.interval_secs),
        idle_secs: body.idle_secs.unwrap_or(cur.idle_secs),
        backups_keep: body.backups_keep.unwrap_or(cur.backups_keep),
    };
    match autosave::save_settings(&dir, next) {
        Ok(s) => Json(json!(s)).into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}
