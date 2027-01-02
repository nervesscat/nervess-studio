//! Hosted plugins as the UI drives them:
//! - `GET /api/plugins/running` → `{running: [{device, kind, latency, has_editor, editor_open,
//!   sandboxed, pid, crashed, hung}], sandbox}`: for a plugin in its own host process
//!   (`studio_host::sandbox`), its pid and whether that process crashed or stopped answering.
//! - `POST /api/plugins/rescan` looks in the plugin folders again (loading only new and changed
//!   files) → `{plugins, new: [name], blocked}`. Every window is then told that its device list
//!   changed, and the song's devices that were missing are loaded.
//! - `POST /api/plugins/{device}/reload` starts a new host process for a sandboxed plugin and
//!   gives it back its parameters and last state → `{device, reloaded, pid, latency}`. Not an
//!   edit (nothing to undo); logged as a `reload_plugin` event; 404 for other devices.
//! - `POST /api/plugins/editor {device, open}` opens or closes a hosted device's own editor
//!   window → `{device, editor_open}`. Opening is logged as a taste event.
//! - `GET /api/plugins/{device}/vst3-presets` → `{plugin, presets: [{name, path, folder}],
//!   user_folder}`: the `.vstpreset` files installed for a VST3 device's plugin. 400 for other
//!   devices.
//! - `POST /api/plugins/{device}/vst3-preset {path}` loads one of those presets into the device
//!   (its states become the device's data, one undo step) → `{device, preset, outcomes}`. A path
//!   that is not one of the installed presets is refused (404), as is a preset for another plugin.
//! - `POST /api/plugins/{device}/vst3-preset/save {name, overwrite?}` writes the device's current
//!   state as a `.vstpreset` in the user's preset folder for its plugin → `{device, path}`. Refuses
//!   to replace a file unless `overwrite`; 409 while the device has no state yet.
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
use std::path::PathBuf;
use studio_core::{Actor, Command, Id, Source};
use studio_host::state::{decode, CONTROLLER_STATE_KEY, STATE_KEY};
use studio_host::{live, sandbox, vstpreset, Format, PluginDesc};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/plugins/running", get(get_running))
        .route("/api/plugins/rescan", post(post_rescan))
        .route("/api/plugins/editor", post(post_editor))
        .route("/api/plugins/{device}/reload", post(post_reload))
        .route(
            "/api/plugins/sandboxed",
            get(get_sandboxed).put(put_sandboxed),
        )
        .route("/api/plugins/{device}/vst3-presets", get(get_vst3_presets))
        .route("/api/plugins/{device}/vst3-preset", post(post_vst3_preset))
        .route(
            "/api/plugins/{device}/vst3-preset/save",
            post(post_vst3_save),
        )
}

