//! The nervess studio desktop app: a Tauri window around the studio server, which runs
//! in-process ([`studio_server::start`]) on a free port on 127.0.0.1. The window loads the UI
//! from that server, so the UI talks to `/api` and `/ws` exactly as it does in a browser, and
//! agents reach MCP at `<url>/mcp` while the app is open.
//!
//! The shell adds what a browser tab cannot: native menus ([`menu`]), file dialogs, one
//! instance per user (opening a project from the file manager goes to the running window), and
//! project files (`.nervess`) opened by double-click.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod api;
mod args;
mod menu;

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use studio_server::state::AppState;
use studio_server::{Options, Running};
use tauri::{AppHandle, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

/// What the shell keeps: the running server (taken at exit to shut it down cleanly).
pub struct Shell {
    pub state: AppState,
    pub url: String,
    pub data_dir: PathBuf,
    running: Mutex<Option<Running>>,
}

pub const MAIN: &str = "main";

fn main() {
    // Before the single-instance plugin, so `--version` never hands itself to a running window.
    // (Release builds on Windows have no console, so there it prints only when redirected.)
    if let Some(text) = args::info_flag(&std::env::args().skip(1).collect::<Vec<_>>()) {
        print!("{text}");
        return;
    }
    tauri::Builder::default()
        // First, so a second launch hands over its arguments before it builds anything.
        .plugin(tauri_plugin_single_instance::init(|app, argv, cwd| {
            focus(app);
            if let Some(path) = args::project_arg(argv.iter().skip(1).cloned(), Path::new(&cwd)) {
                api::open_project(app, path);
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let handle = app.handle().clone();
            let cwd = std::env::current_dir().unwrap_or_default();
            let project = args::project_arg(std::env::args().skip(1), &cwd);
            let shell = start_server(&handle, project)?;
            let url: tauri::Url = shell.url.parse()?;
            let state = shell.state.clone();
            app.manage(shell);

            menu::install(&handle)?;
            WebviewWindowBuilder::new(app, MAIN, WebviewUrl::External(url))
                .title(menu::title(&state))
                .inner_size(1600.0, 960.0)
                .min_inner_size(1024.0, 640.0)
                .maximized(true)
                .disable_drag_drop_handler()
                .build()?;
            menu::follow_project(&handle, state);
            exit_on_signal(&handle);
            Ok(())
        })
        .on_menu_event(menu::on_event)
        .build(tauri::generate_context!())
        .expect("failed to build the nervess studio app")
        .run(|app, event| match event {
            RunEvent::Exit => stop_server(app),
            #[cfg(any(target_os = "macos", target_os = "ios"))]
            RunEvent::Opened { urls } => {
                if let Some(path) = urls.iter().find_map(|u| u.to_file_path().ok()) {
                    api::open_project(app, path);
                }
            }
            _ => {}
        });
}

/// Starts the studio in-process on a free port. A project that fails to open is reported and
/// the studio starts with an empty one instead.
fn start_server(app: &AppHandle, project: Option<PathBuf>) -> anyhow::Result<Shell> {
    let ui = app
        .path()
        .resource_dir()
        .ok()
        .map(|d| d.join("ui"))
        .filter(|d| d.join("index.html").is_file());
    let mut opts = Options {
        port: 0,
        ui,
        project,
        ..Options::default()
    };
    let running = match tauri::async_runtime::block_on(studio_server::start(&opts)) {
        Ok(r) => r,
        Err(e) if opts.project.is_some() => {
            opts.project = None;
            // `e` already names the file; say what happens next instead.
            error_dialog(
                app,
                format!("{e}\n\nThe studio started with a new, empty project instead."),
            );
            tauri::async_runtime::block_on(studio_server::start(&opts))?
        }
        Err(e) => return Err(e),
    };
    Ok(Shell {
        state: running.state.clone(),
        url: running.url(),
        data_dir: opts.data,
        running: Mutex::new(Some(running)),
    })
}

/// Stops serving, autosaves unsaved changes and logs `session_end`.
fn stop_server(app: &AppHandle) {
    let Some(shell) = app.try_state::<Shell>() else {
        return;
    };
    let running = shell.running.lock().unwrap().take();
    if let Some(running) = running {
        if let Err(e) = tauri::async_runtime::block_on(running.shutdown()) {
            eprintln!("studio shutdown: {e}");
        }
    }
}

/// Ctrl+C in a terminal, or SIGTERM at logout, quits like File › Quit: the server autosaves and
/// logs `session_end`.
fn exit_on_signal(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        #[cfg(unix)]
        {
            use tokio::signal::unix::{signal, SignalKind};
            let Ok(mut term) = signal(SignalKind::terminate()) else {
                return;
            };
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = term.recv() => {}
            }
        }
        #[cfg(not(unix))]
        if tokio::signal::ctrl_c().await.is_err() {
            return;
        }
        app.exit(0);
    });
}

pub fn focus(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(MAIN) {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

pub fn error_dialog(app: &AppHandle, message: impl Into<String>) {
    app.dialog()
        .message(message)
        .title("nervess studio")
        .kind(MessageDialogKind::Error)
        .show(|_| {});
}
