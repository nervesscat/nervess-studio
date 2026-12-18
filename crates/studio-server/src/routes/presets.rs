//! The user's presets, chains and templates (kept under the data dir, see
//! `studio_files::presets`):
//! - `GET /api/presets?kind=` → `{presets: [{..., favourite}], favourites: [key]}`;
//!   `POST /api/presets {device, name, tags?, category?, overwrite?}` saves a device as it is now;
//!   `POST /api/presets/rename {kind, from, to}`, `POST /api/presets/delete {kind, name}`;
//!   `POST /api/presets/apply {device, kind?, name}` loads one into a device (one undo step);
//!   `POST /api/presets/favourite {key, on}` (`"device:synth.fm4:Glass Bell"`, factory presets too).
//! - `GET /api/chains`; `POST /api/chains {track, name, tags?, category?, overwrite?}`;
//!   `POST /api/chains/rename {from, to}`, `POST /api/chains/delete {name}`;
//!   `POST /api/chains/apply {track, name}` replaces the track's devices (one undo step).
//! - `GET /api/templates?full=1` (built-in first; a summary of each project unless `full`);
//!   `POST /api/templates {name, genre?, description?, tags?, keep_clips?, overwrite?}` from the
//!   open project; `POST /api/templates/rename {from, to}`, `POST /api/templates/delete {name}`;
//!   `POST /api/templates/new {name}` opens a new project from one.
//!
//! Saving, renaming and deleting touch files only; applying goes through commands.

use super::error;
use super::files::autosave_if_dirty;
use crate::state::AppState;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use studio_core::{Actor, Command, Id, Source};
use studio_files::presets::{self as store, FavKey, PresetStore, Template};
use studio_soundbank::Library;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/presets", get(list_presets).post(save_preset))
        .route("/api/presets/rename", post(rename_preset))
        .route("/api/presets/delete", post(delete_preset))
        .route("/api/presets/apply", post(apply_preset))
        .route("/api/presets/favourite", post(favourite))
        .route("/api/chains", get(list_chains).post(save_chain))
        .route("/api/chains/rename", post(rename_chain))
        .route("/api/chains/delete", post(delete_chain))
        .route("/api/chains/apply", post(apply_chain))
        .route("/api/templates", get(list_templates).post(save_template))
        .route("/api/templates/rename", post(rename_template))
        .route("/api/templates/delete", post(delete_template))
        .route("/api/templates/new", post(new_from_template))
}

fn presets(st: &AppState) -> PresetStore {
    PresetStore::new(&st.studio.lock().unwrap().data_dir)
}