async fn post_rescan() -> Response {
    let done = tokio::task::spawn_blocking(|| {
        let before: Vec<String> = studio_host::plugins().iter().map(|p| p.kind()).collect();
        let found = studio_host::rescan();
        let new: Vec<&str> = found
            .iter()
            .filter(|p| !before.contains(&p.kind()))
            .map(|p| p.name.as_str())
            .collect();
        json!({ "plugins": found.len(), "new": new, "blocked": studio_host::blocked().len() })
    })
    .await;
    match done {
        Ok(v) => Json(v).into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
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

/// The VST3 plugin a device runs, or the response that says why it does not.
fn vst3_plugin(st: &AppState, device: Id) -> Result<PluginDesc, Response> {
    let kind = {
        let s = st.studio.lock().unwrap();
        match s.session.project().device(device) {
            None => return Err(error(StatusCode::NOT_FOUND, format!("no device {device}"))),
            Some(d) => d.kind.clone(),
        }
    };
    match studio_host::parse_kind(&kind) {
        Some((Format::Vst3, _)) => {}
        _ => {
            return Err(error(
                StatusCode::BAD_REQUEST,
                format!("device {device} ({kind}) is not a VST3 plugin"),
            ))
        }
    }
    studio_host::plugin(&kind).ok_or_else(|| {
        error(
            StatusCode::NOT_FOUND,
            format!("the VST3 plugin {kind} is not installed"),
        )
    })
}

async fn get_vst3_presets(State(st): State<AppState>, Path(device): Path<Id>) -> Response {
    let desc = match vst3_plugin(&st, device) {
        Ok(d) => d,
        Err(r) => return r,
    };
    let listed = tokio::task::spawn_blocking(move || {
        json!({
            "plugin": desc.name,
            "presets": vstpreset::find(&desc.id, &desc.vendor, &desc.name),
            "user_folder": vstpreset::user_folder(&desc.vendor, &desc.name),
        })
    })
    .await;
    match listed {
        Ok(v) => Json(v).into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

#[derive(Deserialize)]
struct Vst3PresetBody {
    path: String,
}

async fn post_vst3_preset(
    State(st): State<AppState>,
    Path(device): Path<Id>,
    Json(b): Json<Vst3PresetBody>,
) -> Response {
    let desc = match vst3_plugin(&st, device) {
        Ok(d) => d,
        Err(r) => return r,
    };
    let path = PathBuf::from(&b.path);
    let checked = tokio::task::spawn_blocking(move || {
        let installed = vstpreset::find(&desc.id, &desc.vendor, &desc.name);
        if !installed.iter().any(|f| f.path == path) {
            return Err((
                StatusCode::NOT_FOUND,
                format!(
                    "{} is not an installed preset for {}",
                    path.display(),
                    desc.name
                ),
            ));
        }
        let preset = vstpreset::read(&path).map_err(|e| (StatusCode::UNPROCESSABLE_ENTITY, e))?;
        if !vstpreset::is_for(&preset, &desc.id) {
            return Err((
                StatusCode::BAD_REQUEST,
                format!(
                    "{} is a preset for another plugin, not {}",
                    path.display(),
                    desc.name
                ),
            ));
        }
        let name = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        Ok((preset, name))
    })
    .await;
    let (preset, name) = match checked {
        Ok(Ok(v)) => v,
        Ok(Err((status, msg))) => return error(status, msg),
        Err(e) => return error(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    let commands: Vec<Command> = vstpreset::data_entries(&preset)
        .into_iter()
        .map(|(key, value)| Command::SetDeviceData { device, key, value })
        .collect();
    let res = {
        let mut s = st.studio.lock().unwrap();
        let res = s
            .session
            .execute_batch(&Actor::human(), Source::Ui, commands);
        if res.is_ok() {
            s.session.note_event(
                &Actor::human(),
                Source::Ui,
                "load_vst3_preset",
                json!({ "device": device, "preset": name }),
            );
        }
        res
    };
    match res {
        Ok(outcomes) => {
            st.changed();
            Json(json!({ "device": device, "preset": name, "outcomes": outcomes })).into_response()
        }
        Err(e) => error(StatusCode::UNPROCESSABLE_ENTITY, e),
    }
}

#[derive(Deserialize)]
struct Vst3SaveBody {
    name: String,
    #[serde(default)]
    overwrite: bool,
}

async fn post_vst3_save(
    State(st): State<AppState>,
    Path(device): Path<Id>,
    Json(b): Json<Vst3SaveBody>,
) -> Response {
    let desc = match vst3_plugin(&st, device) {
        Ok(d) => d,
        Err(r) => return r,
    };
    let (component, controller) = {
        let s = st.studio.lock().unwrap();
        let Some(d) = s.session.project().device(device) else {
            return error(StatusCode::NOT_FOUND, format!("no device {device}"));
        };
        let component = d
            .data
            .get(STATE_KEY)
            .filter(|s| !s.is_empty())
            .and_then(|s| decode(s));
        let controller = d
            .data
            .get(CONTROLLER_STATE_KEY)
            .filter(|s| !s.is_empty())
            .and_then(|s| decode(s));
        (component, controller)
    };
    let Some(component) = component else {
        return error(
            StatusCode::CONFLICT,
            "this plugin has no state yet: change something in it first",
        );
    };
    let (name, overwrite) = (b.name, b.overwrite);
    let written = tokio::task::spawn_blocking(move || -> Result<PathBuf, (StatusCode, String)> {
        let path = vstpreset::user_path(&desc.vendor, &desc.name, &name).ok_or((
            StatusCode::UNPROCESSABLE_ENTITY,
            "there is no preset folder (no home directory)".to_string(),
        ))?;
        if path.exists() && !overwrite {
            return Err((
                StatusCode::CONFLICT,
                format!("{} exists; overwrite to replace it", path.display()),
            ));
        }
        let preset = vstpreset::Preset {
            class_id: vstpreset::canonical_class_id(&desc.id),
            component,
            controller,
            info: None,
        };
        vstpreset::write(&path, &preset).map_err(|e| (StatusCode::UNPROCESSABLE_ENTITY, e))?;
        Ok(path)
    })
    .await;
    let path = match written {
        Ok(Ok(path)) => path,
        Ok(Err((status, msg))) => return error(status, msg),
        Err(e) => return error(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    {
        let mut s = st.studio.lock().unwrap();
        s.session.note_event(
            &Actor::human(),
            Source::Ui,
            "save_vst3_preset",
            json!({ "device": device, "path": path }),
        );
    }
    Json(json!({ "device": device, "path": path })).into_response()
}
