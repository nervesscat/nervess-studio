//! The demo songs, built into the studio so a first-time user can open one from File ▸ Open
//! without knowing where `demos/` is (or having it at all, in an installed copy):
//! - `GET /api/files/demos` → `[{id, name, style}]`
//! - `POST /api/files/demos/open {id}` → the file status. The demo opens unsaved and without a
//!   file, so Save asks where to put it and never writes over the demo.

use super::error;
use super::files::autosave_if_dirty;
use crate::state::AppState;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use std::path::Path;
use studio_core::{Actor, Source};

/// One demo song: its folder name under `demos/`, its style and its project file.
struct Demo {
    id: &'static str,
    style: &'static str,
    json: &'static str,
}

macro_rules! demo {
    ($id:literal, $style:literal) => {
        Demo {
            id: $id,
            style: $style,
            json: include_str!(concat!("../../../../demos/", $id, "/", $id, ".nervess")),
        }
    };
}

static DEMOS: &[Demo] = &[
    demo!("synthwave-neon-drive", "Synthwave, 100 bpm, A minor"),
    demo!("chiptune-pixel-quest", "Chiptune, 150 bpm, C major"),
    demo!(
        "funk-night-shift-boogie",
        "80s funk / boogie, 112 bpm, E dorian"
    ),
    demo!("lofi-rainy-window", "Lo-fi beat, 82 bpm, F major"),
    demo!("ambient-glass-horizon", "Ambient, 70 bpm, D lydian"),
    demo!("acid-warehouse-303", "Acid house, 124 bpm, A minor"),
];

/// A demo as the Open dialog lists it.
#[derive(Serialize)]
pub struct DemoEntry {
    pub id: &'static str,
    pub name: String,
    pub style: &'static str,
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/files/demos", get(get_demos))
        .route("/api/files/demos/open", post(post_open_demo))
}

fn project_of(d: &Demo) -> studio_files::Result<studio_core::Project> {
    studio_files::project::from_json(Path::new(d.id), d.json)
}

async fn get_demos() -> Json<Vec<DemoEntry>> {
    Json(
        DEMOS
            .iter()
            .filter_map(|d| {
                let name = project_of(d).ok()?.name;
                Some(DemoEntry {
                    id: d.id,
                    name,
                    style: d.style,
                })
            })
            .collect(),
    )
}

#[derive(Deserialize)]
struct OpenBody {
    id: String,
}

async fn post_open_demo(State(st): State<AppState>, Json(body): Json<OpenBody>) -> Response {
    let Some(demo) = DEMOS.iter().find(|d| d.id == body.id) else {
        return error(
            StatusCode::NOT_FOUND,
            format!("no demo song \"{}\"", body.id),
        );
    };
    let project = match tokio::task::spawn_blocking(move || project_of(demo)).await {
        Ok(Ok(p)) => p,
        Ok(Err(e)) => return error(StatusCode::INTERNAL_SERVER_ERROR, e),
        Err(e) => return error(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    let status = {
        let mut s = st.studio.lock().unwrap();
        autosave_if_dirty(&mut s);
        s.load(project, None, &Actor::human(), Source::Ui);
        s.file_json()
    };
    st.loaded();
    Json(status).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_demo_on_disk_is_built_in_and_opens() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../demos");
        let mut on_disk: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| dir.join(n).join(format!("{n}.nervess")).exists())
            .collect();
        on_disk.sort();
        let mut built_in: Vec<String> = DEMOS.iter().map(|d| d.id.to_string()).collect();
        built_in.sort();
        assert_eq!(built_in, on_disk, "add the new demo to DEMOS");
        for d in DEMOS {
            let p = project_of(d).unwrap_or_else(|e| panic!("{}: {e}", d.id));
            assert!(
                !p.tracks.is_empty() && !p.clips.is_empty(),
                "{} is empty",
                d.id
            );
        }
    }
}