/// A store failure as `{error}`: a missing entry is 404, a refused name or value 400. The data
/// dir is left out of the message.
fn store_error(e: studio_files::Error) -> Response {
    match e {
        studio_files::Error::Invalid { reason, .. } if reason.starts_with("no ") => {
            error(StatusCode::NOT_FOUND, reason)
        }
        studio_files::Error::Invalid { reason, .. } => error(StatusCode::BAD_REQUEST, reason),
        e => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

fn reply<T: serde::Serialize>(r: studio_files::Result<T>) -> Response {
    match r {
        Ok(v) => Json(json!(v)).into_response(),
        Err(e) => store_error(e),
    }
}

fn ok(r: studio_files::Result<()>) -> Response {
    reply(r.map(|()| json!({ "ok": true })))
}

/// Runs `commands` as one undo step from the UI and tells every socket.
fn run(st: &AppState, commands: Vec<Command>, event: &str, detail: Value) -> Response {
    let res = {
        let mut s = st.studio.lock().unwrap();
        let res = s
            .session
            .execute_batch(&Actor::human(), Source::Ui, commands);
        if res.is_ok() {
            s.session
                .note_event(&Actor::human(), Source::Ui, event, detail);
        }
        res
    };
    match res {
        Ok(outcomes) => {
            st.changed();
            Json(json!({ "outcomes": outcomes })).into_response()
        }
        Err(e) => error(StatusCode::UNPROCESSABLE_ENTITY, e),
    }
}

// Device presets

#[derive(Deserialize)]
struct KindQuery {
    kind: Option<String>,
}

async fn list_presets(State(st): State<AppState>, Query(q): Query<KindQuery>) -> Json<Value> {
    let s = presets(&st);
    let data_dir = st.studio.lock().unwrap().data_dir.clone();
    let lib = Library::open(&data_dir);
    let favs = s.favourites();
    let kind = q.kind.as_deref().map(str::trim).filter(|k| !k.is_empty());
    let list: Vec<Value> = s
        .list_devices(kind)
        .into_iter()
        // A preset whose SoundFont copy or library entry is gone cannot load: leave it out.
        .filter(|p| !studio_soundbank::data_bank_missing(&lib, &p.data))
        .map(|p| {
            let key = FavKey::Device {
                kind: p.kind.clone(),
                name: p.name.clone(),
            };
            let mut v = json!(p);
            v["favourite"] = json!(favs.contains(&key.to_string()));
            v
        })
        .collect();
    Json(json!({ "presets": list, "favourites": favs }))
}

#[derive(Deserialize)]
struct SaveBody {
    name: String,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    category: String,
    #[serde(default)]
    overwrite: bool,
}

#[derive(Deserialize)]
struct SavePresetBody {
    device: Id,
    #[serde(flatten)]
    save: SaveBody,
}

async fn save_preset(State(st): State<AppState>, Json(b): Json<SavePresetBody>) -> Response {
    let device = st
        .studio
        .lock()
        .unwrap()
        .session
        .project()
        .device(b.device)
        .cloned();
    let Some(device) = device else {
        return error(StatusCode::NOT_FOUND, format!("no device {}", b.device));
    };
    let p = store::preset_of(&device, &b.save.name, &b.save.tags, &b.save.category);
    reply(presets(&st).save_device(p, b.save.overwrite))
}

#[derive(Deserialize)]
struct RenameBody {
    #[serde(default)]
    kind: String,
    from: String,
    to: String,
}

#[derive(Deserialize)]
struct NameBody {
    #[serde(default)]
    kind: String,
    name: String,
}

async fn rename_preset(State(st): State<AppState>, Json(b): Json<RenameBody>) -> Response {
    if b.kind.trim().is_empty() {
        return error(StatusCode::BAD_REQUEST, "kind is empty");
    }
    reply(presets(&st).rename_device(&b.kind, &b.from, &b.to))
}

async fn delete_preset(State(st): State<AppState>, Json(b): Json<NameBody>) -> Response {
    if b.kind.trim().is_empty() {
        return error(StatusCode::BAD_REQUEST, "kind is empty");
    }
    ok(presets(&st).delete_device(&b.kind, &b.name))
}

#[derive(Deserialize)]
struct ApplyPresetBody {
    device: Id,
    kind: Option<String>,
    name: String,
}

async fn apply_preset(State(st): State<AppState>, Json(b): Json<ApplyPresetBody>) -> Response {
    let (device, project, data_dir) = {
        let s = st.studio.lock().unwrap();
        let p = s.session.project();
        (p.device(b.device).cloned(), p.clone(), s.data_dir.clone())
    };
    let Some(device) = device else {
        return error(StatusCode::NOT_FOUND, format!("no device {}", b.device));
    };
    let kind = b.kind.unwrap_or_else(|| device.kind.clone());
    let Some(preset) = presets(&st).get_device(&kind, &b.name) else {
        return error(
            StatusCode::NOT_FOUND,
            format!("no {kind} preset {:?}", b.name.trim()),
        );
    };
    let mut commands = match store::device_commands(&device, &preset) {
        Ok(c) => c,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    // A SoundFont preset must still have its library copy; link the bank in the same undo step
    // when this project does not know it yet.
    let lib = Library::open(&data_dir);
    match studio_soundbank::preset_bank_command(&project, &lib, &preset.data, &preset.name) {
        Ok(Some(link)) => commands.push(link),
        Ok(None) => {}
        Err(e) => return error(StatusCode::UNPROCESSABLE_ENTITY, e),
    }
    let detail =
        json!({ "device": device.id, "kind": preset.kind, "preset": preset.name, "user": true });
    run(&st, commands, "preset_load", detail)
}

#[derive(Deserialize)]
struct FavouriteBody {
    key: String,
    on: bool,
}

async fn favourite(State(st): State<AppState>, Json(b): Json<FavouriteBody>) -> Response {
    let Some(key) = FavKey::parse(b.key.trim()) else {
        return error(
            StatusCode::BAD_REQUEST,
            "key: \"device:<kind>:<name>\", \"chain:<name>\" or \"template:<name>\"",
        );
    };
    let s = presets(&st);
    match s.set_favourite(&key, b.on) {
        Ok(()) => Json(json!({ "favourites": s.favourites() })).into_response(),
        Err(e) => store_error(e),
    }
}

// Chain presets

async fn list_chains(State(st): State<AppState>) -> Json<Value> {
    let s = presets(&st);
    let favs = s.favourites();
    let list: Vec<Value> = s
        .list_chains()
        .into_iter()
        .map(|c| {
            let fav = favs.contains(&FavKey::Chain(c.name.clone()).to_string());
            let mut v = json!(c);
            v["favourite"] = json!(fav);
            v
        })
        .collect();
    Json(json!({ "chains": list }))
}

#[derive(Deserialize)]
struct SaveChainBody {
    track: Id,
    #[serde(flatten)]
    save: SaveBody,
}

async fn save_chain(State(st): State<AppState>, Json(b): Json<SaveChainBody>) -> Response {
    let track = {
        let s = st.studio.lock().unwrap();
        s.session
            .project()
            .tracks
            .iter()
            .find(|t| t.id == b.track)
            .cloned()
    };
    let Some(track) = track else {
        return error(StatusCode::NOT_FOUND, format!("no track {}", b.track));
    };
    let c = store::chain_of(&track, &b.save.name, &b.save.tags, &b.save.category);
    reply(presets(&st).save_chain(c, b.save.overwrite))
}

async fn rename_chain(State(st): State<AppState>, Json(b): Json<RenameBody>) -> Response {
    reply(presets(&st).rename_chain(&b.from, &b.to))
}

async fn delete_chain(State(st): State<AppState>, Json(b): Json<NameBody>) -> Response {
    ok(presets(&st).delete_chain(&b.name))
}

#[derive(Deserialize)]
struct ApplyChainBody {
    track: Id,
    name: String,
}

async fn apply_chain(State(st): State<AppState>, Json(b): Json<ApplyChainBody>) -> Response {
    let Some(chain) = presets(&st).get_chain(&b.name) else {
        return error(
            StatusCode::NOT_FOUND,
            format!("no chain {:?}", b.name.trim()),
        );
    };
    let planned = {
        let s = st.studio.lock().unwrap();
        let p = s.session.project();
        if !p.tracks.iter().any(|t| t.id == b.track) {
            return error(StatusCode::NOT_FOUND, format!("no track {}", b.track));
        }
        store::chain_commands(p, b.track, &chain)
    };
    match planned {
        Ok(commands) => run(
            &st,
            commands,
            "chain_load",
            json!({ "track": b.track, "chain": chain.name }),
        ),
        Err(e) => error(StatusCode::BAD_REQUEST, e),
    }
}

// Templates

#[derive(Deserialize)]
struct FullQuery {
    full: Option<String>,
}

fn template_json(t: &Template, favourite: bool, full: bool) -> Value {
    let mut v = json!({
        "name": t.name,
        "genre": t.genre,
        "description": t.description,
        "tags": t.tags,
        "builtin": t.builtin,
        "favourite": favourite,
        "tracks": t.project.tracks.len(),
        "tempo_bpm": t.project.tempo_bpm,
        "created": t.created,
        "modified": t.modified,
    });
    if full {
        v["project"] = json!(t.project);
    }
    v
}

async fn list_templates(State(st): State<AppState>, Query(q): Query<FullQuery>) -> Json<Value> {
    let full = q.full.is_some_and(|f| f == "1" || f == "true");
    let s = presets(&st);
    let favs = s.favourites();
    let list: Vec<Value> = s
        .list_templates()
        .iter()
        .map(|t| {
            let fav = favs.contains(&FavKey::Template(t.name.clone()).to_string());
            template_json(t, fav, full)
        })
        .collect();
    Json(json!({ "templates": list }))
}

#[derive(Deserialize)]
struct SaveTemplateBody {
    name: String,
    #[serde(default)]
    genre: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    keep_clips: bool,
    #[serde(default)]
    overwrite: bool,
}

async fn save_template(State(st): State<AppState>, Json(b): Json<SaveTemplateBody>) -> Response {
    let project = st.studio.lock().unwrap().session.project().clone();
    let t = store::template_of(
        &project,
        &b.name,
        &b.genre,
        &b.description,
        &b.tags,
        b.keep_clips,
    );
    match presets(&st).save_template(t, b.overwrite) {
        Ok(t) => Json(template_json(&t, false, false)).into_response(),
        Err(e) => store_error(e),
    }
}

async fn rename_template(State(st): State<AppState>, Json(b): Json<RenameBody>) -> Response {
    match presets(&st).rename_template(&b.from, &b.to) {
        Ok(t) => Json(template_json(&t, false, false)).into_response(),
        Err(e) => store_error(e),
    }
}

async fn delete_template(State(st): State<AppState>, Json(b): Json<NameBody>) -> Response {
    ok(presets(&st).delete_template(&b.name))
}

/// A new project from a template, as `POST /api/files/new` (the open one is autosaved first if
/// it has unsaved changes) → the file status.
async fn new_from_template(State(st): State<AppState>, Json(b): Json<NameBody>) -> Response {
    let Some(t) = presets(&st).get_template(&b.name) else {
        return error(
            StatusCode::NOT_FOUND,
            format!("no template {:?}", b.name.trim()),
        );
    };
    let status = {
        let mut s = st.studio.lock().unwrap();
        autosave_if_dirty(&mut s);
        s.load(store::project_from(&t), None, &Actor::human(), Source::Ui);
        s.session.note_event(
            &Actor::human(),
            Source::Ui,
            "template_new",
            json!({ "template": t.name, "builtin": t.builtin, "genre": t.genre }),
        );
        s.file_json()
    };
    st.changed();
    Json(status).into_response()
}
