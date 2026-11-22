//! The soundbank library for the UI.
//!
//! - `GET /api/soundbanks` → `{count, soundbanks: [..]}`: the library and the catalog, with each
//!   bank's state, licence and attribution (the `list_soundbanks` tool's answer).
//! - `GET /api/soundbanks/status` → the project's links (`ok`, `missing`, `changed`; whether a
//!   missing bank can be fetched again) and the downloads in progress.
//! - `POST /api/soundbanks/<tool>` with the tool's arguments as the JSON body runs one of the
//!   soundbank MCP tools as the human (logged from the UI): `search_soundbanks`, `add_soundbank`,
//!   `download_soundbank` (answers at once with its progress; poll the status), `remove_soundbank`,
//!   `soundbank_programs`, `assign_soundbank` (an undoable edit), `soundbank_credits`,
//!   `discover_soundbanks` (looks for free soundbanks on the known sources and adds them as
//!   candidates; answers at once, poll the status's `discovery`).
//! - `GET /api/soundbanks/sources` → the discovery sources and what their latest runs found.
//!
//! Downloads happen only when asked for, on their own thread: the studio lock is held for the
//! few milliseconds a call takes, never for a transfer.

use super::error;
use crate::state::AppState;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};
use studio_core::{Actor, Source};

/// The tools `POST /api/soundbanks/<tool>` runs.
pub const TOOLS: &[&str] = &[
    "search_soundbanks",
    "add_soundbank",
    "download_soundbank",
    "remove_soundbank",
    "soundbank_programs",
    "assign_soundbank",
    "soundbank_credits",
    "discover_soundbanks",
];

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/soundbanks", get(list))
        .route("/api/soundbanks/status", get(status))
        .route("/api/soundbanks/sources", get(sources))
        .route("/api/soundbanks/{tool}", post(post_tool))
}

async fn list(State(st): State<AppState>) -> Response {
    run(st, "list_soundbanks", json!({})).await
}

async fn status(State(st): State<AppState>) -> Response {
    run(st, "soundbank_status", json!({})).await
}

async fn sources(State(st): State<AppState>) -> Response {
    run(st, "soundbank_sources", json!({})).await
}

async fn post_tool(
    State(st): State<AppState>,
    Path(tool): Path<String>,
    body: Option<Json<Value>>,
) -> Response {
    let Some(name) = TOOLS.iter().find(|t| **t == tool) else {
        return error(StatusCode::NOT_FOUND, format!("no soundbank tool {tool:?}"));
    };
    let mut args = body
        .map(|Json(v)| v)
        .unwrap_or_else(|| Value::Object(Default::default()));
    if !args.is_object() {
        return error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "the body must be a JSON object",
        );
    }
    if matches!(*name, "download_soundbank" | "discover_soundbanks") {
        // The UI follows a download or a discovery run by polling; a call never waits for it.
        args["wait_seconds"] = json!(0);
    }
    run(st, name, args).await
}

async fn run(st: AppState, tool: &'static str, args: Value) -> Response {
    let Some(t) = studio_mcp::tools::all()
        .into_iter()
        .find(|t| t.name == tool)
    else {
        return error(StatusCode::NOT_FOUND, format!("no soundbank tool {tool:?}"));
    };
    let st2 = st.clone();
    // Linking a folder and checking a bank read files: off the async runtime.
    let done = tokio::task::spawn_blocking(move || {
        let mut s = st2.studio.lock().unwrap();
        let before = s.session.revision();
        let data_dir = s.data_dir.clone();
        let mut ctx = studio_mcp::Ctx::new(&mut s.session, Actor::human(), data_dir);
        ctx.source = Source::Ui;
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
    use crate::routes;
    use crate::state::{AppState, Studio};
    use crate::transport::{Audio, AudioMode};
    use axum::body::{to_bytes, Body};
    use axum::http::{header, Request, StatusCode};
    use serde_json::{json, Value};
    use studio_core::{Project, Session};
    use tower::ServiceExt;

    async fn call(app: &axum::Router, method: &str, uri: &str, body: Value) -> (StatusCode, Value) {
        let req = Request::builder()
            .method(method)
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
    async fn the_library_is_browsable_and_assignable_from_the_ui() {
        let dir =
            std::env::temp_dir().join(format!("studio-soundbanks-route-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("tiny.sf2"),
            studio_synths::sf2::tests_support::tiny_sf2(),
        )
        .unwrap();
        let state = AppState::new(
            Studio::new(Session::new(Project::default()), dir.clone()),
            Audio::open(AudioMode::Silent),
            None,
        );
        let app = routes::app(state.clone());

        let (code, v) = call(&app, "GET", "/api/soundbanks", json!({})).await;
        assert_eq!(code, StatusCode::OK);
        assert!(v["count"].as_u64().unwrap() >= 4);
        let (code, v) = call(
            &app,
            "POST",
            "/api/soundbanks/search_soundbanks",
            json!({ "query": "kalimba" }),
        )
        .await;
        assert_eq!((code, v["count"].clone()), (StatusCode::OK, json!(1)));

        let path = dir.join("tiny.sf2").to_string_lossy().into_owned();
        let (code, v) = call(
            &app,
            "POST",
            "/api/soundbanks/add_soundbank",
            json!({ "path": path, "name": "Tiny", "licence_id": "CC0-1.0" }),
        )
        .await;
        assert_eq!(code, StatusCode::OK, "{v}");
        let (_, v) = call(&app, "GET", "/api/soundbanks/status", json!({})).await;
        assert_eq!(v["problems"], 0);

        // A tool that is not a soundbank tool is not reachable here; an unknown bank is a 422.
        let (code, _) = call(&app, "POST", "/api/soundbanks/delete_track", json!({})).await;
        assert_eq!(code, StatusCode::NOT_FOUND);
        // A body that is not an object is a 422, not a panic.
        for body in [json!([1]), json!("x"), json!(5)] {
            let (code, _) = call(&app, "POST", "/api/soundbanks/download_soundbank", body).await;
            assert_eq!(code, StatusCode::UNPROCESSABLE_ENTITY);
        }
        let (code, v) = call(
            &app,
            "POST",
            "/api/soundbanks/download_soundbank",
            json!({ "id": "tiny" }),
        )
        .await;
        assert_eq!(code, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(
            v["error"].as_str().unwrap().contains("no download source"),
            "{v}"
        );

        // Assigning edits the project: it shows in the project and as a revision.
        {
            let mut s = state.studio.lock().unwrap();
            let h = studio_core::Actor::human();
            s.session
                .execute(
                    &h,
                    studio_core::Source::Ui,
                    studio_core::Command::AddTrack {
                        name: "Keys".into(),
                        kind: studio_core::TrackKind::Instrument,
                        color: None,
                        index: None,
                    },
                )
                .unwrap();
        }
        let (code, v) = call(
            &app,
            "POST",
            "/api/soundbanks/assign_soundbank",
            json!({ "track": "Keys", "id": "tiny" }),
        )
        .await;
        assert_eq!(code, StatusCode::OK, "{v}");
        assert_eq!(
            state
                .studio
                .lock()
                .unwrap()
                .session
                .project()
                .soundbanks
                .len(),
            1
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
