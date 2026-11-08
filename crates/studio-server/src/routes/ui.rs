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
    if api {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Some(rel) = safe_relative(path) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    // Missing assets are 404s; anything else is a client-side route, answered with index.html.
    let route = rel.as_os_str().is_empty() || rel.extension().is_none();
    if let Some(dir) = st.ui_dir.as_ref() {
        let mut file = dir.join(&rel);
        if rel.as_os_str().is_empty() || !file.is_file() {
            if !route {
                return StatusCode::NOT_FOUND.into_response();
            }
            file = dir.join("index.html");
        }
        return match tokio::fs::read(&file).await {
            Ok(bytes) => respond(&file, file.starts_with(dir.join("assets")), bytes),
            Err(_) => StatusCode::NOT_FOUND.into_response(),
        };
    }
    match embedded::file(&rel, route) {
        Some((file, bytes)) => respond(&file, file.starts_with("assets"), bytes.to_vec()),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

fn respond(file: &Path, fingerprinted: bool, bytes: Vec<u8>) -> Response {
    let cache = if fingerprinted {
        // Vite fingerprints assets: cache forever. index.html must always be fresh.
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    (
        [
            (header::CONTENT_TYPE, mime(file)),
            (header::CACHE_CONTROL, cache),
        ],
        bytes,
    )
        .into_response()
}

/// Whether this binary carries the UI (built with `--features embed-ui`), so it serves it with
/// no `ui/dist` on disk: one file to copy to a server, or to hand an agent.
pub fn embedded() -> bool {
    embedded::file(Path::new("index.html"), false).is_some()
}

#[cfg(feature = "embed-ui")]
mod embedded {
    use std::path::{Path, PathBuf};

    // Run `pnpm build` in ui/ before building with the feature: without ui/dist it does not compile.
    static UI: include_dir::Dir<'static> =
        include_dir::include_dir!("$CARGO_MANIFEST_DIR/../../ui/dist");

    /// The embedded file at `rel`, or index.html for a client-side route.
    pub fn file(rel: &Path, route: bool) -> Option<(PathBuf, &'static [u8])> {
        let hit = (!rel.as_os_str().is_empty())
            .then(|| UI.get_file(rel))
            .flatten();
        let f = match hit {
            Some(f) => f,
            None if route => UI.get_file("index.html")?,
            None => return None,
        };
        Some((f.path().to_path_buf(), f.contents()))
    }
}

#[cfg(not(feature = "embed-ui"))]
mod embedded {
    use std::path::{Path, PathBuf};

    pub fn file(_rel: &Path, _route: bool) -> Option<(PathBuf, &'static [u8])> {
        None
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

    #[cfg(not(feature = "embed-ui"))]
    #[test]
    fn without_the_feature_nothing_is_embedded() {
        assert!(!embedded());
    }

    #[cfg(feature = "embed-ui")]
    #[test]
    fn the_embedded_ui_answers_routes_with_index_and_misses_assets() {
        assert!(embedded());
        let (f, _) = embedded::file(Path::new("mixer/track-2"), true).unwrap();
        assert_eq!(f, Path::new("index.html"));
        assert!(embedded::file(Path::new("assets/missing.js"), false).is_none());
    }
}
