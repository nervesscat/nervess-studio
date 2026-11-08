//! Export in the background: `POST /api/export` starts a job and answers `{job}` at once; the
//! job renders on a blocking thread and reports on every socket as
//! `{type:"export", job, state:"running", progress:{stage, file, index, count, fraction}}`, then
//! `{type:"export", job, state:"done", files}` (or `"failed"` with `error`, or `"cancelled"`).
//!
//! - `GET /api/export/formats`: what can be written (`{formats:[{id, name, ext, bit_depths,
//!   lossy, bitrates_kbps}]}`).
//! - `GET /api/export/presets`: the export presets (`{presets:[{id, name, description, kind,
//!   options, stems?}]}`) for the Export dialog to start from.
//! - `POST /api/export {kind:"mix"|"stems"|"sections", path?, stems?, ...ExportOptions}` (see
//!   `studio_export::ExportOptions` and `StemOptions`). A mix goes to `path` (a file or a folder),
//!   stems into the folder `path`, one file per marker section into the folder `path`; relative
//!   paths resolve in `<data>/projects`, and without one they go to `<data>/bounces/<project>.<ext>`,
//!   `<data>/bounces/<project> stems/` or `<data>/bounces/<project> sections/`.
//! - `POST /api/export/{job}/cancel`; `GET /api/export/jobs` (the latest state of each job).
//!
//! The project is copied when the job starts, so editing during an export does not change it.
//! A finished export is logged as a `render` event.

use super::error;
use crate::routes::files::resolve;
use crate::state::{AppState, Shared};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock};
use studio_core::{Actor, Source};
use studio_export::{ExportOptions, StemOptions};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/export", post(start))
        .route("/api/export/formats", get(formats))
        .route("/api/export/presets", get(presets))
        .route("/api/export/jobs", get(jobs))
        .route("/api/export/{job}/cancel", post(cancel))
}

/// Jobs kept for `GET /api/export/jobs`: the last few, finished or not.
const KEEP: usize = 16;

struct Job {
    cancel: Arc<AtomicBool>,
    /// The last message sent for it.
    status: Value,
}

static JOBS: LazyLock<Shared<BTreeMap<u64, Job>>> = LazyLock::new(Default::default);
static NEXT: AtomicU64 = AtomicU64::new(1);

#[derive(Deserialize, Default, Clone, Copy, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Kind {
    #[default]
    Mix,
    Stems,
    /// One file per marker section.
    Sections,
}

#[derive(Deserialize, Default)]
struct Body {
    #[serde(default)]
    kind: Kind,
    path: Option<String>,
    #[serde(default)]
    stems: StemOptions,
    #[serde(flatten)]
    opts: ExportOptions,
}

async fn formats() -> Json<Value> {
    Json(json!({ "formats": studio_export::formats() }))
}

async fn presets() -> Json<Value> {
    Json(json!({ "presets": studio_export::presets::presets() }))
}

async fn jobs() -> Json<Value> {
    let jobs: Vec<Value> = JOBS
        .lock()
        .unwrap()
        .values()
        .map(|j| j.status.clone())
        .collect();
    Json(json!({ "jobs": jobs }))
}

async fn cancel(Path(job): Path<u64>) -> Response {
    match JOBS.lock().unwrap().get(&job) {
        Some(j) => {
            j.cancel.store(true, Ordering::Relaxed);
            Json(json!({ "ok": true })).into_response()
        }
        None => error(StatusCode::NOT_FOUND, format!("no export job {job}")),
    }
}

/// Records and broadcasts a job's state.
fn publish(st: &AppState, status: Value) {
    let job = status["job"].as_u64().unwrap_or(0);
    if let Some(j) = JOBS.lock().unwrap().get_mut(&job) {
        j.status = status.clone();
    }
    let _ = st.live.send(Arc::from(status.to_string()));
}

