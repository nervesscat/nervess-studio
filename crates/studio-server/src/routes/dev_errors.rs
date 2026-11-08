//! The dev error log over HTTP, for developers and agents (the UI never shows it).
//!
//! - `GET /api/dev/errors?since=&level=&source=&limit=&group=` → `{errors}` (records, oldest
//!   first, the newest `limit`, default 200), or with `group=true` → `{groups}` (by
//!   fingerprint, most recent first).
//! - `POST /api/dev/errors {message, level?, stack?, context?}`: an error the UI caught (window
//!   errors, unhandled rejections, the React error boundary). Recorded as `source: ui`; at most
//!   [`PER_MINUTE`] a minute, so a loop in the page cannot fill the log → `{recorded}`, or 429.
//! - `POST /api/dev/errors/clear` → `{removed}`: deletes the log and its rotated files.

use super::error;
use crate::state::AppState;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use studio_errors::query::{self, Filter};
use studio_errors::{Level, Record, Source};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/dev/errors", get(list).post(post_ui_error))
        .route("/api/dev/errors/clear", post(clear))
}

/// Browser reports admitted per minute.
pub const PER_MINUTE: u32 = 60;
/// Longest message and stack kept, in bytes.
const MAX_TEXT: usize = 8 * 1024;

#[derive(Deserialize)]
struct UiError {
    message: String,
    level: Option<String>,
    stack: Option<String>,
    context: Option<Value>,
}

async fn post_ui_error(State(_st): State<AppState>, Json(body): Json<UiError>) -> Response {
    let message = body.message.trim();
    if message.is_empty() {
        return error(StatusCode::BAD_REQUEST, "message: what went wrong");
    }
    if !admit(Instant::now()) {
        return error(StatusCode::TOO_MANY_REQUESTS, "too many reports; slow down");
    }
    let level = match body.level.as_deref() {
        Some("warn") => Level::Warn,
        _ => Level::Error,
    };
    let mut rec = Record::new(level, Source::Ui, cut(message));
    if let Some(stack) = body.stack.as_deref() {
        rec = rec.with("stack", cut(stack));
    }
    if let Some(context) = body.context {
        rec = rec.with("context", context);
    }
    studio_errors::report(rec);
    (StatusCode::ACCEPTED, Json(json!({ "recorded": true }))).into_response()
}

fn cut(text: &str) -> String {
    if text.len() <= MAX_TEXT {
        return text.to_string();
    }
    let mut end = MAX_TEXT;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &text[..end])
}

/// The browser-report window: a count since the window started, reset each minute.
static WINDOW: Mutex<Option<(Instant, u32)>> = Mutex::new(None);

/// Whether one more browser report fits in this minute.
fn admit(now: Instant) -> bool {
    let mut w = WINDOW.lock().unwrap_or_else(|e| e.into_inner());
    let (start, n) = w.get_or_insert((now, 0));
    if now.duration_since(*start) >= Duration::from_secs(60) {
        *start = now;
        *n = 0;
    }
    if *n < PER_MINUTE {
        *n += 1;
        true
    } else {
        false
    }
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
    fn browser_reports_are_limited_per_minute() {
        let t = Instant::now();
        for _ in 0..PER_MINUTE {
            assert!(admit(t));
        }
        assert!(!admit(t));
        assert!(admit(t + Duration::from_secs(61)));
    }

    #[test]
    fn long_text_is_cut_on_a_character_boundary() {
        let s = "é".repeat(MAX_TEXT);
        let cut = cut(&s);
        assert!(cut.ends_with('…') && cut.len() <= MAX_TEXT + 3);
    }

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
