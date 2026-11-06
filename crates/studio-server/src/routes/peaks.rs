//! Waveform overviews for audio clips: `GET /api/samples/peaks?path=<clip source>&per_second=<n>`
//! → `{path, seconds, sample_rate, channels, frames, frames_per_bucket, min, max}`: the lowest and
//! highest sample value in each bucket of `frames_per_bucket` frames (`per_second` buckets per
//! second, default 100, fewer for very long samples). A relative path resolves next to the
//! project's file, or inside `<data>/projects` while it has none. Peaks are kept in memory by
//! file and modification time, so a sample is decoded once.

use super::error;
use crate::routes::files::resolve;
use crate::state::AppState;
use axum::body::Bytes;
use axum::extract::{Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use serde::Deserialize;
use serde_json::json;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;
use studio_files::samples;

pub fn router() -> Router<AppState> {
    Router::new().route("/api/samples/peaks", get(get_peaks))
}

/// Default buckets per second: 10 ms each.
const PER_SECOND: u32 = 100;
/// Samples whose peaks are kept; the cache starts over beyond that.
const CACHE_ENTRIES: usize = 64;

#[derive(Deserialize)]
struct PeaksQuery {
    path: String,
    per_second: Option<u32>,
}

type Key = (PathBuf, u32);
/// Serialised replies by (file, buckets per second), with the file's mtime when computed.
fn cache() -> &'static Mutex<HashMap<Key, (SystemTime, Bytes)>> {
    static CACHE: OnceLock<Mutex<HashMap<Key, (SystemTime, Bytes)>>> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

/// A clip's source as a file: absolute as given, else next to the project's file if it has one,
/// else inside `<data>/projects`.
fn source_path(data_dir: &Path, project_file: Option<&Path>, source: &str) -> PathBuf {
    let p = Path::new(source.trim());
    match project_file.and_then(Path::parent) {
        Some(dir) if !p.is_absolute() => dir.join(p),
        _ => resolve(data_dir, source),
    }
}

async fn get_peaks(State(st): State<AppState>, Query(q): Query<PeaksQuery>) -> Response {
    if q.path.trim().is_empty() {
        return error(StatusCode::BAD_REQUEST, "path is required");
    }
    let per_second = q.per_second.unwrap_or(PER_SECOND).clamp(1, 1000);
    let path = {
        let s = st.studio.lock().unwrap();
        source_path(&s.data_dir, s.path.as_deref(), &q.path)
    };
    let mtime = match std::fs::metadata(&path).and_then(|m| m.modified()) {
        Ok(t) => t,
        Err(e) => return error(StatusCode::NOT_FOUND, format!("{}: {e}", path.display())),
    };
    let key = (path.clone(), per_second);
    let hit = cache()
        .lock()
        .unwrap()
        .get(&key)
        .filter(|(t, _)| *t == mtime)
        .map(|(_, body)| body.clone());
    let body = match hit {
        Some(body) => body,
        None => {
            let file = path.clone();
            let computed =
                tokio::task::spawn_blocking(move || samples::peaks(&file, per_second)).await;
            let peaks = match computed {
                Ok(Ok(p)) => p,
                Ok(Err(e @ studio_files::Error::Io { .. })) => {
                    return error(StatusCode::NOT_FOUND, e)
                }
                Ok(Err(e)) => return error(StatusCode::UNPROCESSABLE_ENTITY, e),
                Err(e) => return error(StatusCode::INTERNAL_SERVER_ERROR, e),
            };
            let mut v = json!(peaks);
            v["path"] = json!(path);
            let body = Bytes::from(v.to_string());
            let mut c = cache().lock().unwrap();
            if c.len() >= CACHE_ENTRIES {
                c.clear();
            }
            c.insert(key, (mtime, body.clone()));
            body
        }
    };
    ([(header::CONTENT_TYPE, "application/json")], body).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sources_resolve_next_to_the_project() {
        let data = Path::new("/data");
        assert_eq!(
            source_path(data, None, "/s/a.wav"),
            PathBuf::from("/s/a.wav")
        );
        assert_eq!(
            source_path(data, None, "a.wav"),
            PathBuf::from("/data/projects/a.wav")
        );
        assert_eq!(
            source_path(data, Some(Path::new("/songs/x.nervess")), "audio/a.wav"),
            PathBuf::from("/songs/audio/a.wav")
        );
    }
}
