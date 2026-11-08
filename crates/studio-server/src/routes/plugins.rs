//! Hosted plugins as the UI drives them:
//! - `GET /api/plugins/running` → `{running: [{device, kind, latency, has_editor, editor_open,
//!   sandboxed, pid, crashed, hung}], sandbox}`: for a plugin in its own host process
//!   (`studio_host::sandbox`), its pid and whether that process crashed or stopped answering.
//! - `POST /api/plugins/{device}/reload` starts a new host process for a sandboxed plugin and
//!   gives it back its parameters and last state → `{device, reloaded, pid, latency}`. Not an
//!   edit (nothing to undo); logged as a `reload_plugin` event; 404 for other devices.
//! - `POST /api/plugins/editor {device, open}` opens or closes a hosted device's own editor
//!   window → `{device, editor_open}`. Opening is logged as a taste event.
//! - `GET /api/plugins/sandboxed` → `{kinds, all, host_found}`: the plugin kinds chosen to run in a
//!   host process of their own, whether `NERVESS_STUDIO_PLUGIN_SANDBOX` runs every plugin so, and
//!   whether a host binary is there.
//! - `PUT /api/plugins/sandboxed {kind, on}` chooses (or un-chooses) a plugin kind, from its next
//!   load on → `{kind, on, kinds}`; 400 for anything that is not a plugin kind. Not an edit.

use super::error;
use crate::state::AppState;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use studio_core::{Actor, Id, Source};
use studio_host::{live, sandbox};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/plugins/running", get(get_running))
        .route("/api/plugins/editor", post(post_editor))
        .route("/api/plugins/{device}/reload", post(post_reload))
        .route(
            "/api/plugins/sandboxed",
            get(get_sandboxed).put(put_sandboxed),
        )
}

async fn get_running() -> Json<Value> {
    let running = tokio::task::spawn_blocking(|| {
        let hosts = sandbox::status();
        live::running()
            .into_iter()
            .map(|r| {
                let h = hosts.iter().find(|h| h.tag == r.tag);
                json!({
                    "device": r.tag,
                    "kind": r.kind,
                    "latency": r.latency,
                    "has_editor": live::has_editor(r.tag),
                    "editor_open": live::editor_open(r.tag),
                    "sandboxed": h.is_some(),
                    "pid": h.map(|h| h.pid),
                    "crashed": h.is_some_and(|h| h.crashed),
                    "hung": h.is_some_and(|h| h.hung),
                })
            })
            .collect::<Vec<_>>()
    })
    .await
    .unwrap_or_default();
    Json(json!({ "running": running, "sandbox": sandbox::enabled() }))
}

async fn get_sandboxed() -> Json<Value> {
    let (kinds, host_found) = tokio::task::spawn_blocking(|| {
        (sandbox::sandboxed_kinds(), sandbox::find_host().is_some())
    })
    .await
    .unwrap_or_default();
    Json(json!({ "kinds": kinds, "all": sandbox::all_sandboxed(), "host_found": host_found }))
}

#[derive(Deserialize)]
struct SandboxBody {
    kind: String,
    on: bool,
}

async fn put_sandboxed(Json(b): Json<SandboxBody>) -> Response {
    if !studio_host::is_hosted_kind(&b.kind) {
        return error(
            StatusCode::BAD_REQUEST,
            format!("{} is not a plugin kind (clap:…, vst3:…, lv2:…)", b.kind),
        );
    }
    let (kind, on) = (b.kind, b.on);
    let result = tokio::task::spawn_blocking({
        let kind = kind.clone();
        move || sandbox::set_sandboxed(&kind, on)
    })
    .await;
    match result {
        Ok(Ok(kinds)) => Json(json!({ "kind": kind, "on": on, "kinds": kinds })).into_response(),
        Ok(Err(e)) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

#[derive(Deserialize)]
struct EditorBody {
    device: Id,
    open: bool,
}

async fn post_editor(State(st): State<AppState>, Json(b): Json<EditorBody>) -> Response {
    let kind = {
        let s = st.studio.lock().unwrap();
        match s.session.project().device(b.device) {
            None => return error(StatusCode::NOT_FOUND, format!("no device {}", b.device)),
            Some(d) if !studio_host::is_hosted_kind(&d.kind) => {
                return error(
                    StatusCode::BAD_REQUEST,
                    format!("device {} ({}) is not a plugin", b.device, d.kind),
                )
            }
            Some(d) => d.kind.clone(),
        }
    };
    let (device, open) = (b.device, b.open);
    let result = tokio::task::spawn_blocking(move || {
        if open {
            live::open_editor(device)?;
        } else {
            live::close_editor(device);
        }
        Ok::<bool, String>(live::editor_open(device))
    })
    .await;
    match result {
        Ok(Ok(editor_open)) => {
            if open {
                st.studio.lock().unwrap().session.note_event(
                    &Actor::human(),
                    Source::Ui,
                    "plugin_editor_opened",
                    json!({ "device": device, "kind": kind }),
                );
            }
            Json(json!({ "device": device, "editor_open": editor_open })).into_response()
        }
        Ok(Err(e)) => error(StatusCode::CONFLICT, e),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn post_reload(State(st): State<AppState>, Path(device): Path<u64>) -> Response {
    let r = tokio::task::spawn_blocking(move || sandbox::reload(device)).await;
    match r {
        Ok(Ok(0)) => error(
            StatusCode::NOT_FOUND,
            format!("device {device} is not a sandboxed plugin"),
        ),
        Ok(Ok(n)) => {
            let host = sandbox::status().into_iter().find(|s| s.tag == device);
            st.studio.lock().unwrap().session.note_event(
                &Actor::human(),
                Source::Ui,
                "reload_plugin",
                json!({ "device": device }),
            );
            Json(json!({
                "device": device,
                "reloaded": n,
                "pid": host.as_ref().map(|h| h.pid),
                "latency": host.map(|h| h.latency),
            }))
            .into_response()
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
    use axum::http::{Request, StatusCode};
    use serde_json::Value;
    use studio_core::{Project, Session};
    use tower::ServiceExt;

    async fn call(app: &axum::Router, method: &str, uri: &str) -> (StatusCode, Value) {
        let req = Request::builder()
            .method(method)
            .uri(uri)
            .body(Body::empty())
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
    async fn lists_running_plugins_and_refuses_to_reload_unsandboxed_ones() {
        let dir = std::env::temp_dir().join(format!("studio-http-hosts-{}", std::process::id()));
        let state = AppState::new(
            Studio::new(Session::new(Project::default()), dir),
            Audio::open(AudioMode::Silent),
            None,
        );
        let app = routes::app(state);
        let (s, v) = call(&app, "GET", "/api/plugins/running").await;
        assert_eq!(s, StatusCode::OK);
        assert!(v["running"].is_array(), "{v}");
        assert!(v["sandbox"].is_boolean());
        let (s, v) = call(&app, "POST", "/api/plugins/424242/reload").await;
        assert_eq!(s, StatusCode::NOT_FOUND);
        assert!(v["error"]
            .as_str()
            .unwrap()
            .contains("not a sandboxed plugin"));
    }
}
