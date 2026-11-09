//! The studio's own log (not the action log): what the server did and what went wrong, with
//! levels, via `tracing`.
//!
//! - stderr: one human line per event, as before;
//! - a file: one JSON object per event in `<log dir>/studio.<date>.log`, rotated daily and
//!   keeping the last [`KEEP_FILES`] days (`log.keep_days`, `--log-keep-days`). The log dir is `log.dir` in the config file or
//!   `--log-dir`, by default `logs` in the data dir.
//!
//! The level is `log.level` / `--log-level` (`error`, `warn`, `info`, `debug`, `trace`; `info`
//! by default) for the studio's crates, `warn` for dependencies; `RUST_LOG`, when set, replaces
//! the whole filter. At `debug` every HTTP request is logged with its status and duration.

use axum::extract::Request;
use axum::middleware::Next;
use axum::response::Response;
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock};
use std::time::Instant;
use tracing_appender::non_blocking::WorkerGuard;
use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::layer::{Layered, SubscriberExt};
use tracing_subscriber::reload;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{EnvFilter, Layer, Registry};

/// Daily files kept in the log dir by default.
pub const KEEP_FILES: usize = 14;

/// The crates whose events the level applies to; everything else logs warnings and errors.
const OWN_CRATES: &[&str] = &[
    "nervess_studio",
    "studio_server",
    "studio_engine",
    "studio_host",
    "studio_mcp",
    "studio_files",
    "studio_log",
    "studio_core",
];

/// Keeps the file writer flushing; drop it last (at exit) so nothing logged is lost.
#[must_use = "logging to the file stops when the guard is dropped"]
pub struct LogGuard {
    _file: Option<WorkerGuard>,
}

/// Whether `level` is one the filter understands.
pub fn valid_level(level: &str) -> bool {
    matches!(
        level.to_ascii_lowercase().as_str(),
        "error" | "warn" | "info" | "debug" | "trace" | "off"
    )
}

/// The filter: `RUST_LOG` when set, else `level` for the studio's crates and `warn` for the rest.
pub fn filter(level: &str) -> EnvFilter {
    if let Ok(f) = EnvFilter::try_from_default_env() {
        return f;
    }
    let level = if valid_level(level) { level } else { "info" };
    let mut spec = String::from("warn");
    for c in OWN_CRATES {
        spec.push_str(&format!(",{c}={level}"));
    }
    EnvFilter::new(spec)
}

/// The rotating JSON file layer writing into `dir`, and the guard that flushes it.
pub fn file_layer<S>(dir: &Path) -> anyhow::Result<(impl Layer<S>, WorkerGuard)>
where
    S: tracing::Subscriber + for<'a> tracing_subscriber::registry::LookupSpan<'a>,
{
    file_layer_keeping(dir, KEEP_FILES)
}

/// As [`file_layer`], keeping the last `keep` daily files (at least one).
pub fn file_layer_keeping<S>(
    dir: &Path,
    keep: usize,
) -> anyhow::Result<(impl Layer<S>, WorkerGuard)>
where
    S: tracing::Subscriber + for<'a> tracing_subscriber::registry::LookupSpan<'a>,
{
    std::fs::create_dir_all(dir)?;
    let appender = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix("studio")
        .filename_suffix("log")
        .max_log_files(keep.max(1))
        .build(dir)?;
    let (writer, guard) = tracing_appender::non_blocking(appender);
    let layer = tracing_subscriber::fmt::layer()
        .json()
        .with_ansi(false)
        .with_current_span(true)
        .with_writer(writer);
    Ok((layer, guard))
}

/// Starts logging to stderr and to the rotating file in `dir` (stderr only when the file cannot
/// be opened). A second call (tests, an embedding app with its own subscriber) changes nothing.
pub fn init(level: &str, dir: Option<&Path>) -> LogGuard {
    init_keeping(level, dir, KEEP_FILES)
}

