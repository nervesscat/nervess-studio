//! Bounce in place: `POST /api/bounce-in-place {tracks, from_beats, to_beats, tail_seconds?,
//! mute_sources?, name?}` → `{track, clip, path, seconds, peak_db}`. Renders `tracks` soloed
//! (through their effects, faders and groups, without the master chain) from `from_beats` to
//! `to_beats` plus `tail_seconds` (default 0) into `<data>/samples/bounces`, then puts it on a
//! new audio track with [`studio_core::Command::BounceToTrack`]: one undo step.

use super::error;
use crate::state::AppState;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;
use studio_core::{Actor, Id, Source};
use studio_files::bounce_in_place::{bounce_in_place, Request};

pub fn router() -> Router<AppState> {
    Router::new().route("/api/bounce-in-place", post(post_bounce_in_place))
}

#[derive(Deserialize)]
struct Body {
    tracks: Vec<Id>,
    from_beats: f64,
    to_beats: f64,
    #[serde(default)]
    tail_seconds: Option<f64>,
    #[serde(default)]
    mute_sources: Option<bool>,
    #[serde(default)]
    name: Option<String>,
}

async fn post_bounce_in_place(State(st): State<AppState>, Json(body): Json<Body>) -> Response {
    let (project, data_dir, sample_dir) = {
        let s = st.studio.lock().unwrap();
        (
            s.session.project().clone(),
            s.data_dir.clone(),
            s.sample_dir(),
        )
    };
    let req = Request {
        tracks: body.tracks,
        from_beats: body.from_beats,
        to_beats: body.to_beats,
        tail_seconds: body.tail_seconds.unwrap_or(0.0),
        mute_sources: body.mute_sources.unwrap_or(false),
        name: body.name.filter(|n| !n.trim().is_empty()),
    };
    let done = tokio::task::spawn_blocking(move || {
        bounce_in_place(&project, &req, &data_dir, Some(sample_dir))
    })
    .await;
    let b = match done {
        Ok(Ok(b)) => b,
        Ok(Err(e @ studio_files::Error::Io { .. })) => {
            return error(StatusCode::INTERNAL_SERVER_ERROR, e)
        }
        Ok(Err(e)) => return error(StatusCode::UNPROCESSABLE_ENTITY, e),
        Err(e) => return error(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    let res = st
        .studio
        .lock()
        .unwrap()
        .session
        .execute(&Actor::human(), Source::Ui, b.command);
    match res {
        Ok(out) => {
            st.changed();
            Json(json!({
                "track": out.created[0],
                "clip": out.created[1],
                "path": b.path,
                "seconds": b.seconds,
                "peak_db": b.peak_db,
            }))
            .into_response()
        }
        Err(e) => {
            // The project changed under the render (a track went): nothing points at the file.
            let _ = std::fs::remove_file(&b.path);
            error(StatusCode::UNPROCESSABLE_ENTITY, e)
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
    use axum::Router;
    use serde_json::{json, Value};
    use std::path::PathBuf;
    use studio_core::{Project, Session};

    fn studio() -> (Router, PathBuf) {
        let dir = std::env::temp_dir().join(format!("studio-http-bip-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let state = AppState::new(
            Studio::new(Session::new(Project::default()), dir.clone()),
            Audio::open(AudioMode::Silent),
            None,
        );
        (routes::app(state), dir)
    }

    async fn post(app: &Router, uri: &str, body: Value) -> (StatusCode, Value) {
        let req = Request::builder()
            .method("POST")
            .uri(uri)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        let status = resp.status();
        let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    use tower::ServiceExt;

    #[tokio::test]
    async fn bounces_tracks_to_a_new_audio_track_in_one_undo_step() {
        let (app, dir) = studio();
        let cmds = json!({ "commands": [
            { "type": "add_track", "name": "Lead", "kind": "instrument", "color": null, "index": null },
            { "type": "set_instrument", "track": 1, "kind": "synth.basic", "name": null },
            { "type": "add_midi_clip", "track": 1, "start": 0.0, "length": 4.0, "name": null },
        ]});
        let (s, out) = post(&app, "/api/commands", cmds).await;
        assert_eq!(s, StatusCode::OK, "{out}");
        let track = out["outcomes"][0]["created"][0].as_u64().unwrap();
        let clip = out["outcomes"][2]["created"][0].as_u64().unwrap();
        let notes = json!({ "commands": [{ "type": "add_notes", "clip": clip, "notes": [
            { "pitch": 60, "start": 0.0, "length": 1.0 }
        ] }]});
        assert_eq!(post(&app, "/api/commands", notes).await.0, StatusCode::OK);

        let (s, b) = post(
            &app,
            "/api/bounce-in-place",
            json!({ "tracks": [track], "from_beats": 0, "to_beats": 2, "mute_sources": true }),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{b}");
        assert!((b["seconds"].as_f64().unwrap() - 1.0).abs() < 1e-3, "{b}");
        assert!(b["peak_db"].as_f64().unwrap() > -30.0, "{b}");
        let path = PathBuf::from(b["path"].as_str().unwrap());
        assert!(
            path.exists()
                && path.starts_with(std::path::absolute(&dir).unwrap().join("samples/bounces"))
        );
        let new = b["track"].as_u64().unwrap();

        let get = Request::builder()
            .uri("/api/project")
            .body(Body::empty())
            .unwrap();
        let resp = app.clone().oneshot(get).await.unwrap();
        let p: Value =
            serde_json::from_slice(&to_bytes(resp.into_body(), usize::MAX).await.unwrap()).unwrap();
        let tracks = p["tracks"].as_array().unwrap();
        assert_eq!(tracks[1]["id"], json!(new));
        assert_eq!(tracks[1]["kind"], "audio");
        assert_eq!(tracks[1]["name"], "Lead bounce");
        assert_eq!(tracks[0]["mute"], true);

        let (_, u) = post(&app, "/api/undo", json!({})).await;
        assert_eq!(u["undone"], true);
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/project")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let p: Value =
            serde_json::from_slice(&to_bytes(resp.into_body(), usize::MAX).await.unwrap()).unwrap();
        assert_eq!(p["tracks"].as_array().unwrap().len(), 1);
        assert_eq!(p["tracks"][0]["mute"], false);

        for bad in [
            json!({ "tracks": [], "from_beats": 0, "to_beats": 2 }),
            json!({ "tracks": [999], "from_beats": 0, "to_beats": 2 }),
            json!({ "tracks": [track], "from_beats": 2, "to_beats": 1 }),
        ] {
            let (s, e) = post(&app, "/api/bounce-in-place", bad.clone()).await;
            assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{bad} {e}");
            assert!(e["error"].is_string());
        }
        std::fs::remove_dir_all(dir).ok();
    }
}
