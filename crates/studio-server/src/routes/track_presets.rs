//! Track presets (a whole track with its chain, mixer, sends and, as a template, its clips; see
//! `studio_files::track_presets`):
//! - `GET /api/track-presets` → `{presets: [...]}`;
//! - `POST /api/track-presets {track, name, tags?, category?, keep_clips?, overwrite?}` saves a
//!   track as it is now;
//! - `POST /api/track-presets/delete {name}`;
//! - `POST /api/track-presets/add {name, index?, at?}` adds a new track from one (one undo step),
//!   answering `{outcomes, track}`.
//!
//! Saving and deleting touch files only; adding goes through commands.

use super::error;
use crate::state::AppState;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use studio_core::{Actor, Beats, Id, Source};
use studio_files::track_presets::{track_commands, track_preset_of, TrackPresetStore};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/track-presets", get(list).post(save))
        .route("/api/track-presets/delete", post(delete))
        .route("/api/track-presets/add", post(add))
}

fn store(st: &AppState) -> TrackPresetStore {
    TrackPresetStore::new(&st.studio.lock().unwrap().data_dir)
}

fn store_error(e: studio_files::Error) -> Response {
    match e {
        studio_files::Error::Invalid { reason, .. } if reason.starts_with("no ") => {
            error(StatusCode::NOT_FOUND, reason)
        }
        studio_files::Error::Invalid { reason, .. } => error(StatusCode::BAD_REQUEST, reason),
        e => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn list(State(st): State<AppState>) -> Json<Value> {
    Json(json!({ "presets": store(&st).list() }))
}

#[derive(Deserialize)]
struct SaveBody {
    track: Id,
    name: String,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    category: String,
    #[serde(default)]
    keep_clips: bool,
    #[serde(default)]
    overwrite: bool,
}

async fn save(State(st): State<AppState>, Json(b): Json<SaveBody>) -> Response {
    let preset = {
        let s = st.studio.lock().unwrap();
        let p = s.session.project();
        if p.track(b.track).is_none() {
            return error(StatusCode::NOT_FOUND, format!("no track {}", b.track));
        }
        track_preset_of(p, b.track, &b.name, &b.tags, &b.category, b.keep_clips)
    };
    match preset {
        Ok(t) => match store(&st).save(t, b.overwrite) {
            Ok(saved) => Json(json!(saved)).into_response(),
            Err(e) => store_error(e),
        },
        Err(e) => error(StatusCode::BAD_REQUEST, e),
    }
}

#[derive(Deserialize)]
struct NameBody {
    name: String,
}

async fn delete(State(st): State<AppState>, Json(b): Json<NameBody>) -> Response {
    match store(&st).delete(&b.name) {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(e) => store_error(e),
    }
}

#[derive(Deserialize)]
struct AddBody {
    name: String,
    index: Option<usize>,
    #[serde(default)]
    at: Beats,
}

async fn add(State(st): State<AppState>, Json(b): Json<AddBody>) -> Response {
    let Some(preset) = store(&st).get(&b.name) else {
        return error(
            StatusCode::NOT_FOUND,
            format!("no track preset {:?}", b.name.trim()),
        );
    };
    if !(b.at.is_finite() && b.at >= 0.0) {
        return error(StatusCode::BAD_REQUEST, "`at` is a beat, 0 or later");
    }
    let res = {
        let mut s = st.studio.lock().unwrap();
        match track_commands(s.session.project(), &preset, b.index, b.at) {
            Err(e) => return error(StatusCode::BAD_REQUEST, e),
            Ok((commands, track)) => {
                let res = s
                    .session
                    .execute_batch(&Actor::human(), Source::Ui, commands);
                if res.is_ok() {
                    s.session.note_event(
                        &Actor::human(),
                        Source::Ui,
                        "track_preset_load",
                        json!({ "track": track, "preset": preset.name }),
                    );
                }
                res.map(|o| (o, track))
            }
        }
    };
    match res {
        Ok((outcomes, track)) => {
            st.changed();
            Json(json!({ "outcomes": outcomes, "track": track })).into_response()
        }
        Err(e) => error(StatusCode::UNPROCESSABLE_ENTITY, e),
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
    use studio_core::{Project, Session};
    use tower::ServiceExt;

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
                .body(Body::from(b.to_string())),
            None => req.body(Body::empty()),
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

    #[tokio::test]
    async fn a_track_preset_saves_lists_adds_as_one_step_and_deletes() {
        let dir = std::env::temp_dir().join(format!("studio-http-trackpre-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let state = AppState::new(
            Studio::new(Session::new(Project::default()), dir.clone()),
            Audio::open(AudioMode::Silent),
            None,
        );
        let app = routes::app(state);
        let add = json!({ "commands": [
            { "type": "add_track", "name": "Keys", "kind": "instrument", "color": null, "index": null },
        ] });
        let (_, out) = call(&app, "POST", "/api/commands", Some(add)).await;
        let track = out["outcomes"][0]["created"][0].as_u64().unwrap();
        let more = json!({ "commands": [
            { "type": "set_instrument", "track": track, "kind": "synth.poly", "name": null },
            { "type": "set_track_volume", "track": track, "volume_db": -4.0 },
            { "type": "add_midi_clip", "track": track, "start": 0.0, "length": 4.0, "name": "Chords" },
        ] });
        call(&app, "POST", "/api/commands", Some(more)).await;

        let save = json!({ "track": track, "name": "Keys template", "keep_clips": true });
        let (s, saved) = call(&app, "POST", "/api/track-presets", Some(save.clone())).await;
        assert_eq!(s, StatusCode::OK, "{saved}");
        let (s, _) = call(&app, "POST", "/api/track-presets", Some(save)).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "the name is taken");
        let (_, list) = call(&app, "GET", "/api/track-presets", None).await;
        assert_eq!(list["presets"][0]["name"], "Keys template");

        let (s, out) = call(
            &app,
            "POST",
            "/api/track-presets/add",
            Some(json!({ "name": "keys template", "at": 8.0 })),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{out}");
        let new = out["track"].as_u64().unwrap();
        let (_, p) = call(&app, "GET", "/api/project", None).await;
        let t = p["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["id"] == new)
            .unwrap()
            .clone();
        assert_eq!(t["instrument"]["kind"], "synth.poly");
        assert_eq!(t["bus"]["volume_db"], -4.0);
        assert!(p["clips"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["track"] == new && c["start"] == 8.0));
        call(&app, "POST", "/api/undo", None).await;
        let (_, p) = call(&app, "GET", "/api/project", None).await;
        assert_eq!(
            p["tracks"].as_array().unwrap().len(),
            1,
            "one undo takes it all back"
        );

        let (s, _) = call(
            &app,
            "POST",
            "/api/track-presets/add",
            Some(json!({ "name": "nope" })),
        )
        .await;
        assert_eq!(s, StatusCode::NOT_FOUND);
        let (s, _) = call(
            &app,
            "POST",
            "/api/track-presets/delete",
            Some(json!({ "name": "Keys template" })),
        )
        .await;
        assert_eq!(s, StatusCode::OK);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
