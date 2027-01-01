//! MIDI files:
//! - `POST /api/import/midi`: the file as the raw body (`?at=&instrument=&drum_instrument=&set_tempo=`),
//!   or JSON `{path, at?, instrument?, drum_instrument?, set_tempo?}`. Adds the file's tracks,
//!   clips and notes as one batch of commands (one undo step) → `{outcomes, tracks, notes,
//!   tempo_bpm (taken from the file, or null), file_tempo_bpm, length_beats, path}`.
//! - `POST /api/export/midi {path?, tracks?}`: writes the file (→ `{path}`), or answers with the
//!   file itself (`audio/midi`) when no path is given.

use super::error;
use crate::routes::files::resolve;
use crate::state::AppState;
use axum::body::Bytes;
use axum::extract::{Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;
use studio_core::{Actor, Id, Source};
use studio_files::midi::{self, ImportOptions};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/import/midi", post(post_import))
        .route("/api/export/midi", post(post_export))
}

#[derive(Deserialize)]
struct ImportBody {
    path: String,
    #[serde(flatten)]
    opts: ImportOptions,
}

async fn post_import(
    State(st): State<AppState>,
    Query(query): Query<ImportOptions>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let is_json = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("application/json"));
    let (bytes, opts, path) = if is_json {
        let req: ImportBody = match serde_json::from_slice(&body) {
            Ok(b) => b,
            Err(e) => return error(StatusCode::BAD_REQUEST, e),
        };
        let data_dir = st.studio.lock().unwrap().data_dir.clone();
        let path = resolve(&data_dir, &req.path);
        match tokio::fs::read(&path).await {
            Ok(b) => (b, req.opts, Some(path)),
            Err(e) => return error(StatusCode::NOT_FOUND, format!("{}: {e}", path.display())),
        }
    } else {
        (body.to_vec(), query, None)
    };

    let res = {
        let mut s = st.studio.lock().unwrap();
        let imported = match midi::import(s.session.project(), &bytes, &opts) {
            Ok(i) => i,
            Err(e) => return error(StatusCode::UNPROCESSABLE_ENTITY, e),
        };
        let summary = json!({
            "tracks": imported.tracks,
            "notes": imported.notes,
            "tempo_bpm": imported.tempo_bpm,
            "file_tempo_bpm": imported.file_tempo_bpm,
            "length_beats": imported.length_beats,
            "path": path,
        });
        s.session
            .execute_batch(&Actor::human(), Source::Ui, imported.commands)
            .map(|outcomes| (outcomes, summary))
    };
    match res {
        Ok((outcomes, mut summary)) => {
            st.changed();
            summary["outcomes"] = json!(outcomes);
            Json(summary).into_response()
        }
        Err(e) => error(StatusCode::UNPROCESSABLE_ENTITY, e),
    }
}

#[derive(Deserialize, Default)]
struct ExportBody {
    path: Option<String>,
    tracks: Option<Vec<Id>>,
}

async fn post_export(State(st): State<AppState>, body: Option<Json<ExportBody>>) -> Response {
    let body = body.map(|Json(b)| b).unwrap_or_default();
    let (project, data_dir) = {
        let s = st.studio.lock().unwrap();
        (s.session.project().clone(), s.data_dir.clone())
    };
    let bytes = midi::export(&project, body.tracks.as_deref());
    let Some(path) = body.path.filter(|p| !p.trim().is_empty()) else {
        let name = studio_files::project::file_stem(&project.name);
        let disposition = format!("attachment; filename=\"{name}.mid\"");
        return (
            [
                (header::CONTENT_TYPE, "audio/midi".to_string()),
                (header::CONTENT_DISPOSITION, disposition),
            ],
            bytes,
        )
            .into_response();
    };
    let mut path = resolve(&data_dir, &path);
    if path.extension().is_none() {
        path.set_extension("mid");
    }
    let written = {
        let path = path.clone();
        tokio::task::spawn_blocking(move || studio_files::write_atomic(&path, &bytes)).await
    };
    match written {
        Ok(Ok(())) => {
            st.studio.lock().unwrap().session.note_event(
                &Actor::human(),
                Source::Ui,
                "export_midi",
                json!({ "path": path, "tracks": body.tracks }),
            );
            Json(json!({ "path": path })).into_response()
        }
        Ok(Err(e)) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}
