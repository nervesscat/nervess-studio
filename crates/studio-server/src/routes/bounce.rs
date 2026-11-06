//! Bounce to WAV: `POST /api/export/wav {path?, mix?, stems?, tracks?, from_beats?, to_beats?,
//! tail_seconds?, sample_rate?, bit_depth?: "16"|"24"|"32f", normalize_db?, master_fx?}` →
//! `{files: [{path, track, name, analysis}]}`. Without a path the mix goes to
//! `<data>/bounces/<project>.wav`; relative paths resolve in `<data>/projects`. Logged as `render`.

use super::error;
use crate::routes::files::resolve;
use crate::state::AppState;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;
use studio_core::{Actor, Source};
use studio_files::bounce::{self, BounceOptions};

pub fn router() -> Router<AppState> {
    Router::new().route("/api/export/wav", post(post_wav))
}

#[derive(Deserialize, Default)]
struct WavBody {
    path: Option<String>,
    #[serde(flatten)]
    opts: BounceOptions,
}

async fn post_wav(State(st): State<AppState>, body: Option<Json<WavBody>>) -> Response {
    let body = body.map(|Json(b)| b).unwrap_or_default();
    let (project, data_dir, sample_dir) = {
        let s = st.studio.lock().unwrap();
        (
            s.session.project().clone(),
            s.data_dir.clone(),
            s.sample_dir(),
        )
    };
    let path = match body
        .path
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty())
    {
        Some(p) => resolve(&data_dir, p),
        None => data_dir.join("bounces").join(format!(
            "{}.wav",
            studio_files::project::file_stem(&project.name)
        )),
    };
    let mut opts = body.opts;
    opts.sample_dir = Some(sample_dir);
    let detail = json!({
        "kind": "bounce",
        "path": path,
        "stems": opts.stems,
        "from_beats": opts.from_beats,
        "to_beats": opts.to_beats,
        "sample_rate": opts.sample_rate,
    });
    let done = tokio::task::spawn_blocking(move || bounce::bounce(&project, &path, &opts)).await;
    match done {
        Ok(Ok(files)) => {
            st.studio.lock().unwrap().session.note_event(
                &Actor::human(),
                Source::Ui,
                "render",
                detail,
            );
            Json(json!({ "files": files })).into_response()
        }
        Ok(Err(e @ studio_files::Error::Io { .. })) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
        Ok(Err(e)) => error(StatusCode::UNPROCESSABLE_ENTITY, e),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}
