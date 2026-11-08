//! The audio clip editing tools for the UI: `POST /api/audio-tools/<tool>` with the tool's
//! arguments as the JSON body runs that MCP tool as the human (logged from the UI), and answers
//! what the tool answers, or `{error}` with 422. Only the audio clip tools are reachable here:
//! the ones that read sample files (transients, slicing, consolidating, zero-crossing trims,
//! tempo detection for warping, audio quantize), which the UI cannot do with plain commands.

use super::error;
use crate::state::AppState;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::Value;
use studio_core::{Actor, Source};

/// The tools this route runs.
pub const TOOLS: &[&str] = &[
    "get_audio_clip",
    "edit_audio_clip",
    "set_clip_gain_envelope",
    "trim_audio_clip",
    "detect_transients",
    "slice_clip",
    "transients_to_midi",
    "slice_to_sampler",
    "consolidate_clips",
    "bounce_selection",
    "strip_silence",
    "fade_clips",
    "crossfade_clips",
    "level_clip",
    "normalize_clips",
    "warp_clip",
    "quantize_audio",
];

pub fn router() -> Router<AppState> {
    Router::new().route("/api/audio-tools/{tool}", post(post_tool))
}

/// The studio as these tools see it: only the open file (for where samples resolve).
struct Host(Option<std::path::PathBuf>);

impl studio_mcp::Host for Host {
    fn transport(
        &mut self,
        _project: &studio_core::Project,
        _action: studio_mcp::TransportAction,
    ) -> Result<studio_mcp::TransportStatus, String> {
        Err("no transport here".into())
    }

    fn project_file(&self) -> Option<std::path::PathBuf> {
        self.0.clone()
    }
}

async fn post_tool(
    State(st): State<AppState>,
    Path(tool): Path<String>,
    body: Option<Json<Value>>,
) -> Response {
    if !TOOLS.contains(&tool.as_str()) {
        return error(StatusCode::NOT_FOUND, format!("no audio tool {tool:?}"));
    }
    let Some(t) = studio_mcp::tools::all()
        .into_iter()
        .find(|t| t.name == tool)
    else {
        return error(StatusCode::NOT_FOUND, format!("no audio tool {tool:?}"));
    };
    let args = body
        .map(|Json(v)| v)
        .unwrap_or_else(|| Value::Object(Default::default()));
    let st2 = st.clone();
    // Slicing and consolidating read and write files: off the async runtime.
    let done = tokio::task::spawn_blocking(move || {
        let mut s = st2.studio.lock().unwrap();
        let before = s.session.revision();
        let data_dir = s.data_dir.clone();
        let mut host = Host(s.path.clone());
        let mut ctx = studio_mcp::Ctx::new(&mut s.session, Actor::human(), data_dir);
        ctx.source = Source::Ui;
        ctx.host = Some(&mut host);
        let out = (t.call)(&mut ctx, &args);
        drop(ctx);
        (out, s.session.revision() != before)
    })
    .await;
    match done {
        Ok((out, changed)) => {
            if changed {
                st.changed();
            }
            match out {
                Ok(v) => Json(v).into_response(),
                Err(e) => error(StatusCode::UNPROCESSABLE_ENTITY, e),
            }
        }
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

#[cfg(test)]
mod tests {
    use super::TOOLS;
    use crate::routes;
    use crate::state::{AppState, Studio};
    use crate::transport::{Audio, AudioMode};
    use axum::body::{to_bytes, Body};
    use axum::http::{header, Request, StatusCode};
    use serde_json::{json, Value};
    use studio_core::{ClipContent, Project, Session};
    use tower::ServiceExt;

    async fn call(app: &axum::Router, uri: &str, body: Value) -> (StatusCode, Value) {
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

    #[tokio::test]
    async fn runs_an_audio_tool_as_the_human() {
        let dir = std::env::temp_dir().join(format!("studio-audio-tools-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let state = AppState::new(
            Studio::new(Session::new(Project::default()), dir.clone()),
            Audio::open(AudioMode::Silent),
            None,
        );
        let app = routes::app(state.clone());
        let (s, v) = call(
            &app,
            "/api/commands",
            json!({ "commands": [{ "type": "add_track", "name": "Vox", "kind": "audio", "color": null, "index": null }] }),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        let track = v["outcomes"][0]["created"][0].as_u64().unwrap();
        let (_, v) = call(
            &app,
            "/api/commands",
            json!({ "commands": [{ "type": "add_audio_clip", "track": track, "start": 0, "length": 4, "source": "vox.wav", "name": null }] }),
        )
        .await;
        let clip = v["outcomes"][0]["created"][0].as_u64().unwrap();
        let (s, v) = call(
            &app,
            "/api/audio-tools/edit_audio_clip",
            json!({ "clip": clip, "reverse": true, "fade_in_curve": "s_curve" }),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        assert_eq!(v["reversed"], true);
        {
            let st = state.studio.lock().unwrap();
            let c = st.session.project().clip(clip).unwrap();
            let ClipContent::Audio { props, .. } = &c.content else {
                panic!()
            };
            assert!(props.reversed);
        }
        // A tool that needs the file says what is wrong; one not on the list is not found.
        let (s, v) = call(
            &app,
            "/api/audio-tools/detect_transients",
            json!({ "clip": clip }),
        )
        .await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
        assert!(v["error"].as_str().unwrap().contains("audio"), "{v}");
        // Warping runs too, as the human: the clip follows the tempo from 96 bpm.
        let (s, v) = call(
            &app,
            "/api/audio-tools/warp_clip",
            json!({ "clip": clip, "warp": true, "original_bpm": 96 }),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        assert_eq!(v["warp"], true);
        {
            let st = state.studio.lock().unwrap();
            let ClipContent::Audio { warp, .. } = &st.session.project().clip(clip).unwrap().content
            else {
                panic!()
            };
            assert_eq!(warp.original_bpm, Some(96.0));
        }
        let (s, _) = call(&app, "/api/audio-tools/execute", json!({})).await;
        assert_eq!(s, StatusCode::NOT_FOUND);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn every_tool_named_exists() {
        let all: Vec<&str> = studio_mcp::tools::all().iter().map(|t| t.name).collect();
        for t in TOOLS {
            assert!(all.contains(t), "{t}");
        }
    }
}
