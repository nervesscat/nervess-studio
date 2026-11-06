//! The start page under `/api/start`:
//! - `GET` → `{recent}`: the recent projects, `[{path, name, at, summary}]` (`summary`:
//!   `{name, tempo_bpm, time_signature, tracks, clips, length_beats, duration_secs, thumbnail}`,
//!   null when the file cannot be read).
//!
//! Templates (`/api/templates`) and the demo songs (`/api/files/demos`) have their own routes.

use crate::state::AppState;
use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Value};
use studio_files::{project as files, summary};

pub fn router() -> Router<AppState> {
    Router::new().route("/api/start", get(get_start))
}

/// The recent projects with what each holds.
pub fn start_json(data_dir: &std::path::Path) -> Value {
    let recent: Vec<Value> = files::recent(data_dir)
        .into_iter()
        .map(|f| {
            json!({
                "summary": summary::summarize_file(&f.path),
                "path": f.path,
                "name": f.name,
                "at": f.at,
            })
        })
        .collect();
    json!({ "recent": recent })
}

async fn get_start(State(st): State<AppState>) -> Json<Value> {
    let dir = st.studio.lock().unwrap().data_dir.clone();
    let v = tokio::task::spawn_blocking(move || start_json(&dir))
        .await
        .unwrap_or_else(|_| json!({ "recent": [] }));
    Json(v)
}
