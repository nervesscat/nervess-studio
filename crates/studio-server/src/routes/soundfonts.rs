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
use axum::extract::Query;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::SystemTime;
use studio_synths::sf2::{self, PresetInfo};

/// How many parsed preset lists are kept.
const CACHE_SIZE: usize = 8;

type Key = (PathBuf, Option<SystemTime>);

static CACHE: Mutex<Vec<(Key, Arc<Vec<PresetInfo>>)>> = Mutex::new(Vec::new());

pub fn router() -> Router<AppState> {
    Router::new().route("/api/soundfonts/presets", get(presets))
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
