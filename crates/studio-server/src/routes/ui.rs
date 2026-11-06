//! Serves the built UI (`ui/dist`) at `/`: files by path, `index.html` for anything else that
//! is not under `/api`, `/ws` or `/mcp` (client-side routes).

use crate::state::AppState;
use axum::extract::State;
use axum::http::{header, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use std::path::{Component, Path, PathBuf};

/// Where the built UI is: `--ui <dir>`, `NERVESS_UI_DIR`, `ui/dist` next to the working
/// directory, or the checkout this binary was built from.
pub fn find_ui_dir(arg: Option<PathBuf>) -> Option<PathBuf> {
    let candidates = arg
        .into_iter()
        .chain(std::env::var_os("NERVESS_UI_DIR").map(PathBuf::from))
        .chain([
            PathBuf::from("ui/dist"),
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/dist"),
        ]);
    candidates
        .into_iter()
        .find(|d| d.join("index.html").is_file())
}

pub async fn serve(State(st): State<AppState>, uri: Uri) -> Response {
    let path = uri.path();
    let api = ["/api", "/ws", "/mcp"]
        .iter()
        .any(|p| path == *p || path.starts_with(&format!("{p}/")));
    let Some(dir) = st.ui_dir.as_ref().filter(|_| !api) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Some(rel) = safe_relative(path) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let mut file = dir.join(&rel);
    if rel.as_os_str().is_empty() || !file.is_file() {
        // Missing assets are 404s; anything else is a client-side route.
        if rel.extension().is_some() {
            return StatusCode::NOT_FOUND.into_response();
        }
        file = dir.join("index.html");
    }
    match tokio::fs::read(&file).await {
        Ok(bytes) => {
            let cache = if file.starts_with(dir.join("assets")) {
                // Vite fingerprints assets: cache forever. index.html must always be fresh.
                "public, max-age=31536000, immutable"
            } else {
                "no-cache"
            };
            (
                [
                    (header::CONTENT_TYPE, mime(&file)),
                    (header::CACHE_CONTROL, cache),
                ],
                bytes,
            )
                .into_response()
        }
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

/// The request path as a relative path with no `..`, root or prefix parts.
fn safe_relative(path: &str) -> Option<PathBuf> {
    let decoded = percent_decode(path.trim_start_matches('/'))?;
    let p = PathBuf::from(decoded);
    p.components()
        .all(|c| matches!(c, Component::Normal(_)))
        .then_some(p)
}

fn percent_decode(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    let s = String::from_utf8(out).ok()?;
    (!s.contains('\\') && !s.contains('\0')).then_some(s)
}

fn mime(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "wasm" => "application/wasm",
        "wav" => "audio/wav",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_paths_that_leave_the_ui_dir() {
        assert_eq!(
            safe_relative("/assets/app.js"),
            Some(PathBuf::from("assets/app.js"))
        );
        assert_eq!(safe_relative("/"), Some(PathBuf::new()));
        assert_eq!(safe_relative("/../etc/passwd"), None);
        assert_eq!(safe_relative("/assets/%2e%2e/%2e%2e/secret"), None);
        assert_eq!(safe_relative("/a%5c..%5cb"), None);
    }
}
