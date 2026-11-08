//! DAWproject files (`.dawproject`, the interchange format of Bitwig, Studio One, Cubase, ...):
//! - `POST /api/import/dawproject`: the file as the raw body (`?at=&whole_project=&name=`), or
//!   JSON `{path, at?, whole_project?}`. Adds the file's tracks, devices, mixer and clips (and,
//!   into an empty project, its name, tempo map, markers and master) as one batch of commands,
//!   one undo step. Embedded audio goes to `<data>/imports/<name> <time>/`. → `{outcomes,
//!   tracks, clips, notes, tempo_bpm, plugins, warnings, audio_dir, path}`.
//! - `POST /api/export/dawproject {path?}`: writes the file (→ `{path, tracks, clips, ...}`), or
//!   answers with the file itself (`application/zip`) when no path is given.

use super::error;
use crate::routes::files::resolve;
use crate::state::AppState;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;
use studio_core::{Actor, Source};
use studio_files::dawproject::{self, ImportOptions, EXTENSION};

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/import/dawproject",
            // Projects carry their audio: allow as much as a sample upload.
            post(post_import).layer(DefaultBodyLimit::max(studio_files::samples::MAX_BYTES)),
        )
        .route("/api/export/dawproject", post(post_export))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ImportQuery {
    at: f64,
    whole_project: Option<bool>,
    /// The file's name, for the audio folder (a raw upload has none).
    name: Option<String>,
}

#[derive(Deserialize)]
struct ImportBody {
    path: String,
    #[serde(flatten)]
    query: ImportQuery,
}

