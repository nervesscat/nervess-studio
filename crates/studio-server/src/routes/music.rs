//! The music tools (the MCP's melodic transforms, harmonies, voicings and grooves) for the UI's
//! menus: `POST /api/music/{tool}` with the tool's arguments runs it as the human, one undo step
//! like any edit. Only editing music tools are offered here; the rest of the MCP stays at `/mcp`.

use crate::routes::error;
use crate::state::AppState;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::Value;
use studio_core::Actor;

/// The tools the UI may run.
pub const TOOLS: &[&str] = &[
    "melodic_transform",
    "harmonize",
    "revoice_chords",
    "apply_groove",
    "fit_to_scale",
    "transpose_in_key",
    "humanize",
    "quantize",
    // Writers, into the clip (its notes are replaced).
    "write_chords",
    "write_bassline",
    "write_arpeggio",
    "write_melody",
    "write_drums",
];

pub fn router() -> Router<AppState> {
    Router::new().route("/api/music/{tool}", post(run_tool))
}

async fn run_tool(
    State(st): State<AppState>,
    Path(tool): Path<String>,
    Json(args): Json<Value>,
) -> Response {
    if !TOOLS.contains(&tool.as_str()) {
        return error(StatusCode::NOT_FOUND, format!("no music tool {tool}"));
    }
    let Some(t) = studio_mcp::tools::all()
        .into_iter()
        .find(|t| t.name == tool)
    else {
        return error(StatusCode::NOT_FOUND, format!("no music tool {tool}"));
    };
    let result = {
        let mut s = st.studio.lock().unwrap();
        let data_dir = s.data_dir.clone();
        let mut ctx = studio_mcp::Ctx::new(&mut s.session, Actor::human(), data_dir);
        (t.call)(&mut ctx, &args)
    };
    match result {
        Ok(v) => {
            st.changed();
            Json(v).into_response()
        }
        Err(e) => error(StatusCode::BAD_REQUEST, e),
    }
}

#[cfg(test)]
mod tests {
    use super::TOOLS;
    use crate::routes;
    use crate::state::{AppState, Studio};
    use crate::transport::Transport;
    use axum::body::{to_bytes, Body};
    use axum::http::{header, Request, StatusCode};
    use serde_json::{json, Value};
    use studio_core::{ClipContent, Project, Session};
    use tower::ServiceExt;

    #[tokio::test]
    async fn a_music_tool_edits_as_the_human_in_one_undo_step() {
        let dir = std::env::temp_dir().join(format!("studio-http-music-{}", std::process::id()));
        let st = AppState::new(
            Studio::new(Session::new(Project::default()), dir.clone()),
            Transport::new(),
            None,
        );
        let app = routes::app(st.clone());
        let call = |uri: &str, body: Value| {
            let req = Request::builder()
                .method("POST")
                .uri(uri)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string()))
                .unwrap();
            let app = app.clone();
            async move {
                let resp = app.oneshot(req).await.unwrap();
                let status = resp.status();
                let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
                (
                    status,
                    serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null),
                )
            }
        };
        let cmds = json!({ "commands": [
            { "type": "add_track", "name": "Lead", "kind": "instrument", "color": null, "index": null },
        ] });
        call("/api/commands", cmds).await;
        let track = st.studio.lock().unwrap().session.project().tracks[0].id;
        let clip = json!({ "commands": [
            { "type": "add_midi_clip", "track": track, "start": 0.0, "length": 4.0, "name": "Riff" },
        ] });
        call("/api/commands", clip).await;
        let clip = st.studio.lock().unwrap().session.project().clips[0].id;
        let notes = json!({ "commands": [{ "type": "add_notes", "clip": clip, "notes": [
            { "pitch": 60, "start": 0.0, "length": 1.0 },
            { "pitch": 64, "start": 1.0, "length": 1.0 },
        ] }] });
        call("/api/commands", notes).await;

        let (status, _) = call(
            "/api/music/melodic_transform",
            json!({ "clip": clip, "mode": "retrograde" }),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        {
            let s = st.studio.lock().unwrap();
            let ClipContent::Midi { notes } = &s.session.project().clips[0].content else {
                panic!()
            };
            let first = notes.iter().find(|n| n.start == 0.0).unwrap();
            assert_eq!(first.pitch, 64, "the pitches run backwards");
        }
        // A writer replaces the clip's notes with the part, in the key given.
        let (status, v) = call(
            "/api/music/write_chords",
            json!({ "clip": clip, "key": "A minor", "progression": "i VI III VII" }),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{v}");
        {
            let s = st.studio.lock().unwrap();
            let ClipContent::Midi { notes } = &s.session.project().clips[0].content else {
                panic!()
            };
            assert!(notes.len() >= 12, "four chords: {}", notes.len());
        }
        call("/api/undo", json!({})).await;

        // Not every MCP tool is offered, and a bad argument is a 400.
        let (status, _) = call("/api/music/save_project", json!({})).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, v) = call("/api/music/melodic_transform", json!({ "clip": 999 })).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
        // One undo takes the whole transform back.
        call("/api/undo", json!({})).await;
        let s = st.studio.lock().unwrap();
        let ClipContent::Midi { notes } = &s.session.project().clips[0].content else {
            panic!()
        };
        assert_eq!(notes.iter().find(|n| n.start == 0.0).unwrap().pitch, 60);
        drop(s);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn every_offered_tool_exists() {
        let all = studio_mcp::tools::all();
        for name in TOOLS {
            assert!(all.iter().any(|t| t.name == *name), "{name}");
        }
    }
}
