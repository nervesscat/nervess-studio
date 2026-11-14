//! Every failure answers `{error}`: the routes do so themselves ([`super::error`]); this layer
//! turns what they do not write into the same shape:
//! - axum's own rejections (a body that is not JSON or misses a field, a bad query, a body over
//!   the size limit, a method the route does not take), which are plain text;
//! - an `/api` path no route serves (otherwise an empty 404);
//! - a handler that panics: a 500 naming the request, instead of a dropped connection.

use super::error;
use axum::body::{to_bytes, Body};
use axum::extract::Request;
use axum::http::{header, StatusCode};
use axum::middleware::Next;
use axum::response::Response;
use futures_util::FutureExt;
use std::panic::AssertUnwindSafe;

/// How much of a plain-text rejection is kept as the error message.
const MESSAGE_BYTES: usize = 4096;

pub async fn json_errors(req: Request, next: Next) -> Response {
    let what = format!("{} {}", req.method(), req.uri().path());
    let api = req.uri().path().starts_with("/api");
    let resp = match AssertUnwindSafe(next.run(req)).catch_unwind().await {
        Ok(r) => r,
        Err(panic) => {
            let why = panic
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| panic.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "unknown".into());
            tracing::error!("{what} panicked: {why}");
            return error(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("internal error in {what}: {why}"),
            );
        }
    };
    let status = resp.status();
    if !(status.is_client_error() || status.is_server_error()) || is_json(&resp) {
        return resp;
    }
    // The UI's own 404s (a missing asset) stay as they are; the API always answers JSON.
    if !api && status == StatusCode::NOT_FOUND {
        return resp;
    }
    let (parts, body) = resp.into_parts();
    let text = to_bytes(body, MESSAGE_BYTES)
        .await
        .map(|b| String::from_utf8_lossy(&b).trim().to_string())
        .unwrap_or_default();
    let message = if !text.is_empty() {
        text
    } else if status == StatusCode::NOT_FOUND {
        format!("no such route: {what}")
    } else if status == StatusCode::METHOD_NOT_ALLOWED {
        format!("{what}: method not allowed")
    } else {
        format!(
            "{what}: {}",
            status.canonical_reason().unwrap_or("request failed")
        )
    };
    let mut out = error(status, message);
    // Keep what the client may need (Allow on a 405), but not the old body's type and length.
    for (name, value) in parts.headers.iter() {
        if name != header::CONTENT_TYPE && name != header::CONTENT_LENGTH {
            out.headers_mut().insert(name.clone(), value.clone());
        }
    }
    out
}

fn is_json(resp: &Response<Body>) -> bool {
    resp.headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("application/json"))
}

#[cfg(test)]
mod tests {
    use axum::body::{to_bytes, Body};
    use axum::http::{Request, StatusCode};
    use axum::routing::get;
    use axum::Router;
    use serde_json::Value;
    use tower::ServiceExt;

    #[tokio::test]
    async fn a_panic_in_a_route_is_recorded_in_the_dev_error_log_with_its_action_seq() {
        let dir = std::env::temp_dir().join(format!("route-errlog-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("errors.jsonl");
        studio_errors::open(&path).unwrap();
        studio_errors::install_panic_hook();
        let app = axum::Router::new()
            .route(
                "/api/route-boom",
                axum::routing::get(|| async {
                    // The action sequence is process-wide: noted as late as possible, since the
                    // other tests of this binary write their own actions meanwhile.
                    studio_errors::note_action(55);
                    panic!("route kaboom");
                    #[allow(unreachable_code)]
                    ""
                }),
            )
            .layer(axum::middleware::from_fn(super::json_errors));
        let r = app
            .oneshot(Request::get("/api/route-boom").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::INTERNAL_SERVER_ERROR);
        let recs = studio_errors::file::read_all(&path).unwrap();
        let rec = recs
            .iter()
            .find(|r| r.message == "route kaboom")
            .expect("a panic record for the route");
        assert_eq!(rec.level, studio_errors::Level::Panic);
        assert_eq!(rec.action_seq, Some(55));
        studio_errors::close();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_panicking_handler_answers_a_500_and_the_server_goes_on() {
        let app = Router::new()
            .route(
                "/api/boom",
                get(|| async {
                    panic!("kaboom");
                    #[allow(unreachable_code)]
                    ""
                }),
            )
            .route("/api/fine", get(|| async { "fine" }))
            .layer(axum::middleware::from_fn(super::json_errors));
        let get = |uri: &'static str| {
            let app = app.clone();
            async move {
                let r = app
                    .oneshot(Request::get(uri).body(Body::empty()).unwrap())
                    .await
                    .unwrap();
                let status = r.status();
                (status, to_bytes(r.into_body(), usize::MAX).await.unwrap())
            }
        };
        let (s, body) = get("/api/boom").await;
        assert_eq!(s, StatusCode::INTERNAL_SERVER_ERROR);
        let v: Value = serde_json::from_slice(&body).unwrap();
        let e = v["error"].as_str().unwrap();
        assert!(e.contains("GET /api/boom") && e.contains("kaboom"), "{e}");
        assert_eq!(get("/api/fine").await, (StatusCode::OK, "fine".into()));
    }
}
