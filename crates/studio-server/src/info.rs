//! `GET /api/server`: what this studio process is and how it was started (version, uptime,
//! where it listens, whether it needs a token, which config file and folders it uses), for a
//! settings or about panel and for agents checking what they talk to. Never the token itself.

use crate::Options;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize)]
pub struct ServerInfo {
    pub version: &'static str,
    /// Where it listens (with the real port when 0 was asked for).
    pub addr: SocketAddr,
    /// Whether requests need the auth token.
    pub auth: bool,
    pub allowed_origins: Vec<String>,
    pub max_body_mb: u64,
    pub config_file: Option<PathBuf>,
    pub data_dir: PathBuf,
    pub log_dir: PathBuf,
    pub log_level: String,
    pub plugin_paths: Vec<PathBuf>,
    /// Seconds between autosaves; 0 is off.
    pub autosave_secs: u64,
    /// Unix seconds when it started.
    pub started_at: u64,
    pub pid: u32,
    pub os: &'static str,
    pub arch: &'static str,
    #[serde(skip)]
    started: Instant,
}

impl ServerInfo {
    pub fn new(o: &Options, addr: SocketAddr) -> Self {
        Self {
            version: env!("CARGO_PKG_VERSION"),
            addr,
            auth: o.auth_token.is_some(),
            allowed_origins: o.allowed_origins.clone(),
            max_body_mb: o.max_body_mb,
            config_file: o.config_file.clone(),
            data_dir: o.data.clone(),
            log_dir: o.log_dir(),
            log_level: o.log_level.clone(),
            plugin_paths: o.plugin_paths.clone(),
            autosave_secs: o.autosave_secs,
            started_at: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_secs()),
            pid: std::process::id(),
            os: std::env::consts::OS,
            arch: std::env::consts::ARCH,
            started: Instant::now(),
        }
    }

    /// The info plus `uptime_secs`.
    pub fn json(&self) -> Value {
        let mut v = serde_json::to_value(self).unwrap_or(Value::Null);
        v["uptime_secs"] = json!(self.started.elapsed().as_secs());
        v
    }
}

pub fn router(info: ServerInfo) -> Router {
    Router::new()
        .route("/api/server", get(get_server))
        .route(crate::security::HEALTH_PATH, get(get_health))
        .route("/api/server/log-level", post(post_log_level))
        .with_state(Arc::new(info))
}

#[derive(Deserialize)]
struct LevelBody {
    level: String,
}

/// `{level}` → `{level}`: the server log's level from now on (until the next start).
async fn post_log_level(Json(b): Json<LevelBody>) -> Response {
    match crate::logging::set_level(&b.level) {
        Ok(()) => Json(json!({ "level": crate::logging::level() })).into_response(),
        Err(e) if e.starts_with('"') => crate::routes::error(StatusCode::BAD_REQUEST, e),
        Err(e) => crate::routes::error(StatusCode::CONFLICT, e),
    }
}

/// `{ok, version, uptime_secs}`: the studio is up and answering. No token needed, so it says
/// nothing else.
async fn get_health(State(info): State<Arc<ServerInfo>>) -> Json<Value> {
    Json(json!({
        "ok": true,
        "version": info.version,
        "uptime_secs": info.started.elapsed().as_secs(),
    }))
}

async fn get_server(State(info): State<Arc<ServerInfo>>) -> Json<Value> {
    let mut v = info.json();
    let now = crate::logging::level();
    if !now.is_empty() {
        v["log_level"] = json!(now);
    }
    Json(v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::{to_bytes, Body};
    use axum::http::Request;
    use tower::ServiceExt;

    #[tokio::test]
    async fn says_what_it_is_but_never_the_token() {
        let o = Options {
            auth_token: Some("s3cret".into()),
            autosave_secs: 30,
            ..Options::default()
        };
        let app = router(ServerInfo::new(&o, "127.0.0.1:7340".parse().unwrap()));
        let req = Request::get("/api/server").body(Body::empty()).unwrap();
        let resp = app.oneshot(req).await.unwrap();
        assert_eq!(resp.status(), 200);
        let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let text = String::from_utf8_lossy(&bytes);
        assert!(!text.contains("s3cret"), "{text}");
        let v: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(v["version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(v["addr"], "127.0.0.1:7340");
        assert_eq!(v["auth"], true);
        assert_eq!(v["autosave_secs"], 30);
        assert!(v["uptime_secs"].is_u64());
        assert!(v["log_dir"].as_str().unwrap().ends_with("logs"));
    }
}
