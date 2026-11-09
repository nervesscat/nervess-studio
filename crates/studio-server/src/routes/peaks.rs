//! Waveform overviews for audio clips: `GET /api/samples/peaks?path=<clip source>&per_second=<n>`
//! → `{path, seconds, sample_rate, channels, frames, frames_per_bucket, min, max}`: the lowest and
//! highest sample value in each bucket of `frames_per_bucket` frames (`per_second` buckets per
//! second, default 100, fewer for very long samples). A relative path resolves next to the
//! project's file, or inside `<data>/projects` while it has none. Peaks are kept in memory by
//! file and modification time, so a sample is decoded once: asking for one of the UI's zoom
//! levels ([`LEVELS`]) computes all of them from that one read.
//!
//! `&format=bin` answers the same peaks as compact bytes (`application/octet-stream`, see
//! `studio_files::samples::Peaks::to_bytes`): an eighth of the JSON, read without parsing.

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
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;
use studio_files::samples;

pub fn router() -> Router<AppState> {
    Router::new().route("/api/samples/peaks", get(get_peaks))
}

/// Default buckets per second: 10 ms each.
const PER_SECOND: u32 = 100;
/// Peak resolutions kept (and what the cache holds); the cache starts over beyond that.
const CACHE_ENTRIES: usize = 128;
/// The resolutions the UI zooms between (ui/src/panels/Playlist/waveform.ts `PEAK_LEVELS`):
/// any of them is computed with the others, from one read of the file.
pub const LEVELS: [u32; 2] = [100, 1000];

#[derive(Deserialize)]
struct PeaksQuery {
    path: String,
    per_second: Option<u32>,
    /// `bin` for [`samples::Peaks::to_bytes`]; JSON otherwise.
    format: Option<String>,
}

type Key = (PathBuf, u32);
/// Peaks by (file, buckets per second), with the file's mtime when computed.
fn cache() -> &'static Mutex<HashMap<Key, (SystemTime, Arc<samples::Peaks>)>> {
    static CACHE: OnceLock<Mutex<HashMap<Key, (SystemTime, Arc<samples::Peaks>)>>> =
        OnceLock::new();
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
        .map(|(_, p)| p.clone());
    let peaks = match hit {
        Some(p) => p,
        None => {
            // One of the UI's levels: all of them from this one read.
            let levels: Vec<u32> = if LEVELS.contains(&per_second) {
                LEVELS.to_vec()
            } else {
                vec![per_second]
            };
            let file = path.clone();
            let wanted = levels.clone();
            let computed =
                tokio::task::spawn_blocking(move || samples::peak_levels(&file, &wanted)).await;
            let all = match computed {
                Ok(Ok(p)) => p,
                Ok(Err(e @ studio_files::Error::Io { .. })) => {
                    return error(StatusCode::NOT_FOUND, e)
                }
                Ok(Err(e)) => return error(StatusCode::UNPROCESSABLE_ENTITY, e),
                Err(e) => return error(StatusCode::INTERNAL_SERVER_ERROR, e),
            };
            let mut c = cache().lock().unwrap();
            if c.len() + levels.len() > CACHE_ENTRIES {
                c.clear();
            }
            let mut asked = None;
            for (level, p) in levels.into_iter().zip(all) {
                let p = Arc::new(p);
                if level == per_second {
                    asked = Some(p.clone());
                }
                c.insert((path.clone(), level), (mtime, p));
            }
            match asked {
                Some(p) => p,
                None => return error(StatusCode::INTERNAL_SERVER_ERROR, "peaks went missing"),
            }
        }
    };
    if q.format.as_deref() == Some("bin") {
        return (
            [(header::CONTENT_TYPE, "application/octet-stream")],
            Bytes::from(peaks.to_bytes()),
        )
            .into_response();
    }
    let mut v = json!(*peaks);
    v["path"] = json!(path);
    (
        [(header::CONTENT_TYPE, "application/json")],
        Bytes::from(v.to_string()),
    )
        .into_response()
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
