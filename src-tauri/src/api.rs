//! Menu actions that need the studio, run through the server's own HTTP routes in-process
//! (no socket): the same handlers the UI calls, so every edit is a command, file actions are
//! logged as events and every open window gets the new project over `/ws`.

use crate::{error_dialog, Shell};
use axum::body::Body;
use axum::http::{Method, Request};
use serde_json::{json, Value};
use std::path::PathBuf;
use studio_server::state::AppState;
use tauri::{AppHandle, Manager, Wry};
use tauri_plugin_dialog::{DialogExt, FileDialogBuilder};
use tower::ServiceExt;

/// `method path` with an optional JSON body → the JSON reply, or the route's `error` message.
pub async fn call(
    state: &AppState,
    method: Method,
    path: &str,
    body: Option<Value>,
) -> Result<Value, String> {
    let mut req = Request::builder().method(method).uri(path);
    if body.is_some() {
        req = req.header("content-type", "application/json");
    }
    let req = req
        .body(Body::from(body.map(|b| b.to_string()).unwrap_or_default()))
        .map_err(|e| e.to_string())?;
    let resp = studio_server::routes::app(state.clone())
        .oneshot(req)
        .await
        .map_err(|e| e.to_string())?;
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), 64 << 20)
        .await
        .map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    if status.is_success() {
        Ok(v)
    } else {
        Err(v["error"]
            .as_str()
            .map_or_else(|| status.to_string(), str::to_string))
    }
}

/// Runs `call` in the background and reports a failure in a dialog.
pub fn spawn_call(app: &AppHandle, method: Method, path: &'static str, body: Option<Value>) {
    let app = app.clone();
    let state = app.state::<Shell>().state.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(e) = call(&state, method, path, body).await {
            error_dialog(&app, e);
        }
    });
}

/// Imports MIDI and WAV files into the open project at the playhead (MIDI from the start of
/// its bar, each sample on a new audio track), or keeps them for when the studio has started.
pub fn import_files(app: &AppHandle, paths: Vec<PathBuf>) {
    let Some(shell) = app.try_state::<Shell>() else {
        if let Some(pending) = app.try_state::<crate::Pending>() {
            pending.0.lock().unwrap().extend(paths);
        }
        return;
    };
    let state = shell.state.clone();
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        for path in paths {
            let (route, body) = import_request(&state, &path);
            if let Err(e) = call(&state, Method::POST, route, Some(body)).await {
                error_dialog(&app, format!("{}: {e}", path.display()));
            }
        }
    });
}

fn import_request(state: &AppState, path: &std::path::Path) -> (&'static str, Value) {
    let at = state.audio.lock().unwrap().status().position_beats.max(0.0);
    let (num, den) = state
        .studio
        .lock()
        .unwrap()
        .session
        .project()
        .time_signature;
    import_body(path, at, num as f64 * 4.0 / den.max(1) as f64)
}

fn import_body(path: &std::path::Path, at: f64, bar: f64) -> (&'static str, Value) {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    if ext.eq_ignore_ascii_case("wav") || ext.eq_ignore_ascii_case("wave") {
        let body = json!({ "path": path, "start": at, "add_track": true });
        ("/api/import/audio", body)
    } else {
        let bar_start = (at / bar + 1e-9).floor() * bar;
        ("/api/import/midi", json!({ "path": path, "at": bar_start }))
    }
}

/// Opens a project file, or keeps it for when the studio has started.
pub fn open_project(app: &AppHandle, path: PathBuf) {
    if app.try_state::<Shell>().is_none() {
        if let Some(pending) = app.try_state::<crate::Pending>() {
            pending.0.lock().unwrap().push(path);
        }
        return;
    }
    let body = json!({ "path": path });
    spawn_call(app, Method::POST, "/api/files/open", Some(body));
}

pub fn undo(app: &AppHandle) {
    spawn_call(app, Method::POST, "/api/undo", None);
}

pub fn redo(app: &AppHandle) {
    spawn_call(app, Method::POST, "/api/redo", None);
}

