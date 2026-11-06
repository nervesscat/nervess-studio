//! What the UI's status bar shows that no other route says:
//! - `GET /api/status/disk` → `{path, free_bytes, total_bytes}`: room left on the drive that
//!   holds the projects folder (where saves, autosaves and recordings land). The byte counts are
//!   `null` where the platform does not say (or the folder is not there yet).

use crate::state::AppState;
use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub fn router() -> Router<AppState> {
    Router::new().route("/api/status/disk", get(get_disk))
}

async fn get_disk(State(st): State<AppState>) -> Json<Value> {
    let dir = st.studio.lock().unwrap().sample_dir();
    let (path, space) = tokio::task::spawn_blocking(move || {
        // An absolute path for the tooltip, when the folder exists.
        let path = std::fs::canonicalize(&dir).unwrap_or(dir);
        let space = disk_space(&nearest_existing(&path));
        (path, space)
    })
    .await
    .unwrap_or_default();
    Json(json!({
        "path": path,
        "free_bytes": space.map(|s| s.0),
        "total_bytes": space.map(|s| s.1),
    }))
}

/// The folder itself, else its closest ancestor that exists (a new data dir has no
/// `projects` yet, but the drive it will be on does).
fn nearest_existing(dir: &Path) -> PathBuf {
    dir.ancestors()
        .find(|d| d.exists())
        .unwrap_or(dir)
        .to_path_buf()
}

/// (free bytes for this user, total bytes) of the filesystem holding `dir`.
#[cfg(unix)]
fn disk_space(dir: &Path) -> Option<(u64, u64)> {
    let s = rustix::fs::statvfs(dir).ok()?;
    let unit = if s.f_frsize > 0 {
        s.f_frsize
    } else {
        s.f_bsize
    };
    Some((
        s.f_bavail.saturating_mul(unit),
        s.f_blocks.saturating_mul(unit),
    ))
}

#[cfg(not(unix))]
fn disk_space(_dir: &Path) -> Option<(u64, u64)> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_folder_reads_its_drive() {
        let tmp = std::env::temp_dir();
        assert_eq!(nearest_existing(&tmp.join("no/such/dir")), tmp);
    }

    #[cfg(unix)]
    #[test]
    fn the_temp_drive_has_a_size() {
        let (free, total) = disk_space(&std::env::temp_dir()).expect("statvfs");
        assert!(total > 0 && free <= total);
    }
}
