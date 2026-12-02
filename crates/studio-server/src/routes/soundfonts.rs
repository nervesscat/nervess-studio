//! The presets of a SoundFont, for the device rack's `sf2_preset` dropdown.
//!
//! - `GET /api/soundfonts/presets?path=<sf2 value>&preset=<sf2_preset value>` →
//!   `{presets: [{index, name, bank, program}], selected}`. `path` is the multisampler's `sf2`
//!   data (a plain path or `soundbank:<id>/<file>`); `selected` is the index the loader would
//!   pick for `preset` (0 for an empty `preset`), or null when it names no preset in the file.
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
            "/api/soundfonts/library",
            post(post_library).layer(DefaultBodyLimit::max(MAX_UPLOAD)),
        )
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
    device: Option<String>,
    name: Option<String>,
}

async fn post_library(
    State(st): State<AppState>,
    Query(q): Query<Upload>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let is_json = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("application/json"));
    let data_dir = st.studio.lock().unwrap().data_dir.clone();
    let (args, stored) = if is_json {
        match serde_json::from_slice::<Value>(&body) {
            Ok(v) if v.is_object() => (v, None),
            Ok(_) => {
                return error(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "the body must be a JSON object",
                )
            }
            Err(e) => return error(StatusCode::BAD_REQUEST, e),
        }
    } else {
        let Some(device) = q.device.as_deref() else {
            return error(StatusCode::UNPROCESSABLE_ENTITY, "no `device` in the query");
        };
        // A numeric device id is a number, anything else a track name.
        let device = device
            .trim()
            .parse::<u64>()
            .map_or_else(|_| json!(device), |n| json!(n));
        let stored = match store_upload(&data_dir, q.name.as_deref().unwrap_or(""), &body) {
            Ok(p) => p,
            Err(e) => return error(StatusCode::UNPROCESSABLE_ENTITY, e),
        };
        (
            json!({ "device": device, "path": stored.to_string_lossy() }),
            Some(stored),
        )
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
                Err(e) => {
                    if let Some(p) = stored {
                        let _ = std::fs::remove_file(p);
                    }
                    error(StatusCode::UNPROCESSABLE_ENTITY, e)
                }
            }
        }
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

/// Keeps an uploaded file under `<data>/imports`, named by its content so the same file always
/// lands on the same path (and so is linked once).
fn store_upload(data_dir: &Path, name: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    let file = Path::new(name.trim())
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.is_empty())
        .ok_or("the upload needs a `name` (the file's name)")?;
    let dir = data_dir.join("imports");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(format!("{:016x}-{file}", fnv1a(bytes)));
    if !path.is_file() {
        std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    }
    Ok(path)
}

/// FNV-1a over the bytes: a stable content name for an upload.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325, |h, b| {
        (h ^ *b as u64).wrapping_mul(0x100000001b3)
    })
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

    /// A raw upload (the body is the file) to the library route, as the UI sends a dropped file.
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

    fn data_of(project: &Value) -> Value {
        project["tracks"][0]["instrument"]["data"].clone()
    }

    #[tokio::test]
    async fn a_dropped_soundfont_becomes_the_library_linked_once_and_undoes() {
        use crate::tests::{call, studio};
        let (app, dir) = studio("soundfont-library");
        let add = json!({ "commands": [
            { "type": "add_track", "name": "Lib", "kind": "instrument", "color": null, "index": null },
        ] });
        let (_, out) = call(&app, "POST", "/api/commands", Some(add)).await;
        let track = out["outcomes"][0]["created"][0].as_u64().unwrap();
        let set = json!({ "commands": [
            { "type": "set_instrument", "track": track, "kind": "synth.multisampler", "name": null },
        ] });
        let (_, out) = call(&app, "POST", "/api/commands", Some(set)).await;
        let device = out["outcomes"][0]["created"][0].as_u64().unwrap();
        let bytes = sf2::tests_support::tiny_sf2();

        // The dropped file: stored in imports, loaded, linked in place.
        let uri = format!("/api/soundfonts/library?device={device}&name=SMSF_V3.sf2");
        let (s, v) = upload(&app, &uri, bytes.clone()).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        assert_eq!(v["format"], "sf2");
        assert_eq!(v["zones"], 2);
        assert_eq!(v["linked"], "new", "{v}");
        assert!(v["soundbank"]["id"].is_string(), "{v}");
        let path = v["path"].as_str().unwrap().to_string();
        assert!(
            path.starts_with(&dir.join("imports").to_string_lossy().into_owned()),
            "{path}"
        );
        let (_, p) = call(&app, "GET", "/api/project", None).await;
        assert_eq!(data_of(&p)["sf2"], path.as_str());
        assert!(
            data_of(&p)["sf2_preset"].is_null(),
            "the default preset is not stored"
        );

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

        // The same file again: still one link, and the library is replaced, not stacked.
        let (_, v) = upload(&app, &uri, bytes.clone()).await;
        assert_eq!(v["linked"], "existing", "{v}");
        let (_, sb) = call(&app, "GET", "/api/soundbanks", None).await;
        let linked = sb["soundbanks"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|b| b["linked_path"] == path.as_str())
            .count();
        assert_eq!(linked, 1, "{sb}");

        // A file that is not a SoundFont: an error, and the library stays.
        let (s, v) = upload(
            &app,
            &format!("/api/soundfonts/library?device={device}&name=bad.sf2"),
            b"not a soundfont".to_vec(),
        )
        .await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
        let (_, p) = call(&app, "GET", "/api/project", None).await;
        assert_eq!(data_of(&p)["sf2"], path.as_str());
        let stored = std::fs::read_dir(dir.join("imports")).unwrap().count();
        assert_eq!(
            stored, 1,
            "one copy of the file; the rejected upload is not kept"
        );

        // One undo restores the library before the drop.
        let (s, _) = call(&app, "POST", "/api/undo", None).await;
        assert_eq!(s, StatusCode::OK);
        let (_, p) = call(&app, "GET", "/api/project", None).await;
        assert!(data_of(&p).get("sf2").is_none(), "{}", data_of(&p));

        // A path as text (JSON) on the same device: the file is linked in place, no copy.
        let direct = dir.join("direct.sf2");
        std::fs::write(&direct, &bytes).unwrap();
        let body = json!({ "device": device, "path": direct.to_string_lossy() });
        let (s, v) = call(&app, "POST", "/api/soundfonts/library", Some(body)).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        assert_eq!(v["linked"], "new", "{v}");
        assert_eq!(v["path"], direct.to_string_lossy().as_ref());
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
