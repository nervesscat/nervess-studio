//! The dev error log over HTTP, for developers and agents (the UI never shows it).
//!
//! - `GET /api/dev/errors?since=&level=&source=&limit=&group=` → `{errors}` (records, oldest
//!   first, the newest `limit`, default 200), or with `group=true` → `{groups}` (by
//!   fingerprint, most recent first).
//! - `POST /api/dev/errors/clear` → `{removed}`: deletes the log and its rotated files.

use super::error;
use crate::state::AppState;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;
use studio_errors::query::{self, Filter};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/dev/errors", get(list))
        .route("/api/dev/errors/clear", post(clear))
}

fn log_path(st: &AppState) -> std::path::PathBuf {
    query::default_path(&st.studio.lock().unwrap().data_dir)
}

/// The most records one call returns.
pub const MAX_LIMIT: usize = 1000;

#[derive(Deserialize)]
struct ListParams {
    since: Option<u64>,
    level: Option<String>,
    source: Option<String>,
    limit: Option<usize>,
    #[serde(default)]
    group: bool,
}

async fn list(State(st): State<AppState>, Query(p): Query<ListParams>) -> Response {
    let filter = match filter_from(&p) {
        Ok(f) => f,
        Err(e) => return error(StatusCode::BAD_REQUEST, e),
    };
    match query::query(&log_path(&st), &filter) {
        Ok(records) if p.group => Json(json!({ "groups": query::group(&records) })).into_response(),
        Ok(records) => Json(json!({ "errors": records })).into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

fn filter_from(p: &ListParams) -> Result<Filter, String> {
    Ok(Filter {
        since_ms: p.since,
        level: p.level.as_deref().map(query::parse_level).transpose()?,
        source: p.source.as_deref().map(query::parse_source).transpose()?,
        limit: Some(p.limit.unwrap_or(200).clamp(1, MAX_LIMIT)),
    })
}

async fn clear(State(st): State<AppState>) -> Response {
    match query::clear(&log_path(&st)) {
        Ok(removed) => Json(json!({ "removed": removed })).into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_parameters_parse_and_reject_unknown_values() {
        let p = ListParams {
            since: Some(5),
            level: Some("error".into()),
            source: Some("audio-thread".into()),
            limit: Some(5000),
            group: false,
        };
        let f = filter_from(&p).unwrap();
        assert_eq!(f.limit, Some(MAX_LIMIT));
        assert_eq!(f.level, Some(studio_errors::Level::Error));
        assert_eq!(f.source, Some(studio_errors::Source::AudioThread));
        let bad = ListParams {
            level: Some("loud".into()),
            ..p
        };
        assert!(filter_from(&bad).unwrap_err().contains("loud"));
    }
}
