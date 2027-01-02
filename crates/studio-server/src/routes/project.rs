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
use std::collections::HashSet;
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
    /// Requests in a row with the same value make one undo step: an edit whose later commands need
    /// the ids the earlier ones made (a new track, its instrument, the preset).
    #[serde(default)]
    gesture: Option<String>,
}

async fn post_commands(State(st): State<AppState>, Json(body): Json<CommandsBody>) -> Response {
    if let Err(e) = studio_engine::check_device_kinds(&body.commands) {
        return error(StatusCode::UNPROCESSABLE_ENTITY, e);
    }
    let res = {
        let mut s = st.studio.lock().unwrap();
        let me = Actor::human();
        match body.gesture {
            None => s.session.execute_batch(&me, Source::Ui, body.commands),
            Some(g) => s
                .session
                .execute_batch_gesture(&me, Source::Ui, body.commands, &g),
        }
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
    Json(devices_json())
}

/// Every device type with its presets (`presets: [{name, tags, params: {id: value}}]`, empty
/// when it ships none; hosted plugins add `plugin: {format, vendor, version}`). Built-in devices are instantiated once to read them; hosted plugins'
/// come from their scan.
/// Kept until the known plugins change.
fn devices_json() -> Value {
    static DEVICES: std::sync::Mutex<Option<(u64, Value)>> = std::sync::Mutex::new(None);
    let mut kept = DEVICES.lock().unwrap();
    // Before the list is read: a change while it is being read makes it old.
    let version = studio_host::version();
    if let Some((v, list)) = kept.as_ref() {
        if *v == version {
            return list.clone();
        }
    }
    let list = list_devices();
    *kept = Some((version, list.clone()));
    list
}

fn list_devices() -> Value {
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
    /// Only the entries newer than this seq: the first `limit` of them, oldest first, so a
    /// client pages on from the last seq it got. Without it, the last `limit` entries.
    after: Option<u64>,
}

/// `GET /api/actions`: the live log's entries, without the project each session and snapshot
/// event carries (the whole project, once per start): of it, only what the entries up to the next
/// one speak of keeps its name, as `names`, so a line about another song can still say what it was.
async fn get_actions(State(st): State<AppState>, Query(q): Query<ActionsQuery>) -> Json<Value> {
    let path = st.studio.lock().unwrap().data_dir.join("actions.jsonl");
    let limit = q.limit.unwrap_or(200);
    let after = q.after;
    let mut entries = tokio::task::spawn_blocking(move || match after {
        Some(after) => studio_log::cache::read_after(&path, after, limit),
        None => studio_log::cache::read_tail(&path, limit),
    })
    .await
    .ok()
    .and_then(Result::ok)
    .unwrap_or_default();
    names_for_snapshots(&mut entries);
    Json(serde_json::to_value(&entries).unwrap_or(Value::Null))
}

/// Puts `names` (`{"12": {"name": "Bass"}, "13": {"name": "Poly", "kind": "synth.poly"}}`) where an
/// event's detail carries the project: the tracks, clips and devices later entries point at.
fn names_for_snapshots(entries: &mut [studio_log::Entry]) {
    let mut ids: HashSet<u64> = HashSet::new();
    for e in entries.iter_mut().rev() {
        match &mut e.action {
            studio_core::Action::Event { detail, .. } => {
                let Some(d) = detail.as_object_mut() else {
                    continue;
                };
                let Some(project) = d.remove("project") else {
                    ids.extend(
                        ["track", "clip", "device"]
                            .iter()
                            .filter_map(|k| d.get(*k).and_then(Value::as_u64)),
                    );
                    continue;
                };
                let mut names = serde_json::Map::new();
                named_things(&project, &ids, &mut names);
                ids.clear();
                if !names.is_empty() {
                    d.insert("names".into(), Value::Object(names));
                }
            }
            studio_core::Action::Command { command, .. }
            | studio_core::Action::Rejected { command, .. } => {
                if let Ok(v) = serde_json::to_value(command) {
                    whole_numbers(&v, &mut ids);
                }
            }
            _ => {}
        }
    }
}

/// Every whole number in a command that can be an id; a clip's notes hold none that are named.
fn whole_numbers(v: &Value, out: &mut HashSet<u64>) {
    match v {
        Value::Number(n) => out.extend(n.as_u64()),
        Value::Array(a) => a.iter().for_each(|x| whole_numbers(x, out)),
        Value::Object(o) => o
            .iter()
            .filter(|(k, _)| *k != "notes")
            .for_each(|(_, x)| whole_numbers(x, out)),
        _ => {}
    }
}

/// The objects of a project with one of `ids` and a name.
fn named_things(v: &Value, ids: &HashSet<u64>, out: &mut serde_json::Map<String, Value>) {
    match v {
        Value::Array(a) => a.iter().for_each(|x| named_things(x, ids, out)),
        Value::Object(o) => {
            let id = o.get("id").and_then(Value::as_u64);
            if let (Some(id), Some(name)) = (id.filter(|id| ids.contains(id)), o.get("name")) {
                let mut thing = json!({ "name": name });
                if let Some(kind) = o.get("params").and(o.get("kind")) {
                    thing["kind"] = kind.clone();
                }
                out.insert(id.to_string(), thing);
            }
            o.iter()
                .filter(|(k, _)| *k != "notes" && *k != "params" && *k != "data")
                .for_each(|(_, x)| named_things(x, ids, out));
        }
        _ => {}
    }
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
    fn a_plugin_installed_while_the_studio_runs_joins_the_device_list() {
        let has = |kind: &str| {
            devices_json()
                .as_array()
                .unwrap()
                .iter()
                .any(|d| d["kind"] == kind)
        };
        assert!(!has("clap:com.acme.late"));
        let plugin = serde_json::from_value(json!({
            "format": "clap", "id": "com.acme.late", "name": "Late", "role": "effect", "path": "/nowhere",
        }))
        .unwrap();
        let mut all = studio_host::plugins();
        let before = all.clone();
        all.push(plugin);
        studio_host::set_plugins(all);
        assert!(has("clap:com.acme.late"));
        studio_host::set_plugins(before);
        assert!(!has("clap:com.acme.late"));
    }

    #[test]
    fn devices_list_their_presets_as_param_maps() {
        let list = devices_json();
        let list = list.as_array().unwrap();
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
        let list = devices_json();
        let list = list.as_array().unwrap();
        let get = |kind: &str| list.iter().find(|d| d["kind"] == kind).unwrap();
        assert_eq!(get("fx.compressor")["sidechain"], true);
        assert_eq!(get("fx.bitcrush")["sidechain"], false);
        assert!(get("synth.basic").get("sidechain").is_none());
    }

    #[test]
    fn a_snapshot_event_keeps_its_other_detail_and_loses_the_project() {
        let mut e = studio_log::Entry {
            seq: 1,
            at_ms: 0,
            actor: Actor::human(),
            source: Source::Api,
            action: studio_core::Action::Event {
                what: "session_start".into(),
                detail: json!({ "project": { "name": "x" }, "path": "p.nervess" }),
            },
            project: "x".into(),
            tempo_bpm: 120.0,
        };
        names_for_snapshots(std::slice::from_mut(&mut e));
        let studio_core::Action::Event { detail, .. } = &e.action else {
            panic!("an event")
        };
        assert_eq!(detail, &json!({ "path": "p.nervess" }));
    }

    #[test]
    fn a_loaded_song_keeps_only_the_names_the_log_speaks_of() {
        let entry = |seq: u64, rest: Value| -> studio_log::Entry {
            let mut v = json!({ "seq": seq, "at_ms": 0, "actor": { "kind": "human", "name": "human" },
                "source": "ui", "project": "A", "tempo_bpm": 120.0 });
            v.as_object_mut()
                .unwrap()
                .extend(rest.as_object().unwrap().clone());
            serde_json::from_value(v).unwrap()
        };
        let song = json!({ "tracks": [
            { "id": 7, "name": "Kick", "kind": "instrument", "instrument": { "id": 9, "name": "Glue", "kind": "fx.glue", "params": {} } },
            { "id": 8, "name": "Bass", "kind": "instrument" } ] });
        let mut entries = vec![
            entry(
                1,
                json!({ "action": "event", "what": "session_start", "detail": { "path": "/a", "project": song } }),
            ),
            entry(
                2,
                json!({ "action": "command", "outcome": { "created": [] },
                    "command": { "type": "set_sidechain", "device": 9, "source": 7 } }),
            ),
            entry(
                3,
                json!({ "action": "event", "what": "session_start", "detail": { "path": "/b", "project": song } }),
            ),
        ];
        names_for_snapshots(&mut entries);
        let v = serde_json::to_value(&entries).unwrap();
        assert_eq!(
            v[0]["detail"],
            json!({ "path": "/a", "names": { "7": { "name": "Kick" }, "9": { "name": "Glue", "kind": "fx.glue" } } })
        );
        assert_eq!(v[2]["detail"], json!({ "path": "/b" }));
    }
}
