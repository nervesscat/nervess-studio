//! The presets of a SoundFont, for the device rack's `sf2_preset` dropdown.
//!
//! - `GET /api/soundfonts/presets?path=<sf2 value>&preset=<sf2_preset value>` →
//!   `{presets: [{index, name, bank, program}], selected}`. `path` is the multisampler's `sf2`
//!   data (a plain path or `soundbank:<id>/<file>`); `selected` is the index the loader would
//!   pick for `preset` (0 for an empty `preset`), or null when it names no preset in the file.
//!
//! - `POST /api/soundfonts/upload?set=&name=` (the file's bytes) stores a dropped file in
//!   `<data>/imports/<set>/<name>` → `{path}`. A drop of several files (an `.sfz` and the WAVs it
//!   names) uses one `set` for all of them, so the library's relative sample paths still resolve.
//! - `POST /api/soundfonts/library` JSON `{device, path, preset?}` loads a library file as the
//!   multisampler's library, as the `load_multisample` tool does (one undo step, replacing the
//!   previous library), and links the file in the soundbank library in place. The reply is the
//!   tool's reply plus `linked` (`"new"`, `"existing"`, or null), `soundbank`, or `link_error`
//!   (the load still stands). A file that does not parse is a 422 and the library is unchanged.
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

async fn presets(Query(q): Query<Params>) -> Response {
    if q.path.trim().is_empty() {
        return error(StatusCode::UNPROCESSABLE_ENTITY, "no soundfont path");
    }
    let out = tokio::task::spawn_blocking(move || listing(&q.path, &q.preset)).await;
    match out {
        Ok(Ok(v)) => Json(v).into_response(),
        Ok(Err(e)) => error(StatusCode::UNPROCESSABLE_ENTITY, e),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

/// The answer for one `sf2` value and `sf2_preset` value (see the module docs).
pub fn listing(path: &str, preset: &str) -> Result<Value, String> {
    let resolved = PathBuf::from(studio_synths::bankref::resolve(path));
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

/// Loads the library under the studio lock, then links the file. Returns the reply and whether
/// the project changed (the caller broadcasts that).
fn load_library(st: &AppState, data_dir: &Path, args: Value) -> (Result<Value, String>, bool) {
    let mut s = st.studio.lock().unwrap();
    let before = s.session.revision();
    let out = {
        let mut ctx = Ctx::new(&mut s.session, Actor::human(), data_dir.to_path_buf());
        ctx.source = Source::Ui;
        run_tool(&mut ctx, "load_multisample", &args).map(|mut v| {
            let shown = v["path"].as_str().unwrap_or_default().to_string();
            let link = link_in_place(&mut ctx, data_dir, &shown);
            v.as_object_mut()
                .into_iter()
                .for_each(|o| o.extend(link.as_object().cloned().unwrap_or_default()));
            v
        })
    };
    let changed = s.session.revision() != before;
    (out, changed)
}

/// Links a SoundFont file in place in the soundbank library, unless it is linked already.
fn link_in_place(ctx: &mut Ctx, data_dir: &Path, shown: &str) -> Value {
    let lib = Library::home().unwrap_or_else(|| Library::open(data_dir));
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
        let path = p.to_str().unwrap();
        let sel = |preset: &str| listing(path, preset).unwrap()["selected"].clone();
        let v = listing(path, "").unwrap();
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
        assert!(listing(&p.with_extension("missing").to_string_lossy(), "").is_err());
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

    #[tokio::test]
    async fn a_dropped_soundfont_becomes_the_library_linked_once_and_undoes() {
        use crate::tests::{call, studio};
        let (app, dir) = studio("soundfont-library");
        let device = multisampler(&app).await;
        let bytes = sf2::tests_support::tiny_sf2();

        // The dropped file: stored in its drop's folder, loaded, linked in place.
        let (s, up) = upload(
            &app,
            "/api/soundfonts/upload?set=drop-1&name=SMSF_V3.sf2",
            bytes.clone(),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{up}");
        let (s, v) = call(
            &app,
            "POST",
            "/api/soundfonts/library",
            Some(json!({ "device": device, "path": up["path"] })),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        assert_eq!(v["format"], "sf2");
        assert_eq!(v["zones"], 2);
        assert_eq!(v["linked"], "new", "{v}");
        assert!(v["soundbank"]["id"].is_string(), "{v}");
        let path = v["path"].as_str().unwrap().to_string();
        assert!(
            path.starts_with(
                &dir.join("imports")
                    .join("drop-1")
                    .to_string_lossy()
                    .into_owned()
            ),
            "{path}"
        );
        let (_, p) = call(&app, "GET", "/api/project", None).await;
        assert_eq!(data_of(&p)["sf2"], path.as_str());

        // The preset dropdown lists the new file's presets (the path it uses).
        let (s, list) = call(
            &app,
            "GET",
            &format!("/api/soundfonts/presets?path={}&preset=", urlencode(&path)),
            None,
        )
        .await;
        assert_eq!(s, StatusCode::OK);
        assert_eq!(list["presets"][0]["name"], "Test", "{list}");

        // The same file dropped again (the UI names its drop folder by the file's content): one link.
        let (_, up2) = upload(
            &app,
            "/api/soundfonts/upload?set=drop-1&name=SMSF_V3.sf2",
            bytes.clone(),
        )
        .await;
        let (_, v) = call(
            &app,
            "POST",
            "/api/soundfonts/library",
            Some(json!({ "device": device, "path": up2["path"] })),
        )
        .await;
        assert_eq!(v["linked"], "existing", "{v}");
        let (_, sb) = call(&app, "GET", "/api/soundbanks", None).await;
        let linked = sb["soundbanks"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|b| b["linked_path"] == up2["path"])
            .count();
        assert_eq!(linked, 1, "{sb}");

        // A file that is not a SoundFont: an error, and the library stays.
        let (_, bad) = upload(
            &app,
            "/api/soundfonts/upload?set=drop-3&name=bad.sf2",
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
        let (_, p) = call(&app, "GET", "/api/project", None).await;
        assert_eq!(data_of(&p)["sf2"], path.as_str());

        // One undo restores the library before the drop.
        let (s, _) = call(&app, "POST", "/api/undo", None).await;
        assert_eq!(s, StatusCode::OK);
        let (_, p) = call(&app, "GET", "/api/project", None).await;
        assert!(data_of(&p).get("sf2").is_none(), "{}", data_of(&p));

        // A path as text (JSON): linked in place, no copy.
        let direct = dir.join("direct.sf2");
        std::fs::write(&direct, &bytes).unwrap();
        let body = json!({ "device": device, "path": direct.to_string_lossy() });
        let (s, v) = call(&app, "POST", "/api/soundfonts/library", Some(body)).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        assert_eq!(v["linked"], "new", "{v}");
        assert_eq!(v["path"], direct.to_string_lossy().as_ref());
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
