//! The project and its edits: get, commands, undo/redo, devices, the action log, offline render,
//! and taste events from the UI.

use super::error;
use crate::state::AppState;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use studio_core::{Actor, Command, Source};
use studio_device::{DeviceRole, Preset};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/project", get(get_project))
        .route("/api/commands", post(post_commands))
        .route("/api/undo", post(post_undo))
        .route("/api/redo", post(post_redo))
        .route("/api/devices", get(get_devices))
        .route("/api/actions", get(get_actions))
        .route("/api/render", post(post_render))
        .route("/api/event", post(post_event))
}

async fn get_project(State(st): State<AppState>) -> Json<Value> {
    Json(st.studio.lock().unwrap().project_json())
}

#[derive(Deserialize)]
struct CommandsBody {
    commands: Vec<Command>,
}

async fn post_commands(State(st): State<AppState>, Json(body): Json<CommandsBody>) -> Response {
    if let Err(e) = studio_engine::check_device_kinds(&body.commands) {
        return error(StatusCode::UNPROCESSABLE_ENTITY, e);
    }
    let res = {
        let mut s = st.studio.lock().unwrap();
        s.session
            .execute_batch(&Actor::human(), Source::Ui, body.commands)
    };
    match res {
        Ok(outcomes) => {
            st.changed();
            Json(json!({ "outcomes": outcomes })).into_response()
        }
        Err(e) => error(StatusCode::UNPROCESSABLE_ENTITY, e),
    }
}

async fn post_undo(State(st): State<AppState>) -> Json<Value> {
    let done = st
        .studio
        .lock()
        .unwrap()
        .session
        .undo(&Actor::human(), Source::Ui);
    st.changed();
    Json(json!({ "undone": done }))
}

async fn post_redo(State(st): State<AppState>) -> Json<Value> {
    let done = st
        .studio
        .lock()
        .unwrap()
        .session
        .redo(&Actor::human(), Source::Ui);
    st.changed();
    Json(json!({ "redone": done }))
}

async fn get_devices() -> Json<Value> {
    Json(devices_json().clone())
}

/// Every device type with its presets (`presets: [{name, tags, params: {id: value}}]`, empty
/// when it ships none; hosted plugins add `plugin: {format, vendor, version}`). Built-in devices are instantiated once to read them; hosted plugins'
/// come from their scan.
fn devices_json() -> &'static Value {
    static DEVICES: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
    DEVICES.get_or_init(|| {
        let list = studio_engine::device_infos()
            .into_iter()
            .map(|info| {
                let presets = match info.role {
                    _ if studio_host::is_hosted_kind(info.kind) => {
                        Some(studio_host::presets(info.kind))
                    }
                    DeviceRole::Instrument => {
                        studio_synths::create(info.kind, 48_000.0).map(|d| d.presets())
                    }
                    _ => studio_fx::create(info.kind, 48_000.0).map(|d| d.presets()),
                }
                .unwrap_or(&[]);
                // Effects say whether they listen to a key, so the rack offers a picker.
                let sidechain = match info.role {
                    DeviceRole::Instrument => None,
                    _ => studio_fx::create(info.kind, 48_000.0).map(|d| d.accepts_sidechain()),
                };
                let mut v = serde_json::to_value(info).unwrap_or(Value::Null);
                v["presets"] = presets.iter().map(preset_json).collect();
                if let Some(sc) = sidechain {
                    v["sidechain"] = json!(sc);
                }
                if let Some(p) = studio_host::plugin(info.kind) {
                    v["plugin"] = json!({
                        "format": p.format,
                        "vendor": p.vendor,
                        "version": p.version,
                    });
                }
                v
            })
            .collect();
        Value::Array(list)
    })
}

fn preset_json(p: &Preset) -> Value {
    let params: serde_json::Map<String, Value> = p
        .params
        .iter()
        .map(|(id, v)| (id.to_string(), json!(v)))
        .collect();
    json!({ "name": p.name, "tags": p.tags, "params": params })
}

#[derive(Deserialize)]
struct ActionsQuery {
    limit: Option<usize>,
}

async fn get_actions(State(st): State<AppState>, Query(q): Query<ActionsQuery>) -> Json<Value> {
    let path = st.studio.lock().unwrap().data_dir.join("actions.jsonl");
    let entries = studio_log::read_all(&path).unwrap_or_default();
    let start = entries.len().saturating_sub(q.limit.unwrap_or(200));
    Json(serde_json::to_value(&entries[start..]).unwrap_or(Value::Null))
}

#[derive(Deserialize)]
struct RenderBody {
    from_beats: Option<f64>,
    seconds: Option<f64>,
}

async fn post_render(State(st): State<AppState>, Json(body): Json<RenderBody>) -> Json<Value> {
    let (project, sample_dir) = {
        let s = st.studio.lock().unwrap();
        (s.session.project().clone(), s.sample_dir())
    };
    let from = body.from_beats.unwrap_or(0.0);
    let analysis = tokio::task::spawn_blocking(move || {
        let mut syncer = studio_engine::Syncer::new(48_000.0);
        syncer.samples().set_base_dir(Some(sample_dir));
        // As MCP's render_and_analyze: at most ten minutes.
        let audio = studio_engine::render_with(
            &mut syncer,
            &project,
            from,
            body.seconds.map(|s| s.clamp(0.1, 600.0)),
        );
        studio_engine::analysis::analyze(&audio)
    })
    .await
    .ok();
    // Rendering is not an edit but says what was listened to, as MCP's renders do.
    if let Some(a) = &analysis {
        st.studio.lock().unwrap().session.note_event(
            &Actor::human(),
            Source::Ui,
            "render",
            json!({ "from_beats": from, "seconds": a.seconds }),
        );
    }
    Json(serde_json::to_value(analysis).unwrap_or(Value::Null))
}

#[derive(Deserialize)]
struct EventBody {
    what: String,
    #[serde(default)]
    detail: Value,
}

/// A taste event from the UI (audition, solo, preset browsing...): logged, not an edit.
async fn post_event(State(st): State<AppState>, Json(body): Json<EventBody>) -> Response {
    let what = body.what.trim();
    if what.is_empty() || what.len() > 64 {
        return error(StatusCode::BAD_REQUEST, "what: 1 to 64 characters");
    }
    st.studio
        .lock()
        .unwrap()
        .session
        .note_event(&Actor::human(), Source::Ui, what, body.detail);
    Json(json!({ "ok": true })).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn devices_list_their_presets_as_param_maps() {
        let list = devices_json().as_array().unwrap();
        assert!(!list.is_empty());
        assert!(list
            .iter()
            .all(|d| d["presets"].is_array() && d["kind"].is_string()));
        let with = list
            .iter()
            .flat_map(|d| d["presets"].as_array().unwrap())
            .next()
            .expect("some built-in device ships presets");
        assert!(with["name"].is_string());
        assert!(with["tags"].is_array());
        assert!(with["params"].is_object());
    }

    #[test]
    fn effects_say_whether_they_take_a_sidechain() {
        let list = devices_json().as_array().unwrap();
        let get = |kind: &str| list.iter().find(|d| d["kind"] == kind).unwrap();
        assert_eq!(get("fx.compressor")["sidechain"], true);
        assert_eq!(get("fx.bitcrush")["sidechain"], false);
        assert!(get("synth.basic").get("sidechain").is_none());
    }
}
