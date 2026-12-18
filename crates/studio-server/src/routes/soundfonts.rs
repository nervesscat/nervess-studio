//! The presets of a SoundFont, for the device rack's `sf2_preset` dropdown.
//!
//! - `GET /api/soundfonts/presets?path=<sf2 value>&preset=<sf2_preset value>` →
//!   `{presets: [{index, name, bank, program}], selected}`. `path` is the multisampler's `sf2`
//!   data (a plain path or `soundbank:<id>/<file>`, resolved through the library); `selected` is
//!   the index the loader would pick for `preset` (0 for an empty `preset`), or null when it
//!   names no preset in the file.
//!
//! - `POST /api/soundfonts/upload?set=&name=` (the file's bytes) stores a dropped file in
//!   `<data>/imports/<set>/<name>` → `{path}`. A drop of several files (an `.sfz` and the WAVs it
//!   names) uses one `set` for all of them, so the library's relative sample paths still resolve.
//! - `POST /api/soundfonts/library` JSON `{device, path, preset?}` loads a library file as the
//!   multisampler's library, as the `load_multisample` tool does (one undo step, replacing the
//!   previous library). An `.sf2` is copied into the soundbank library (once per content) and
//!   its presets become synth.multisampler user presets; the reply adds `linked` (`"new"` when
//!   it was copied now, `"existing"` when the same content was already there, or null for an
//!   `.sfz` that could not be linked) and `soundbank` (`{id}`). An `.sfz` keeps the upload's
//!   staging folder and is linked there in place. A file that does not parse is a 422 and the
//!   library is unchanged.
//!
//! The file is read on a blocking thread and the preset lists are kept in a small cache keyed by
//! the resolved path and its modification time, so re-selecting presets does not re-parse a
//! large file. The studio lock is never taken: the route needs no project state.

use super::error;
use crate::state::AppState;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;
use studio_core::{Actor, Source};
use studio_mcp::Ctx;
use studio_soundbank::{Library, Origin};
use studio_synths::sf2::{self, PresetInfo};

/// The biggest SoundFont the library route takes (the page holds the file in memory while it uploads).
const MAX_UPLOAD: usize = 512 << 20;

/// How many parsed preset lists are kept.
const CACHE_SIZE: usize = 8;

type Key = (PathBuf, Option<SystemTime>);

static CACHE: Mutex<Vec<(Key, Arc<Vec<PresetInfo>>)>> = Mutex::new(Vec::new());

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/soundfonts/presets", get(presets))
        .route(
            "/api/soundfonts/upload",
            post(post_upload).layer(DefaultBodyLimit::max(MAX_UPLOAD)),
        )
        .route("/api/soundfonts/library", post(post_library))
}

#[derive(Deserialize)]
struct Params {
    #[serde(default)]
    path: String,
    #[serde(default)]
    preset: String,
}

