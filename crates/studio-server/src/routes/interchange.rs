//! Other DAWs' projects in, scores out:
//! - `POST /api/import/project?format=flp|als|rpp|dawproject|musicxml&at=&whole_project=&name=`: the file as
//!   the raw body (or JSON `{path, at?, whole_project?}`, the format from the extension). Adds
//!   it as one batch of commands, one undo step → `{format, application, name, tempo_bpm,
//!   tracks, clips, notes, plugins, warnings, outcomes, path}`.
//! - `POST /api/export/musicxml {path?, tracks?, grid?, compressed?}`: the MIDI clips as a MusicXML
//!   score, written to `path` (→ `{path, parts, measures, notes}`) or answered as the file. With
//!   `compressed` (or a `.mxl` path) it is the compressed `.mxl` zip instead of plain XML.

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
use studio_core::{Actor, Id, Source};
use studio_files::interchange::{self, Format};
use studio_files::{dawproject, musicxml};

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/import/project",
            post(post_import).layer(DefaultBodyLimit::max(studio_files::samples::MAX_BYTES)),
        )
        .route("/api/export/musicxml", post(post_musicxml))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ImportQuery {
    format: Option<String>,
    at: f64,
    whole_project: Option<bool>,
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
    let format = query
        .format
        .as_deref()
        .and_then(Format::named)
        .or_else(|| path.as_deref().and_then(Format::of_path))
        .or_else(|| {
            query
                .name
                .as_deref()
                .and_then(|n| Format::of_path(std::path::Path::new(n)))
        });
    let Some(format) = format else {
        return error(
            StatusCode::BAD_REQUEST,
            "which format? give ?format=dawproject, flp, als, rpp or musicxml (or a file name with its extension)",
        );
    };
    let name = path
        .as_ref()
        .and_then(|p| p.file_stem())
        .map(|s| s.to_string_lossy().into_owned())
        .or(query.name.clone())
        .unwrap_or_else(|| "import".into());
    let opts = interchange::Options {
        at: query.at.max(0.0),
        whole_project: query.whole_project,
        base_dir: path
            .as_ref()
            .and_then(|p| p.parent())
            .map(|p| p.to_path_buf()),
        audio_dir: dawproject::import_dir(&data_dir, &name),
    };
    let project = st.studio.lock().unwrap().session.project().clone();
    let summary = match tokio::task::spawn_blocking(move || {
        interchange::import(format, &project, &bytes, &opts)
    })
    .await
    {
        Ok(Ok(s)) => s,
        Ok(Err(e)) => return error(StatusCode::UNPROCESSABLE_ENTITY, e),
        Err(e) => return error(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    let mut out = serde_json::to_value(&summary).unwrap_or_default();
    out["path"] = json!(path);
    let res = st.studio.lock().unwrap().session.execute_batch(
        &Actor::human(),
        Source::Ui,
        summary.commands,
    );
    match res {
        Ok(outcomes) => {
            st.changed();
            out["outcomes"] = json!(outcomes);
            Json(out).into_response()
        }
        Err(e) => error(StatusCode::UNPROCESSABLE_ENTITY, e),
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ScoreBody {
    path: Option<String>,
    tracks: Option<Vec<Id>>,
    grid: Option<u32>,
    /// A compressed `.mxl` (a zip holding the score) rather than plain `.musicxml`. A `path`
    /// ending in `.mxl` is compressed too.
    compressed: Option<bool>,
}

async fn post_musicxml(State(st): State<AppState>, body: Option<Json<ScoreBody>>) -> Response {
    let body = body.map(|Json(b)| b).unwrap_or_default();
    let (project, data_dir) = {
        let s = st.studio.lock().unwrap();
        (s.session.project().clone(), s.data_dir.clone())
    };
    let opts = musicxml::ExportOptions {
        tracks: body.tracks,
        grid: body.grid.unwrap_or(4).clamp(1, 32),
    };
    let path_compressed = body
        .path
        .as_deref()
        .is_some_and(|p| p.to_ascii_lowercase().ends_with(".mxl"));
    let compressed = body.compressed.unwrap_or(false) || path_compressed;
    let target = body.path.filter(|p| !p.trim().is_empty()).map(|p| {
        let mut path = resolve(&data_dir, &p);
        if path.extension().is_none() {
            path.set_extension(if compressed {
                musicxml::COMPRESSED_EXTENSION
            } else {
                musicxml::EXTENSION
            });
        }
        path
    });
    let (bytes, report) = if compressed {
        match musicxml::export_mxl(&project, &opts) {
            Ok(v) => v,
            Err(e) => return error(StatusCode::UNPROCESSABLE_ENTITY, e),
        }
    } else {
        let (xml, report) = musicxml::export(&project, &opts);
        (xml.into_bytes(), report)
    };
    let ext = if compressed {
        musicxml::COMPRESSED_EXTENSION
    } else {
        musicxml::EXTENSION
    };
    let mime = if compressed {
        "application/vnd.recordare.musicxml"
    } else {
        "application/vnd.recordare.musicxml+xml"
    };
    st.studio.lock().unwrap().session.note_event(
        &Actor::human(),
        Source::Ui,
        "export_musicxml",
        json!({ "path": target }),
    );
    let Some(path) = target else {
        let name = studio_files::project::file_stem(&project.name);
        let disposition = format!("attachment; filename=\"{name}.{ext}\"");
        return (
            [
                (header::CONTENT_TYPE, mime.to_string()),
                (header::CONTENT_DISPOSITION, disposition),
            ],
            bytes,
        )
            .into_response();
    };
    let written = {
        let path = path.clone();
        tokio::task::spawn_blocking(move || studio_files::write_atomic(&path, &bytes)).await
    };
    match written {
        Ok(Ok(())) => {
            let mut out = serde_json::to_value(&report).unwrap_or_default();
            out["path"] = json!(path);
            Json(out).into_response()
        }
        Ok(Err(e)) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

#[cfg(test)]
mod tests {
    use crate::routes;
    use crate::state::{AppState, Studio};
    use crate::transport::{Audio, AudioMode};
    use axum::body::{to_bytes, Body};
    use axum::http::{header, Request, StatusCode};
    use serde_json::Value;
    use studio_core::{Actor, Command, NoteSpec, Project, Session, Source, TrackKind};
    use tower::ServiceExt;

    #[tokio::test]
    async fn score_out_and_a_project_in() {
        let dir =
            std::env::temp_dir().join(format!("studio-http-interchange-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut session = Session::new(Project::default());
        let out = session
            .execute_batch(
                &Actor::human(),
                Source::Script,
                vec![Command::AddTrack {
                    name: "Lead".into(),
                    kind: TrackKind::Instrument,
                    color: None,
                    index: None,
                }],
            )
            .unwrap();
        let track = out[0].created[0];
        let clip = session
            .execute(
                &Actor::human(),
                Source::Script,
                Command::AddMidiClip {
                    track,
                    start: 0.0,
                    length: 4.0,
                    name: None,
                },
            )
            .unwrap()
            .created[0];
        session
            .execute(
                &Actor::human(),
                Source::Script,
                Command::AddNotes {
                    clip,
                    notes: vec![NoteSpec {
                        pitch: 64,
                        start: 0.0,
                        length: 2.0,
                        velocity: 0.8,
                    }],
                },
            )
            .unwrap();
        let project = session.project().clone();
        let app = routes::app(AppState::new(
            Studio::new(session, dir.clone()),
            Audio::open(AudioMode::Silent),
            None,
        ));
        let resp = app
            .clone()
            .oneshot(
                Request::post("/api/export/musicxml")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        assert!(resp.headers()[header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .contains("musicxml"));
        let xml = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        assert!(std::str::from_utf8(&xml)
            .unwrap()
            .contains("<step>E</step>"));

        // Compressed: the same score as a `.mxl` zip, answered as the file.
        let resp = app
            .clone()
            .oneshot(
                Request::post("/api/export/musicxml")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"compressed":true}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        assert!(resp.headers()[header::CONTENT_DISPOSITION]
            .to_str()
            .unwrap()
            .ends_with(".mxl\""));
        let zip = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        assert!(zip.starts_with(b"PK"));

        // A DAWproject of the same project, uploaded with its format named.
        let (bytes, _) = studio_files::dawproject::export(&project, None).unwrap();
        let resp = app
            .clone()
            .oneshot(
                Request::post("/api/import/project?format=dawproject&at=8")
                    .body(Body::from(bytes))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let v: Value =
            serde_json::from_slice(&to_bytes(resp.into_body(), usize::MAX).await.unwrap()).unwrap();
        assert_eq!(v["format"], "daw_project");
        assert_eq!(v["tracks"], 1);
        // Without a format there is nothing to go by.
        let resp = app
            .oneshot(
                Request::post("/api/import/project")
                    .body(Body::from("x"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
