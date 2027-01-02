//! Audio samples: `GET /api/samples` lists the stored ones (`[{name, path, seconds, sample_rate,
//! channels, bits_per_sample}]`, by name) for the browser. `POST /api/import/audio`, the WAV file as the raw body
//! (`?name=&track=&start=&add_track=`), or JSON `{path, track?, start?, add_track?}`.
//! The file is stored in `<data>/samples` → `{path, seconds, sample_rate, channels,
//! bits_per_sample}`. With `track` (an audio track) or `add_track: true` it is also placed as an
//! audio clip at `start` beats, as one batch of commands → `outcomes` too.

use super::error;
use crate::routes::files::resolve;
use crate::state::AppState;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;
use std::path::PathBuf;
use studio_core::{apply, Actor, Beats, Command, Id, Source, TrackKind};
use studio_files::samples::{self, SampleInfo};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/import/audio", post(post_import))
        .layer(DefaultBodyLimit::max(samples::MAX_BYTES))
        .route("/api/samples", get(get_samples))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Placement {
    name: Option<String>,
    path: Option<String>,
    track: Option<Id>,
    start: Beats,
    add_track: bool,
}

async fn get_samples(State(st): State<AppState>) -> Response {
    let data_dir = st.studio.lock().unwrap().data_dir.clone();
    match tokio::task::spawn_blocking(move || samples::list(&data_dir)).await {
        Ok(list) => Json(json!(list)).into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn post_import(
    State(st): State<AppState>,
    Query(query): Query<Placement>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let is_json = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("application/json"));
    let place = if is_json {
        match serde_json::from_slice::<Placement>(&body) {
            Ok(p) => p,
            Err(e) => return error(StatusCode::BAD_REQUEST, e),
        }
    } else {
        query
    };
    let data_dir = st.studio.lock().unwrap().data_dir.clone();
    let source = place.path.as_deref().map(|p| resolve(&data_dir, p));
    let name = place.name.clone().unwrap_or_else(|| {
        source
            .as_ref()
            .and_then(|p| p.file_name())
            .map_or("sample.wav".into(), |n| n.to_string_lossy().into_owned())
    });
    let stored = {
        let data_dir = data_dir.clone();
        let name = name.clone();
        tokio::task::spawn_blocking(move || match (&source, is_json) {
            (Some(p), true) => samples::import_file(&data_dir, p),
            _ => samples::import(&data_dir, &name, &body),
        })
        .await
    };
    let info = match stored {
        Ok(Ok(info)) => info,
        Ok(Err(e @ studio_files::Error::Io { .. })) => return error(StatusCode::NOT_FOUND, e),
        Ok(Err(e)) => return error(StatusCode::UNPROCESSABLE_ENTITY, e),
        Err(e) => return error(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    let mut reply = json!(info);
    if place.track.is_none() && !place.add_track {
        return Json(reply).into_response();
    }

    let res = {
        let mut s = st.studio.lock().unwrap();
        let commands = match placement_commands(s.session.project(), &info, &name, &place) {
            Ok(c) => c,
            Err(e) => return error(StatusCode::UNPROCESSABLE_ENTITY, e),
        };
        s.session
            .execute_batch(&Actor::human(), Source::Ui, commands)
    };
    match res {
        Ok(outcomes) => {
            st.changed();
            reply["outcomes"] = json!(outcomes);
            Json(reply).into_response()
        }
        Err(e) => error(StatusCode::UNPROCESSABLE_ENTITY, e),
    }
}

/// The commands that place a sample: an audio track first if asked, then the clip, its length
/// the sample's at the project tempo. Built against a scratch copy so the new track's id is known.
fn placement_commands(
    project: &studio_core::Project,
    info: &SampleInfo,
    name: &str,
    place: &Placement,
) -> Result<Vec<Command>, studio_core::CommandError> {
    let clip_name = PathBuf::from(name)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned());
    let mut scratch = project.clone();
    let mut commands = Vec::new();
    let track = match place.track {
        Some(t) => t,
        None => {
            let add = Command::AddTrack {
                name: clip_name.clone().unwrap_or_else(|| "Audio".into()),
                kind: TrackKind::Audio,
                color: None,
                index: None,
            };
            let id = apply(&mut scratch, &add)?.created[0];
            commands.push(add);
            id
        }
    };
    let start = place.start.max(0.0);
    commands.push(Command::AddAudioClip {
        track,
        start,
        length: project.beats_for(start, info.seconds).max(1.0 / 64.0),
        source: info.path.to_string_lossy().into_owned(),
        name: clip_name,
    });
    Ok(commands)
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_core::Project;

    #[test]
    fn places_a_sample_on_a_new_audio_track() {
        let mut p = Project::default();
        p.tempo_bpm = 120.0;
        let info = SampleInfo {
            path: "/s/loop-1.wav".into(),
            seconds: 2.0,
            sample_rate: 48_000,
            channels: 2,
            bits_per_sample: 24,
        };
        let place = Placement {
            add_track: true,
            start: 4.0,
            ..Default::default()
        };
        let cmds = placement_commands(&p, &info, "Loop.wav", &place).unwrap();
        for c in &cmds {
            apply(&mut p, c).unwrap();
        }
        assert_eq!(p.tracks[0].kind, TrackKind::Audio);
        assert_eq!(p.tracks[0].name, "Loop");
        assert_eq!((p.clips[0].start, p.clips[0].length), (4.0, 4.0));
        // After a tempo change the same two seconds are two beats: none of the sound is cut off.
        apply(
            &mut p,
            &Command::AddTempoChange {
                beat: 16.0,
                bpm: 60.0,
            },
        )
        .unwrap();
        let later = Placement {
            track: Some(p.tracks[0].id),
            start: 16.0,
            ..Default::default()
        };
        let cmds = placement_commands(&p, &info, "Loop.wav", &later).unwrap();
        apply(&mut p, &cmds[0]).unwrap();
        assert_eq!((p.clips[1].start, p.clips[1].length), (16.0, 2.0));
    }
}