async fn post_import(
    State(st): State<AppState>,
    Query(query): Query<ImportQuery>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let is_json = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("application/json"));
    let data_dir = st.studio.lock().unwrap().data_dir.clone();
    let (bytes, query, path) = if is_json {
        let req: ImportBody = match serde_json::from_slice(&body) {
            Ok(b) => b,
            Err(e) => return error(StatusCode::BAD_REQUEST, e),
        };
        let path = resolve(&data_dir, &req.path);
        match tokio::fs::read(&path).await {
            Ok(b) => (b, req.query, Some(path)),
            Err(e) => return error(StatusCode::NOT_FOUND, format!("{}: {e}", path.display())),
        }
    } else {
        (body.to_vec(), query, None)
    };
    let name = path
        .as_ref()
        .and_then(|p| p.file_stem())
        .map(|s| s.to_string_lossy().into_owned())
        .or(query.name.clone())
        .unwrap_or_else(|| "import".into());
    let audio_dir = dawproject::import_dir(&data_dir, &name);
    let opts = ImportOptions {
        audio_dir: audio_dir.clone(),
        base_dir: path
            .as_ref()
            .and_then(|p| p.parent())
            .map(|p| p.to_path_buf()),
        at: query.at.max(0.0),
        whole_project: query.whole_project,
    };

    // Parsing and unpacking the audio is file work: off the async threads, against a copy.
    let project = st.studio.lock().unwrap().session.project().clone();
    let imported = match tokio::task::spawn_blocking(move || {
        dawproject::import(&project, &bytes, &opts)
    })
    .await
    {
        Ok(Ok(i)) => i,
        Ok(Err(e)) => return error(StatusCode::UNPROCESSABLE_ENTITY, e),
        Err(e) => return error(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    let summary = json!({
        "application": imported.application,
        "name": imported.name,
        "tracks": imported.tracks,
        "clips": imported.clips,
        "notes": imported.notes,
        "tempo_bpm": imported.tempo_bpm,
        "length_beats": imported.length_beats,
        "plugins": imported.plugins,
        "warnings": imported.warnings,
        "audio_dir": (!imported.audio_files.is_empty()).then_some(&audio_dir),
        "path": path,
    });
    let res = st.studio.lock().unwrap().session.execute_batch(
        &Actor::human(),
        Source::Ui,
        imported.commands,
    );
    match res {
        Ok(outcomes) => {
            st.changed();
            let mut summary = summary;
            summary["outcomes"] = json!(outcomes);
            Json(summary).into_response()
        }
        Err(e) => error(StatusCode::UNPROCESSABLE_ENTITY, e),
    }
}

#[derive(Deserialize, Default)]
struct ExportBody {
    path: Option<String>,
}

async fn post_export(State(st): State<AppState>, body: Option<Json<ExportBody>>) -> Response {
    let body = body.map(|Json(b)| b).unwrap_or_default();
    let (project, data_dir, base) = {
        let s = st.studio.lock().unwrap();
        (
            s.session.project().clone(),
            s.data_dir.clone(),
            s.sample_dir(),
        )
    };
    let name = studio_files::project::file_stem(&project.name);
    let target = body.path.filter(|p| !p.trim().is_empty()).map(|p| {
        let mut path = resolve(&data_dir, &p);
        if path.extension().is_none() {
            path.set_extension(EXTENSION);
        }
        path
    });
    let written = {
        let target = target.clone();
        tokio::task::spawn_blocking(move || {
            let (bytes, report) = dawproject::export(&project, Some(&base))?;
            if let Some(path) = &target {
                studio_files::write_atomic(path, &bytes)?;
            }
            Ok::<_, studio_files::Error>((bytes, report))
        })
        .await
    };
    let (bytes, report) = match written {
        Ok(Ok(r)) => r,
        Ok(Err(e)) => return error(StatusCode::INTERNAL_SERVER_ERROR, e),
        Err(e) => return error(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    st.studio.lock().unwrap().session.note_event(
        &Actor::human(),
        Source::Ui,
        "export_dawproject",
        json!({ "path": target }),
    );
    match target {
        None => {
            let disposition = format!("attachment; filename=\"{name}.{EXTENSION}\"");
            (
                [
                    (header::CONTENT_TYPE, "application/zip".to_string()),
                    (header::CONTENT_DISPOSITION, disposition),
                ],
                bytes,
            )
                .into_response()
        }
        Some(path) => {
            let mut out = serde_json::to_value(&report).unwrap_or_default();
            out["path"] = json!(path);
            Json(out).into_response()
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::routes;
    use crate::state::{AppState, Studio};
    use crate::transport::{Audio, AudioMode};
    use axum::body::{to_bytes, Body};
    use axum::http::{header, Request, StatusCode};
    use serde_json::{json, Value};
    use studio_core::{Actor, Command, Project, Session, Source, TrackKind};
    use tower::ServiceExt;

    #[tokio::test]
    async fn export_and_import_round_trip() {
        let dir =
            std::env::temp_dir().join(format!("studio-http-dawproject-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut session = Session::new(Project::default());
        session
            .execute_batch(
                &Actor::human(),
                Source::Script,
                vec![
                    Command::SetTempo { bpm: 133.0 },
                    Command::AddTrack {
                        name: "Bass".into(),
                        kind: TrackKind::Instrument,
                        color: None,
                        index: None,
                    },
                ],
            )
            .unwrap();
        let app = routes::app(AppState::new(
            Studio::new(session, dir.clone()),
            Audio::open(AudioMode::Silent),
            None,
        ));
        // Download the file...
        let resp = app
            .clone()
            .oneshot(
                Request::post("/api/export/dawproject")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(resp.headers()[header::CONTENT_TYPE], "application/zip");
        let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        assert_eq!(&bytes[..2], b"PK");

        // ...and upload it back: into a project with content it adds the tracks only.
        let resp = app
            .clone()
            .oneshot(
                Request::post("/api/import/dawproject?at=4&name=song")
                    .body(Body::from(bytes.clone()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let v: Value =
            serde_json::from_slice(&to_bytes(resp.into_body(), usize::MAX).await.unwrap()).unwrap();
        assert_eq!(v["tracks"], 1);
        assert_eq!(v["tempo_bpm"], 133.0);

        // To a path, by JSON.
        let req = Request::post("/api/export/dawproject")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(json!({ "path": "out/song" }).to_string()))
            .unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let v: Value =
            serde_json::from_slice(&to_bytes(resp.into_body(), usize::MAX).await.unwrap()).unwrap();
        assert!(v["path"].as_str().unwrap().ends_with("song.dawproject"));
        assert_eq!(v["tracks"], 2);

        let bad = app
            .oneshot(
                Request::post("/api/import/dawproject")
                    .body(Body::from("nope"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(bad.status(), StatusCode::UNPROCESSABLE_ENTITY);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