async fn presets(State(st): State<AppState>, Query(q): Query<Params>) -> Response {
    if q.path.trim().is_empty() {
        return error(StatusCode::UNPROCESSABLE_ENTITY, "no soundfont path");
    }
    let data_dir = st.studio.lock().unwrap().data_dir.clone();
    let out = tokio::task::spawn_blocking(move || listing(&data_dir, &q.path, &q.preset)).await;
    match out {
        Ok(Ok(v)) => Json(v).into_response(),
        Ok(Err(e)) => error(StatusCode::UNPROCESSABLE_ENTITY, e),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

/// The answer for one `sf2` value and `sf2_preset` value (see the module docs).
pub fn listing(data_dir: &Path, path: &str, preset: &str) -> Result<Value, String> {
    let resolved = if let Some((id, _)) = studio_synths::bankref::parse(path) {
        Library::open(data_dir)
            .data_path(path)
            .ok_or_else(|| format!("soundbank `{id}`: the SoundFont is missing from the library"))?
    } else {
        PathBuf::from(resolve_data(data_dir, path))
    };
    let list = cached(&resolved)?;
    let selected = if preset.trim().is_empty() {
        (!list.is_empty()).then_some(0)
    } else {
        sf2::select(&list, preset).ok()
    };
    let presets: Vec<Value> = list
        .iter()
        .enumerate()
        .map(|(index, p)| {
            json!({ "index": index, "name": p.name, "bank": p.bank, "program": p.program })
        })
        .collect();
    Ok(json!({ "presets": presets, "selected": selected }))
}

/// A data value as the file to read: a `soundbank:` path through this data dir's library, else
/// the value itself.
fn resolve_data(data_dir: &Path, value: &str) -> String {
    if let Some(p) = Library::open(data_dir).data_path(value) {
        return p.to_string_lossy().into_owned();
    }
    value.to_string()
}

/// The parsed preset list of `path`, from the cache when the file has not changed since.
fn cached(path: &PathBuf) -> Result<Arc<Vec<PresetInfo>>, String> {
    let modified = std::fs::metadata(path).and_then(|m| m.modified()).ok();
    let key = (path.clone(), modified);
    if let Some((_, list)) = CACHE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .find(|(k, _)| *k == key)
    {
        return Ok(list.clone());
    }
    let list = Arc::new(sf2::presets(path)?);
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    cache.retain(|(k, _)| k.0 != key.0);
    if cache.len() >= CACHE_SIZE {
        cache.remove(0);
    }
    cache.push((key, list.clone()));
    Ok(list)
}

#[derive(Deserialize)]
struct Upload {
    set: Option<String>,
    name: Option<String>,
}

async fn post_upload(State(st): State<AppState>, Query(q): Query<Upload>, body: Bytes) -> Response {
    let data_dir = st.studio.lock().unwrap().data_dir.clone();
    match store_upload(
        &data_dir,
        q.set.as_deref().unwrap_or(""),
        q.name.as_deref().unwrap_or(""),
        &body,
    ) {
        Ok(p) => Json(json!({ "path": p.to_string_lossy() })).into_response(),
        Err(e) => error(StatusCode::UNPROCESSABLE_ENTITY, e),
    }
}

async fn post_library(State(st): State<AppState>, body: Bytes) -> Response {
    let data_dir = st.studio.lock().unwrap().data_dir.clone();
    let args = match serde_json::from_slice::<Value>(&body) {
        Ok(v) if v.is_object() => v,
        Ok(_) => {
            return error(
                StatusCode::UNPROCESSABLE_ENTITY,
                "the body must be a JSON object",
            )
        }
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    let st2 = st.clone();
    let done = tokio::task::spawn_blocking(move || load_library(&st2, &data_dir, args)).await;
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

/// Keeps an uploaded file under `<data>/imports/<set>/`. `set` names one drop (letters, digits,
/// `-` and `_`), so the files of a drop sit together and keep their names.
fn store_upload(data_dir: &Path, set: &str, name: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    let file = Path::new(name.trim())
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.is_empty())
        .ok_or("the upload needs a `name` (the file's name)")?;
    let set = set.trim();
    if set.is_empty()
        || set.len() > 64
        || !set
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err("the upload needs a `set` (letters, digits, - and _)".into());
    }
    let dir = data_dir.join("imports").join(set);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(&file);
    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    Ok(path)
}

/// Loads the library under the studio lock, then links the file when it is not a SoundFont
/// (an `.sfz` or sample folder, linked in place where the upload stored it). Returns the reply
/// and whether the project changed (the caller broadcasts that).
fn load_library(st: &AppState, data_dir: &Path, args: Value) -> (Result<Value, String>, bool) {
    let mut s = st.studio.lock().unwrap();
    let before = s.session.revision();
    let out = {
        let mut ctx = Ctx::new(&mut s.session, Actor::human(), data_dir.to_path_buf());
        ctx.source = Source::Ui;
        run_tool(&mut ctx, "load_multisample", &args).map(|mut v| {
            let is_sf2 = v["format"].as_str() == Some("sf2");
            if is_sf2 {
                // The SoundFont was copied into the library and its presets registered by the
                // tool; "linked" now says whether the copy is new or was already there.
                let reused = v["reused"].as_bool().unwrap_or(false);
                if let Some(o) = v.as_object_mut() {
                    o.insert(
                        "linked".into(),
                        json!(if reused { "existing" } else { "new" }),
                    );
                }
            } else {
                let shown = v["path"].as_str().unwrap_or_default().to_string();
                let link = link_in_place(&mut ctx, data_dir, &shown);
                v.as_object_mut()
                    .into_iter()
                    .for_each(|o| o.extend(link.as_object().cloned().unwrap_or_default()));
            }
            v
        })
    };
    let changed = s.session.revision() != before;
    (out, changed)
}

/// Links a SoundFont file in place in the soundbank library, unless it is linked already.
fn link_in_place(ctx: &mut Ctx, data_dir: &Path, shown: &str) -> Value {
    let lib = Library::open(data_dir);
    let existing = lib
        .entries()
        .into_iter()
        .find(|e| matches!(&e.origin, Origin::Linked { path } if path == shown));
    if let Some(e) = existing {
        return json!({ "linked": "existing", "soundbank": { "id": e.id } });
    }
    match run_tool(ctx, "add_soundbank", &json!({ "path": shown })) {
        Ok(v) => json!({ "linked": "new", "soundbank": v["soundbank"] }),
        Err(e) => json!({ "linked": null, "link_error": e }),
    }
}

fn run_tool(ctx: &mut Ctx, name: &str, args: &Value) -> Result<Value, String> {
    let tool = studio_mcp::tools::all()
        .into_iter()
        .find(|t| t.name == name)
        .ok_or_else(|| format!("no tool {name}"))?;
    (tool.call)(ctx, args)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::StatusCode;

    #[test]
    fn lists_presets_and_the_selected_one() {
        let p = std::env::temp_dir().join(format!("soundfonts-route-{}.sf2", std::process::id()));
        std::fs::write(&p, sf2::tests_support::tiny_sf2()).unwrap();
        let dir = std::env::temp_dir();
        let path = p.to_str().unwrap();
        let sel = |preset: &str| listing(&dir, path, preset).unwrap()["selected"].clone();
        let v = listing(&dir, path, "").unwrap();
        assert_eq!(
            v["presets"],
            json!([{"index": 0, "name": "Test", "bank": 0, "program": 5}])
        );
        assert_eq!(sel(""), json!(0));
        assert_eq!(sel("0"), json!(0));
        assert_eq!(sel("0:5"), json!(0));
        assert_eq!(sel("test"), json!(0));
        assert_eq!(sel("nope"), Value::Null);
        assert_eq!(sel("3:4"), Value::Null);
        assert!(listing(&dir, &p.with_extension("missing").to_string_lossy(), "").is_err());
        std::fs::remove_file(p).ok();
    }

    /// A raw upload (the body is the file) to `uri`, as the UI sends a dropped file.
    async fn upload(
        app: &axum::Router,
        uri: &str,
        bytes: Vec<u8>,
    ) -> (axum::http::StatusCode, Value) {
        use axum::body::{to_bytes, Body};
        use tower::ServiceExt;
        let req = axum::http::Request::post(uri)
            .header(axum::http::header::CONTENT_TYPE, "application/octet-stream")
            .body(Body::from(bytes))
            .unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        let status = resp.status();
        let body = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }

    /// A mono 16-bit WAV of a short sine, as a drop would carry it.
    fn wav(seconds: f32) -> Vec<u8> {
        let rate = 48_000u32;
        let n = (seconds * rate as f32) as u32;
        let mut out = Vec::new();
        out.extend(b"RIFF");
        out.extend((36 + n * 2).to_le_bytes());
        out.extend(b"WAVEfmt ");
        out.extend(16u32.to_le_bytes());
        out.extend(1u16.to_le_bytes()); // PCM
        out.extend(1u16.to_le_bytes()); // mono
        out.extend(rate.to_le_bytes());
        out.extend((rate * 2).to_le_bytes());
        out.extend(2u16.to_le_bytes());
        out.extend(16u16.to_le_bytes());
        out.extend(b"data");
        out.extend((n * 2).to_le_bytes());
        for i in 0..n {
            let x = (i as f32 * 0.05).sin() * 0.5;
            out.extend(((x * 32767.0) as i16).to_le_bytes());
        }
        out
    }

    fn data_of(project: &Value) -> Value {
        project["tracks"][0]["instrument"]["data"].clone()
    }

    /// A project with one multisampler track: its device id.
    async fn multisampler(app: &axum::Router) -> u64 {
        use crate::tests::call;
        let add = json!({ "commands": [
            { "type": "add_track", "name": "Lib", "kind": "instrument", "color": null, "index": null },
        ] });
        let (_, out) = call(app, "POST", "/api/commands", Some(add)).await;
        let track = out["outcomes"][0]["created"][0].as_u64().unwrap();
        let set = json!({ "commands": [
            { "type": "set_instrument", "track": track, "kind": "synth.multisampler", "name": null },
        ] });
        let (_, out) = call(app, "POST", "/api/commands", Some(set)).await;
        out["outcomes"][0]["created"][0].as_u64().unwrap()
    }

    #[test]
    fn a_missing_or_other_library_soundbank_reference_is_refused_cleanly() {
        let base = std::env::temp_dir().join(format!("soundfonts-missing-{}", std::process::id()));
        let a = base.join("a");
        let b = base.join("b");
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        let file = a.join("shared.sf2");
        std::fs::write(&file, sf2::tests_support::tiny_sf2()).unwrap();
        let lib_a = Library::open(&a);
        let entry = lib_a
            .add_link(
                &file,
                studio_soundbank::LinkRequest {
                    name: Some("Shared".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(entry.id, "shared");
        // A process-wide resolver pointing at another data dir must not be used for B.
        let target = file.clone();
        studio_synths::bankref::set_resolver(move |id, rel| {
            (id == "shared" && rel == "shared.sf2").then(|| target.clone())
        });

        for (path, id) in [
            ("soundbank:shared/shared.sf2", "shared"),
            ("soundbank:nope/frh.sf2", "nope"),
        ] {
            let err = listing(&b, path, "").unwrap_err();
            assert!(err.contains(id), "{err}");
            assert!(err.contains("missing from the library"), "{err}");
            assert!(!err.contains("No such file"), "{err}");
            assert!(!err.contains("os error"), "{err}");
            assert!(!err.contains(&a.to_string_lossy().into_owned()), "{err}");
        }
        studio_synths::bankref::set_resolver(|_, _| None);
        std::fs::remove_dir_all(&base).ok();
    }

    #[tokio::test]
    async fn applying_the_same_preset_twice_adds_one_undo_step() {
        use crate::tests::{call, studio};
        let (app, _dir) = studio("preset-reapply");
        let device = multisampler(&app).await;
        // Save a clean preset, then put a data value on the device the preset does not have.
        let (s, saved) = call(
            &app,
            "POST",
            "/api/presets",
            Some(json!({ "device": device, "name": "Clean" })),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{saved}");
        let (s, _) = call(
            &app,
            "POST",
            "/api/commands",
            Some(json!({ "commands": [
                { "type": "set_device_data", "device": device, "key": "folder", "value": "/tmp/folder" },
            ] })),
        )
        .await;
        assert_eq!(s, StatusCode::OK);
        let apply = json!({ "device": device, "kind": "synth.multisampler", "name": "Clean" });
        let (s, first) = call(&app, "POST", "/api/presets/apply", Some(apply.clone())).await;
        assert_eq!(s, StatusCode::OK, "{first}");
        let (_, after_first) = call(&app, "GET", "/api/project", None).await;
        assert_eq!(data_of(&after_first)["folder"], Value::Null);
        let revision = after_first["revision"].as_u64().unwrap();
        // A second apply is a no-op: no revision bump, no extra undo step.
        let (s, second) = call(&app, "POST", "/api/presets/apply", Some(apply)).await;
        assert_eq!(s, StatusCode::OK, "{second}");
        let (_, after_second) = call(&app, "GET", "/api/project", None).await;
        assert_eq!(after_second["revision"].as_u64(), Some(revision));
        // One undo restores the value the preset cleared.
        let (s, _) = call(&app, "POST", "/api/undo", None).await;
        assert_eq!(s, StatusCode::OK);
        let (_, undone) = call(&app, "GET", "/api/project", None).await;
        assert_eq!(data_of(&undone)["folder"], "/tmp/folder");
    }

    #[tokio::test]
    async fn a_dropped_soundfont_is_copied_into_the_library_once_and_undoes() {
        use crate::tests::{call, studio};
        let (app, dir) = studio("soundfont-library");
        let device = multisampler(&app).await;
        let bytes = sf2::tests_support::multi_preset_sf2();

        // The dropped file is stored in its drop's folder, then copied into the library.
        let (s, up) = upload(
            &app,
            "/api/soundfonts/upload?set=drop-1&name=Pokemon_DPP.sf2",
            bytes.clone(),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{up}");
        let dropped = up["path"].as_str().unwrap().to_string();
        let (s, v) = call(
            &app,
            "POST",
            "/api/soundfonts/library",
            Some(json!({ "device": device, "path": dropped })),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        assert_eq!(v["format"], "sf2");
        assert_eq!(v["zones"], 1);
        assert_eq!(v["keys"], json!([0, 127]));
        assert_eq!(v["linked"], "new", "{v}");
        assert_eq!(v["soundbank"]["id"], "pokemon-dpp", "{v}");
        let reference = "soundbank:pokemon-dpp/Pokemon_DPP.sf2";
        assert_eq!(v["path"], reference);

        // The device points at the library copy; the original drop stays where it was.
        let copy = dir
            .join("soundbanks")
            .join("banks")
            .join("pokemon-dpp")
            .join("Pokemon_DPP.sf2");
        assert_eq!(std::fs::read(&copy).unwrap(), bytes);
        assert!(
            !reference.contains("imports"),
            "the device never uses the staging path"
        );
        assert!(std::path::Path::new(&dropped).exists());
        let (_, p) = call(&app, "GET", "/api/project", None).await;
        assert_eq!(data_of(&p)["sf2"], reference);
        assert_eq!(
            data_of(&p)["sf2_preset"],
            "0:0",
            "the default preset selector is stored: {p}"
        );

        // The library registers it once, with the content's hash and no linked path.
        let (_, sb) = call(&app, "GET", "/api/soundbanks", None).await;
        let entry = sb["soundbanks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["id"] == "pokemon-dpp")
            .unwrap();
        assert_eq!(entry["name"], "Pokemon DPP");
        assert_eq!(entry["format"], "sf2");
        assert_eq!(entry["file"], "Pokemon_DPP.sf2");
        assert_eq!(entry["state"], "downloaded");
        assert_eq!(entry["downloadable"], false);
        assert_eq!(entry["linked_path"], Value::Null);
        assert_eq!(
            entry["sha256"],
            studio_soundbank::library::sha256_file(
                &dir.join("imports").join("drop-1").join("Pokemon_DPP.sf2")
            )
            .unwrap()
        );
        assert_eq!(entry["size_bytes"], bytes.len() as u64);

        // Its presets became synth.multisampler user presets, named `<Bank> – <Preset>`.
        let (_, presets) = call(&app, "GET", "/api/presets?kind=synth.multisampler", None).await;
        let names: Vec<&str> = presets["presets"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|p| p["name"].as_str())
            .collect();
        assert!(names.contains(&"Pokemon DPP – Ocarina"), "{names:?}");
        assert!(names.contains(&"Pokemon DPP – Piano (0:0)"), "{names:?}");
        assert!(names.contains(&"Pokemon DPP – Piano (1:0)"), "{names:?}");
        assert!(names.contains(&"Pokemon DPP – Flute"), "{names:?}");
        let imported = presets["presets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["name"] == "Pokemon DPP – Ocarina")
            .unwrap();
        assert_eq!(imported["kind"], "synth.multisampler");
        assert_eq!(imported["category"], "Pokemon DPP");
        assert_eq!(imported["data"]["sf2"], reference);
        assert_eq!(imported["data"]["sf2_preset"], "0:1");

        // The device rack's dropdown resolves the library reference.
        let (s, list) = call(
            &app,
            "GET",
            &format!(
                "/api/soundfonts/presets?path={}&preset=",
                urlencode(reference)
            ),
            None,
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{list}");
        assert_eq!(list["presets"].as_array().unwrap().len(), 4, "{list}");
        assert_eq!(list["presets"][1]["name"], "Ocarina");
        assert_eq!(list["selected"], 0, "{list}");

        // Applying an imported preset is one undo step that picks its own bank:program.
        let before = p["revision"].as_u64().unwrap();
        let (s, v) = call(
            &app,
            "POST",
            "/api/presets/apply",
            Some(json!({ "device": device, "kind": "synth.multisampler", "name": "Pokemon DPP – Ocarina" })),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        let (_, p) = call(&app, "GET", "/api/project", None).await;
        assert_eq!(p["revision"].as_u64(), Some(before + 1));
        assert_eq!(data_of(&p)["sf2"], reference);
        assert_eq!(data_of(&p)["sf2_preset"], "0:1");
        assert_eq!(p["soundbanks"][0]["id"], "pokemon-dpp");
        let (s, _) = call(&app, "POST", "/api/undo", None).await;
        assert_eq!(s, StatusCode::OK);
        let (_, p) = call(&app, "GET", "/api/project", None).await;
        assert_eq!(data_of(&p)["sf2"], reference);
        assert_eq!(data_of(&p)["sf2_preset"], "0:0");
        let (s, _) = call(&app, "POST", "/api/redo", None).await;
        assert_eq!(s, StatusCode::OK);
        let (_, p) = call(&app, "GET", "/api/project", None).await;
        assert_eq!(data_of(&p)["sf2_preset"], "0:1");

        // The same content dropped again, under another name and path: the same entry and file.
        let (_, up2) = upload(
            &app,
            "/api/soundfonts/upload?set=drop-2&name=Pokemon_DPP_again.sf2",
            bytes.clone(),
        )
        .await;
        let (s, v) = call(
            &app,
            "POST",
            "/api/soundfonts/library",
            Some(json!({ "device": device, "path": up2["path"] })),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        assert_eq!(v["linked"], "existing", "{v}");
        assert_eq!(v["soundbank"]["id"], "pokemon-dpp", "{v}");
        assert_eq!(v["path"], reference);
        let (_, sb) = call(&app, "GET", "/api/soundbanks", None).await;
        let copies = sb["soundbanks"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|b| b["format"] == "sf2" && b["state"] != "available")
            .count();
        assert_eq!(copies, 1, "{sb}");

        // A different file with the same name gets its own entry and distinguishable names.
        let (_, other) = upload(
            &app,
            "/api/soundfonts/upload?set=drop-3&name=Pokemon_DPP.sf2",
            sf2::tests_support::tiny_sf2(),
        )
        .await;
        let (s, v) = call(
            &app,
            "POST",
            "/api/soundfonts/library",
            Some(json!({ "device": device, "path": other["path"] })),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        assert_eq!(v["linked"], "new", "{v}");
        assert_eq!(v["soundbank"]["id"], "pokemon-dpp-2", "{v}");
        let second = "soundbank:pokemon-dpp-2/Pokemon_DPP.sf2";
        assert_eq!(v["path"], second);
        let (_, presets) = call(&app, "GET", "/api/presets?kind=synth.multisampler", None).await;
        let names: Vec<&str> = presets["presets"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|p| p["name"].as_str())
            .collect();
        assert!(names.contains(&"Pokemon DPP 2 – Test"), "{names:?}");
        assert!(names.contains(&"Pokemon DPP – Ocarina"), "{names:?}");

        // Deleting the originals (drop staging included) keeps the presets and playback paths.
        std::fs::remove_file(&dropped).ok();
        std::fs::remove_dir_all(dir.join("imports").join("drop-1")).ok();
        let (s, list) = call(
            &app,
            "GET",
            &format!(
                "/api/soundfonts/presets?path={}&preset=",
                urlencode(reference)
            ),
            None,
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{list}");
        assert_eq!(list["presets"].as_array().unwrap().len(), 4);

        // A file that is not a SoundFont: an error, and nothing is added to the library.
        let (_, before_sb) = call(&app, "GET", "/api/soundbanks", None).await;
        let before = before_sb["count"].as_u64();
        let (_, bad) = upload(
            &app,
            "/api/soundfonts/upload?set=drop-4&name=bad.sf2",
            b"not a soundfont".to_vec(),
        )
        .await;
        let (s, v) = call(
            &app,
            "POST",
            "/api/soundfonts/library",
            Some(json!({ "device": device, "path": bad["path"] })),
        )
        .await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
        assert_eq!(v["error"], "bad.sf2: not a SoundFont 2 file", "{v}");
        // A missing path is refused with the file name once and no folder or OS wording.
        let gone = dir.join("Gone.sf2");
        let (s, v) = call(
            &app,
            "POST",
            "/api/soundfonts/library",
            Some(json!({ "device": device, "path": gone.to_string_lossy() })),
        )
        .await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
        assert_eq!(v["error"], "Gone.sf2: no such file", "{v}");
        let (_, p2) = call(&app, "GET", "/api/project", None).await;
        assert_eq!(data_of(&p2)["sf2"], second);
        let (_, after) = call(&app, "GET", "/api/soundbanks", None).await;
        assert_eq!(after["count"].as_u64(), before, "{after}");
        assert!(std::fs::read_dir(dir.join("soundbanks").join("banks"))
            .unwrap()
            .flatten()
            .all(|e| !e.file_name().to_string_lossy().starts_with(".import-")));

        // A path as text: copied too, the original untouched.
        let direct = dir.join("direct.sf2");
        let mut third = sf2::tests_support::tiny_sf2();
        third[200] ^= 0x01; // a different sample byte: same shape, different content
        std::fs::write(&direct, &third).unwrap();
        let body = json!({ "device": device, "path": direct.to_string_lossy() });
        let (s, v) = call(&app, "POST", "/api/soundfonts/library", Some(body)).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        assert_eq!(v["linked"], "new", "{v}");
        assert_eq!(v["soundbank"]["id"], "direct", "{v}");
        assert!(v["path"].as_str().unwrap().starts_with("soundbank:"));
        assert!(direct.exists());

        // One undo restores the device before the last drop.
        let (s, _) = call(&app, "POST", "/api/undo", None).await;
        assert_eq!(s, StatusCode::OK);
        let (_, p) = call(&app, "GET", "/api/project", None).await;
        assert_eq!(data_of(&p)["sf2"], second);
    }

    #[tokio::test]
    async fn an_imported_preset_links_the_bank_in_a_new_project_and_undoes() {
        use crate::tests::{call, studio};
        let (app, dir) = studio("soundfont-apply-link");
        let device = multisampler(&app).await;
        let source = dir.join("sources").join("Pokemon_DPP.sf2");
        std::fs::create_dir_all(source.parent().unwrap()).unwrap();
        std::fs::write(&source, sf2::tests_support::multi_preset_sf2()).unwrap();
        let (s, v) = call(
            &app,
            "POST",
            "/api/soundfonts/library",
            Some(json!({ "device": device, "path": source.to_string_lossy() })),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        let reference = "soundbank:pokemon-dpp/Pokemon_DPP.sf2";

        // A new project has not linked the bank yet.
        let (s, _) = call(&app, "POST", "/api/files/new", Some(json!({}))).await;
        assert_eq!(s, StatusCode::OK);
        let fresh = multisampler(&app).await;
        let before = {
            let (_, p) = call(&app, "GET", "/api/project", None).await;
            p
        };
        let (s, v) = call(
            &app,
            "POST",
            "/api/presets/apply",
            Some(json!({ "device": fresh, "kind": "synth.multisampler", "name": "Pokemon DPP – Ocarina" })),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        let (_, p) = call(&app, "GET", "/api/project", None).await;
        let data = data_of(&p);
        assert_eq!(data["sf2"], reference);
        assert_eq!(data["sf2_preset"], "0:1");
        assert!(data.get("sfz").is_none() && data.get("folder").is_none());
        assert_eq!(p["soundbanks"].as_array().unwrap().len(), 1, "{p}");
        assert_eq!(p["soundbanks"][0]["id"], "pokemon-dpp");
        assert_eq!(p["soundbanks"][0]["format"], "sf2");
        assert_eq!(p["soundbanks"][0]["sha256"].as_str().unwrap().len(), 64);
        assert_eq!(
            p["revision"].as_u64(),
            before["revision"].as_u64().map(|r| r + 1)
        );

        // One undo takes back the preset and the link.
        let (s, _) = call(&app, "POST", "/api/undo", None).await;
        assert_eq!(s, StatusCode::OK);
        let (_, p) = call(&app, "GET", "/api/project", None).await;
        assert_eq!(data_of(&p)["sf2"], Value::Null);
        assert!(
            p.get("soundbanks")
                .and_then(|v| v.as_array())
                .is_none_or(|a| a.is_empty()),
            "{p}"
        );
        let (s, _) = call(&app, "POST", "/api/redo", None).await;
        assert_eq!(s, StatusCode::OK);

        // With the library copy gone, apply fails cleanly and the preset leaves the list.
        std::fs::remove_dir_all(dir.join("soundbanks").join("banks").join("pokemon-dpp")).unwrap();
        let (s, p) = call(&app, "GET", "/api/project", None).await;
        assert_eq!(s, StatusCode::OK);
        let (s, v) = call(
            &app,
            "POST",
            "/api/presets/apply",
            Some(json!({ "device": fresh, "kind": "synth.multisampler", "name": "Pokemon DPP – Ocarina" })),
        )
        .await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
        let err = v["error"].as_str().unwrap();
        assert!(err.contains("Pokemon DPP"), "{err}");
        let (_, after) = call(&app, "GET", "/api/project", None).await;
        assert_eq!(data_of(&after)["sf2"], reference);
        assert_eq!(after["revision"], p["revision"]);
        let (_, presets) = call(&app, "GET", "/api/presets?kind=synth.multisampler", None).await;
        assert!(
            presets["presets"]
                .as_array()
                .unwrap()
                .iter()
                .all(|p| !p["name"].as_str().unwrap().contains("Ocarina")),
            "{presets}"
        );
    }

    #[tokio::test]
    async fn a_dropped_sfz_loads_with_its_samples_from_its_drop_folder() {
        use crate::tests::{call, studio};
        let (app, dir) = studio("sfz-library");
        let device = multisampler(&app).await;
        // The drop: the .sfz and the WAV it names, in one folder.
        let sfz = "<region> sample=kick.wav lokey=36 hikey=60 pitch_keycenter=36\n";
        let (_, a) = upload(
            &app,
            "/api/soundfonts/upload?set=sfz-1&name=kick.wav",
            wav(0.2),
        )
        .await;
        let (s, b) = upload(
            &app,
            "/api/soundfonts/upload?set=sfz-1&name=kit.sfz",
            sfz.as_bytes().to_vec(),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{b}");
        assert_eq!(
            a["path"].as_str().unwrap().rsplit_once('/').unwrap().0,
            b["path"].as_str().unwrap().rsplit_once('/').unwrap().0
        );
        let (s, v) = call(
            &app,
            "POST",
            "/api/soundfonts/library",
            Some(json!({ "device": device, "path": b["path"] })),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        assert_eq!(v["format"], "sfz");
        assert_eq!(v["zones"], 1);
        assert_eq!(v["missing_samples"], json!([]), "{v}");
        let (_, p) = call(&app, "GET", "/api/project", None).await;
        assert_eq!(data_of(&p)["sfz"], b["path"]);
        assert!(data_of(&p)["sfz"]
            .as_str()
            .unwrap()
            .starts_with(&dir.join("imports").to_string_lossy().into_owned()));
    }

    #[tokio::test]
    async fn a_text_path_sfz_reports_the_samples_it_cannot_find() {
        use crate::tests::{call, studio};
        let (app, dir) = studio("sfz-text");
        let device = multisampler(&app).await;
        let folder = dir.join("bank");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("here.wav"), wav(0.1)).unwrap();
        let sfz = folder.join("bank.sfz");
        std::fs::write(&sfz, "<region> sample=here.wav lokey=0 hikey=63\n<region> sample=gone.wav lokey=64 hikey=127\n").unwrap();
        let (s, v) = call(
            &app,
            "POST",
            "/api/soundfonts/library",
            Some(json!({ "device": device, "path": sfz.to_string_lossy() })),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        assert_eq!(v["zones"], 2);
        let missing = v["missing_samples"].as_array().unwrap();
        assert_eq!(missing.len(), 1, "{v}");
        assert!(missing[0].as_str().unwrap().ends_with("gone.wav"), "{v}");
        assert_eq!(v["linked"], "new", "{v}");
    }

    fn urlencode(s: &str) -> String {
        s.bytes()
            .map(|b| match b {
                b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                    (b as char).to_string()
                }
                _ => format!("%{b:02X}"),
            })
            .collect()
    }
}