async fn start(State(st): State<AppState>, body: Option<Json<Body>>) -> Response {
    let Json(body) = match body {
        Some(b) => b,
        None => Json(Body::default()),
    };
    let (project, data_dir, sample_dir) = {
        let s = st.studio.lock().unwrap();
        (
            s.session.project().clone(),
            s.data_dir.clone(),
            s.sample_dir(),
        )
    };
    let opts = body.opts;
    // Check the range and options now, so a mistake is a 422 rather than a failed job.
    if let Err(e) = studio_export::span(&project, &opts.range, opts.tail_seconds)
        .and_then(|_| studio_export::check(&opts))
    {
        return error(StatusCode::UNPROCESSABLE_ENTITY, e);
    }
    let stem = studio_export::file_stem(&project.name);
    let given = body
        .path
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|p| resolve(&data_dir, p));
    let bounces = data_dir.join("bounces");
    let path = match body.kind {
        Kind::Mix => given.unwrap_or_else(|| bounces.join(format!("{stem}.{}", opts.format.ext()))),
        Kind::Stems => given.unwrap_or_else(|| bounces.join(format!("{stem} stems"))),
        Kind::Sections => given.unwrap_or_else(|| bounces.join(format!("{stem} sections"))),
    };

    let job = NEXT.fetch_add(1, Ordering::Relaxed);
    let flag = Arc::new(AtomicBool::new(false));
    {
        let mut jobs = JOBS.lock().unwrap();
        while jobs.len() >= KEEP {
            // Forget the oldest finished job (a running one stays until it ends).
            let done = jobs
                .iter()
                .find(|(_, j)| j.status["state"] != "running")
                .map(|(k, _)| *k);
            match done {
                Some(k) => jobs.remove(&k),
                None => break,
            };
        }
        jobs.insert(
            job,
            Job {
                cancel: flag.clone(),
                status: json!({ "type": "export", "job": job, "state": "running" }),
            },
        );
    }
    let detail = json!({
        "kind": match body.kind {
            Kind::Mix => "export_mix",
            Kind::Stems => "export_stems",
            Kind::Sections => "export_sections",
        },
        "path": path,
        "format": opts.format,
        "bit_depth": opts.bit_depth,
        "sample_rate": opts.sample_rate,
        "range": opts.range,
        "normalize": opts.normalize,
    });
    let kind = body.kind;
    let stems = body.stems;
    let worker = st.clone();
    tokio::task::spawn_blocking(move || {
        // Progress at most every 50 ms, so a quick export does not flood the sockets.
        let mut last = std::time::Instant::now() - std::time::Duration::from_secs(1);
        let mut progress = |p: &studio_export::Progress| {
            if last.elapsed() >= std::time::Duration::from_millis(50) || p.fraction >= 1.0 {
                last = std::time::Instant::now();
                publish(
                    &worker,
                    json!({ "type": "export", "job": job, "state": "running", "progress": p }),
                );
            }
            !flag.load(Ordering::Relaxed)
        };
        let done = match kind {
            Kind::Mix => {
                studio_export::export_mix(&project, &path, &opts, Some(sample_dir), &mut progress)
                    .map(|f| vec![f])
            }
            Kind::Stems => studio_export::export_stems(
                &project,
                &path,
                &opts,
                &stems,
                Some(sample_dir),
                &mut progress,
            ),
            Kind::Sections => studio_export::export_sections(
                &project,
                &path,
                &opts,
                Some(sample_dir),
                &mut progress,
            ),
        };
        let status = match done {
            Ok(files) => {
                worker.studio.lock().unwrap().session.note_event(
                    &&Actor::human(),
                    Source::Ui,
                    "render",
                    detail,
                );
                json!({ "type": "export", "job": job, "state": "done", "files": files })
            }
            Err(studio_export::Error::Cancelled) => {
                json!({ "type": "export", "job": job, "state": "cancelled" })
            }
            Err(e) => {
                json!({ "type": "export", "job": job, "state": "failed", "error": e.to_string() })
            }
        };
        publish(&worker, status);
    });
    (StatusCode::ACCEPTED, Json(json!({ "job": job }))).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Studio;
    use crate::transport::{Audio, AudioMode};
    use axum::body::{to_bytes, Body as HttpBody};
    use axum::http::{header, Request};
    use studio_core::{Command, NoteSpec, Project, Session, TrackKind};
    use tower::ServiceExt;

    fn app(tag: &str) -> (Router, AppState, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("studio-export-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut p = Project::default();
        p.name = "Song".into();
        p.tempo_bpm = 240.0;
        let mut session = Session::new(p);
        let track = session
            .execute(
                &Actor::human(),
                Source::Ui,
                Command::AddTrack {
                    name: "Lead".into(),
                    kind: TrackKind::Instrument,
                    color: None,
                    index: None,
                },
            )
            .unwrap()
            .created[0];
        let batch = |clip| Command::AddNotes {
            clip,
            notes: vec![NoteSpec {
                pitch: 60,
                start: 0.0,
                length: 2.0,
                velocity: 0.9,
            }],
        };
        session
            .execute(
                &Actor::human(),
                Source::Ui,
                Command::SetInstrument {
                    track,
                    kind: "synth.basic".into(),
                    name: None,
                },
            )
            .unwrap();
        let clip = session
            .execute(
                &Actor::human(),
                Source::Ui,
                Command::AddMidiClip {
                    track,
                    start: 0.0,
                    length: 2.0,
                    name: None,
                },
            )
            .unwrap()
            .created[0];
        session
            .execute(&Actor::human(), Source::Ui, batch(clip))
            .unwrap();
        let state = AppState::new(
            Studio::new(session, dir.clone()),
            Audio::open(AudioMode::Silent),
            None,
        );
        (crate::routes::app(state.clone()), state, dir)
    }

    async fn call(
        app: &Router,
        method: &str,
        uri: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let req = Request::builder().method(method).uri(uri);
        let req = match body {
            Some(b) => req
                .header(header::CONTENT_TYPE, "application/json")
                .body(HttpBody::from(b.to_string())),
            None => req.body(HttpBody::empty()),
        }
        .unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        let status = resp.status();
        let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    /// Waits for the job's final message on the live channel.
    async fn finish(
        rx: &mut tokio::sync::broadcast::Receiver<Arc<str>>,
        job: u64,
    ) -> (Value, usize) {
        let mut running = 0;
        loop {
            let msg = tokio::time::timeout(std::time::Duration::from_secs(60), rx.recv())
                .await
                .expect("the export finishes")
                .unwrap();
            let v: Value = serde_json::from_str(&msg).unwrap();
            if v["type"] != "export" || v["job"] != job {
                continue;
            }
            if v["state"] == "running" {
                running += 1;
                continue;
            }
            return (v, running);
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn exports_a_flac_mix_in_the_background_with_progress() {
        let (app, st, dir) = app("mix");
        let mut rx = st.live.subscribe();
        let (s, f) = call(&app, "GET", "/api/export/formats", None).await;
        assert_eq!(s, StatusCode::OK);
        assert!(f["formats"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["id"] == "flac"));
        let body = json!({
            "format": "flac", "bit_depth": "16", "sample_rate": 44100, "render_rate": 48000,
            "tail_seconds": 0.25, "normalize": {"mode": "lufs", "lufs": -14},
            "metadata": {"artist": "Nervess", "isrc": "US-S1Z-26-00001"},
        });
        let (s, v) = call(&app, "POST", "/api/export", Some(body)).await;
        assert_eq!(s, StatusCode::ACCEPTED, "{v}");
        let job = v["job"].as_u64().unwrap();
        let (done, running) = finish(&mut rx, job).await;
        assert_eq!(done["state"], "done", "{done}");
        assert!(running >= 1);
        let file = &done["files"][0];
        let path = std::path::PathBuf::from(file["path"].as_str().unwrap());
        assert_eq!(path, dir.join("bounces").join("Song.flac"));
        assert!(path.is_file());
        assert_eq!(file["sample_rate"], 44100);
        assert!(file["loudness"]["integrated_lufs"].as_f64().unwrap() > -15.0);
        let (_, jobs) = call(&app, "GET", "/api/export/jobs", None).await;
        assert!(jobs["jobs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|j| j["job"] == job && j["state"] == "done"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn bad_options_are_refused_and_stems_cancel() {
        let (app, st, dir) = app("cancel");
        let (s, _) = call(
            &app,
            "POST",
            "/api/export",
            Some(json!({ "range": {"kind": "loop"} })),
        )
        .await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
        let (s, _) = call(
            &app,
            "POST",
            "/api/export",
            Some(json!({ "format": "flac", "bit_depth": "32f" })),
        )
        .await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
        let (s, _) = call(&app, "POST", "/api/export/999999/cancel", None).await;
        assert_eq!(s, StatusCode::NOT_FOUND);

        let mut rx = st.live.subscribe();
        // A long range, so the cancel lands while it renders.
        let body = json!({
            "kind": "stems", "path": dir.join("stems"),
            "range": {"kind": "selection", "from_beats": 0, "to_beats": 2000},
        });
        let (s, v) = call(&app, "POST", "/api/export", Some(body)).await;
        assert_eq!(s, StatusCode::ACCEPTED, "{v}");
        let job = v["job"].as_u64().unwrap();
        let (s, _) = call(&app, "POST", &format!("/api/export/{job}/cancel"), None).await;
        assert_eq!(s, StatusCode::OK);
        let (done, _) = finish(&mut rx, job).await;
        assert_eq!(done["state"], "cancelled", "{done}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn presets_and_one_file_per_marker_section() {
        let (app, st, dir) = app("sections");
        let (s, p) = call(&app, "GET", "/api/export/presets", None).await;
        assert_eq!(s, StatusCode::OK);
        let ids: Vec<&str> = p["presets"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["id"].as_str().unwrap())
            .collect();
        assert!(ids.contains(&"cd"), "{ids:?}");

        let mut rx = st.live.subscribe();
        // Without markers a sections export fails as a job, not as a refused request.
        let (s, v) = call(
            &app,
            "POST",
            "/api/export",
            Some(json!({ "kind": "sections" })),
        )
        .await;
        assert_eq!(s, StatusCode::ACCEPTED, "{v}");
        let (done, _) = finish(&mut rx, v["job"].as_u64().unwrap()).await;
        assert_eq!(done["state"], "failed", "{done}");

        {
            let mut studio = st.studio.lock().unwrap();
            for (beat, name) in [(0.0, "Intro"), (1.0, "Drop")] {
                studio
                    .session
                    .execute(
                        &Actor::human(),
                        Source::Ui,
                        studio_core::Command::AddMarker {
                            beat,
                            name: Some(name.into()),
                            color: None,
                        },
                    )
                    .unwrap();
            }
        }
        let out = dir.join("sections");
        let body = json!({ "kind": "sections", "path": out, "format": "flac", "bit_depth": "16" });
        let (s, v) = call(&app, "POST", "/api/export", Some(body)).await;
        assert_eq!(s, StatusCode::ACCEPTED, "{v}");
        let (done, _) = finish(&mut rx, v["job"].as_u64().unwrap()).await;
        assert_eq!(done["state"], "done", "{done}");
        assert!(out.join("01 Intro.flac").is_file());
        assert!(out.join("02 Drop.flac").is_file());
        assert_eq!(done["files"].as_array().unwrap().len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