const FILTER: (&str, &[&str]) = ("nervess studio project", &["nervess"]);

fn projects_dir(app: &AppHandle) -> PathBuf {
    app.state::<Shell>().data_dir.join("projects")
}

/// File › Open…: a native file picker, starting in the projects folder.
pub fn open_dialog(app: &AppHandle) {
    let handle = app.clone();
    app.dialog()
        .file()
        .set_title("Open project")
        .add_filter(FILTER.0, FILTER.1)
        .set_directory(projects_dir(app))
        .pick_file(move |file| {
            if let Some(path) = file.and_then(|f| f.into_path().ok()) {
                open_project(&handle, path);
            }
        });
}

/// File › Save: saves to the project's file, or asks where when it has none yet.
pub fn save(app: &AppHandle) {
    let shell = app.state::<Shell>();
    let has_path = shell.state.studio.lock().unwrap().path.is_some();
    if has_path {
        spawn_call(app, Method::POST, "/api/files/save", None);
    } else {
        save_as_dialog(app);
    }
}

/// File › Save As…: a native save dialog, named after the project.
pub fn save_as_dialog(app: &AppHandle) {
    let handle = app.clone();
    save_as_builder(app).save_file(move |file| {
        if let Some(path) = file.and_then(|f| f.into_path().ok()) {
            let body = json!({ "path": path });
            spawn_call(&handle, Method::POST, "/api/files/save-as", Some(body));
        }
    });
}

/// The Save As dialog, in the project's folder (or the projects folder) and named after it.
pub fn save_as_builder(app: &AppHandle) -> FileDialogBuilder<Wry> {
    let shell = app.state::<Shell>();
    let (name, dir) = {
        let s = shell.state.studio.lock().unwrap();
        let dir = s
            .path
            .as_ref()
            .and_then(|p| p.parent().map(PathBuf::from))
            .unwrap_or_else(|| s.data_dir.join("projects"));
        (s.session.project().name.clone(), dir)
    };
    let _ = std::fs::create_dir_all(&dir);
    app.dialog()
        .file()
        .set_title("Save project as")
        .add_filter(FILTER.0, FILTER.1)
        .set_directory(dir)
        .set_file_name(format!("{}.{}", file_stem(&name), FILTER.1[0]))
}

/// A file name from a project name: characters no file system accepts become `_`.
fn file_stem(name: &str) -> String {
    let stem: String = name
        .trim()
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    if stem.is_empty() {
        "Untitled".into()
    } else {
        stem
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_core::{Project, Session};
    use studio_server::state::Studio;
    use studio_server::transport::Transport;

    fn state() -> AppState {
        let data = std::env::temp_dir().join("nervess-desktop-test");
        let studio = Studio::new(Session::new(Project::default()), data);
        AppState::new(studio, Transport::new(), None)
    }

    #[test]
    fn calls_reach_the_routes() {
        let st = state();
        tauri::async_runtime::block_on(async {
            let p = call(&st, Method::GET, "/api/project", None).await.unwrap();
            assert!(p["revision"].is_number());
            let err = call(&st, Method::POST, "/api/files/save", None).await;
            assert!(err.unwrap_err().contains("save-as"));
        });
    }

    #[test]
    fn imports_go_to_the_playhead() {
        let (route, body) = import_body(std::path::Path::new("/a/kick.wav"), 5.5, 4.0);
        assert_eq!(route, "/api/import/audio");
        assert_eq!(
            (body["start"].as_f64(), body["add_track"].as_bool()),
            (Some(5.5), Some(true))
        );
        let (route, body) = import_body(std::path::Path::new("/a/riff.MID"), 5.5, 4.0);
        assert_eq!(route, "/api/import/midi");
        assert_eq!(body["at"].as_f64(), Some(4.0));
    }

    #[test]
    fn file_stems_are_safe() {
        assert_eq!(file_stem("a/b: c?"), "a_b_ c_");
        assert_eq!(file_stem("  "), "Untitled");
    }
}