/// As [`init`], keeping the last `keep` daily log files.
pub fn init_keeping(level: &str, dir: Option<&Path>, keep: usize) -> LogGuard {
    let stderr = tracing_subscriber::fmt::layer()
        .with_writer(std::io::stderr)
        .with_target(false)
        .with_ansi(std::io::IsTerminal::is_terminal(&std::io::stderr()))
        .compact();
    let (filter, handle) = reload::Layer::new(filter(level));
    let (file, guard, error) = match dir.map(|d| file_layer_keeping::<Base>(d, keep)) {
        Some(Ok((l, g))) => (Some(l), Some(g), None),
        Some(Err(e)) => (None, None, Some(e)),
        None => (None, None, None),
    };
    // The filter goes first (it can be swapped while running), then the file layer, built for
    // the registry with the filter.
    let installed = Registry::default()
        .with(filter)
        .with(file)
        .with(stderr)
        .with(studio_errors::ErrorLayer)
        .try_init()
        .is_ok();
    if installed {
        let _ = RELOAD.set(handle);
        *LEVEL.write().unwrap_or_else(|e| e.into_inner()) = level.to_ascii_lowercase();
        if let Some(dir) = dir {
            // The dev error log (`errors.jsonl`) and the panic records it gets, next to the
            // studio's own log.
            if let Err(e) = studio_errors::open(&dir.join("errors.jsonl")) {
                tracing::warn!("error log in {}: {e}", dir.display());
            }
            studio_errors::install_panic_hook();
            studio_errors::spawn_drainer();
        }
    }
    if let (true, Some(e), Some(dir)) = (installed, error, dir) {
        tracing::warn!("log file in {}: {e}; logging to stderr only", dir.display());
    }
    LogGuard { _file: guard }
}

type Base = Layered<reload::Layer<EnvFilter, Registry>, Registry>;

static RELOAD: OnceLock<reload::Handle<EnvFilter, Registry>> = OnceLock::new();
static LEVEL: RwLock<String> = RwLock::new(String::new());

/// The level in effect for the studio's crates (`""` before [`init`] or when `RUST_LOG` set it).
pub fn level() -> String {
    LEVEL.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Changes the level while running (as `--log-level` would at start). `RUST_LOG`, when set,
/// still wins. Fails for an unknown level or when [`init`] did not install the logger.
pub fn set_level(level: &str) -> Result<(), String> {
    if !valid_level(level) {
        return Err(format!(
            "{level:?} is not error, warn, info, debug or trace"
        ));
    }
    let handle = RELOAD.get().ok_or("logging is not set up by this studio")?;
    handle.reload(filter(level)).map_err(|e| e.to_string())?;
    *LEVEL.write().unwrap_or_else(|e| e.into_inner()) = level.to_ascii_lowercase();
    tracing::info!(level, "log level changed");
    Ok(())
}

/// Where the log files go when nothing says otherwise.
pub fn default_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("logs")
}

/// Logs each request at `debug`: method, path, status and how long it took (no query: it can
/// hold the auth token).
pub async fn log_requests(req: Request, next: Next) -> Response {
    let method = req.method().clone();
    let path = req.uri().path().to_string();
    let started = Instant::now();
    let resp = next.run(req).await;
    let status = resp.status().as_u16();
    let ms = started.elapsed().as_secs_f64() * 1000.0;
    if status >= 500 {
        tracing::warn!(%method, path, status, ms, "request failed");
    } else {
        tracing::debug!(%method, path, status, ms, "request");
    }
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels() {
        assert!(valid_level("info") && valid_level("DEBUG") && !valid_level("loud"));
        if std::env::var_os("RUST_LOG").is_none() {
            let f = filter("debug").to_string();
            assert!(
                f.contains("studio_server=debug") && f.contains("warn"),
                "{f}"
            );
            assert!(filter("loud").to_string().contains("studio_server=info"));
        }
    }

    #[test]
    fn writes_json_lines_to_a_dated_file() {
        let dir = std::env::temp_dir().join(format!("studio-logs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (layer, guard) = file_layer::<Registry>(&dir).unwrap();
        let sub = Registry::default().with(layer);
        tracing::subscriber::with_default(sub, || {
            tracing::info!(port = 7340, "listening");
            tracing::error!("autosave failed");
        });
        drop(guard);
        let files: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        assert_eq!(files.len(), 1);
        let name = files[0].file_name().unwrap().to_string_lossy().into_owned();
        assert!(
            name.starts_with("studio.") && name.ends_with(".log"),
            "{name}"
        );
        let text = std::fs::read_to_string(&files[0]).unwrap();
        let lines: Vec<serde_json::Value> = text
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0]["level"], "INFO");
        assert_eq!(lines[0]["fields"]["message"], "listening");
        assert_eq!(lines[0]["fields"]["port"], 7340);
        assert_eq!(lines[1]["level"], "ERROR");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_level_changes_while_running() {
        assert!(set_level("loud").unwrap_err().contains("loud"));
        let _guard = init("info", None);
        if RELOAD.get().is_none() {
            return; // another subscriber was installed first; nothing to change
        }
        set_level("debug").unwrap();
        assert_eq!(level(), "debug");
        if std::env::var_os("RUST_LOG").is_none() {
            assert!(tracing::enabled!(target: "studio_server", tracing::Level::DEBUG));
            set_level("warn").unwrap();
            assert!(!tracing::enabled!(target: "studio_server", tracing::Level::INFO));
        }
    }
}
