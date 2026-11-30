//! The nervess studio desktop app: a Tauri window around the studio server, which runs
//! in-process ([`studio_server::start`]) on 127.0.0.1: on port 7340 when that is free (so an
//! agent can register `http://127.0.0.1:7340/mcp` once), else on a free port, or on the port
//! `--port` / the config file's `port` ask for. The window loads the UI from that server, so the
//! UI talks to `/api` and `/ws` exactly as it does in a browser, and agents reach MCP at
//! `<url>/mcp` while the app is open; `nervess-studio --stdio` bridges to it through the data
//! dir's `studio.lock`.
//!
//! The shell adds what a browser tab cannot: native menus ([`menu`]), file dialogs, one
//! instance per user (opening a project from the file manager goes to the running window), and
//! project files (`.nervess`) opened by double-click.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod api;
#[cfg(target_os = "linux")]
mod appid;
mod args;
mod audio;
mod close;
mod console;
mod drop;
#[cfg(target_os = "linux")]
mod gpu;
#[cfg(target_os = "linux")]
mod inhibit;
mod logfile;
mod menu;
#[cfg(target_os = "linux")]
mod mpris;
#[cfg(target_os = "linux")]
mod recent;

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use studio_server::state::AppState;
use studio_server::{Options, Running};
use tauri::{AppHandle, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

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
    if let Some(text) = args::info_flag(&std::env::args().skip(1).collect::<Vec<_>>()) {
        // Release builds on Windows start without a console: print to the terminal's.
        console::attach_parent();
        print!("{text}");
        return;
    }
    logfile::tee_stderr();
    // Before any thread: the studio and the no-audio window read it.
    if args::no_audio(&std::env::args().skip(1).collect::<Vec<_>>()) {
        std::env::set_var("NERVESS_STUDIO_NO_AUDIO", "1");
    }
    #[cfg(target_os = "linux")]
    gpu::apply();
    #[cfg(target_os = "linux")]
    appid::set();
    tauri::Builder::default()
        // First, so a second launch hands over its arguments before it builds anything.
        .plugin(tauri_plugin_single_instance::init(|app, argv, cwd| {
            focus(app);
            let imports = args::import_args(argv.iter().skip(1).cloned(), Path::new(&cwd));
            if let Some(path) = args::project_arg(argv.iter().skip(1).cloned(), Path::new(&cwd)) {
                api::open_project(app, path);
            } else if args::wants_new(&argv) {
                // As File › New Project: the UI asks first if there are unsaved changes.
                menu::ui_action(app, "New project");
            }
            if !imports.is_empty() {
                api::import_files(app, imports);
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(window_state())
        .setup(|app| {
            let handle = app.handle().clone();
            let cwd = std::env::current_dir().unwrap_or_default();
            let project = args::project_arg(std::env::args().skip(1), &cwd);
            // MIDI and WAV files to import once the studio is up.
            let imports = args::import_args(std::env::args().skip(1), &cwd);
            app.manage(Pending(Mutex::new(imports)));
            // The window comes up at once with the splash; the studio loads behind it and the
            // window moves to the UI when it serves.
            WebviewWindowBuilder::new(app, MAIN, WebviewUrl::App("index.html".into()))
                .title("nervess studio")
                .inner_size(1600.0, 960.0)
                .min_inner_size(1024.0, 640.0)
                .maximized(true)
                .build()?;
            exit_on_signal(&handle);
            tauri::async_runtime::spawn(boot(handle, project));
            Ok(())
        })
        .on_menu_event(menu::on_event)
        .on_window_event(|window, event| {
            close::on_window_event(window, event);
            drop::on_window_event(window, event);
        })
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

/// Project files to open and MIDI or WAV files to import, asked for (the command line, a second
/// launch, the file manager) before the studio served: handled once it does.
#[derive(Default)]
pub struct Pending(pub Mutex<Vec<PathBuf>>);

/// Starts the studio, then shows the UI in the splash's place. If the studio cannot start at
/// all, says why and quits.
async fn boot(app: AppHandle, project: Option<PathBuf>) {
    splash_status(&app, "Starting the audio engine…");
    let shell = match start_server(&app, project).await {
        Ok(shell) => shell,
        Err(e) => return fatal(&app, format!("nervess studio could not start.\n\n{e:#}")),
    };
    let state = shell.state.clone();
    let url: tauri::Url = match shell.url.parse() {
        Ok(u) => u,
        Err(e) => return fatal(&app, format!("nervess studio could not start.\n\n{e}")),
    };
    app.manage(shell);
    if let Err(e) = menu::install(&app) {
        eprintln!("menu: {e}");
    }
    if let Some(w) = app.get_webview_window(MAIN) {
        let _ = w.set_title(&menu::title(&state));
        let _ = w.navigate(url);
    }
    menu::follow_project(&app, state.clone());
    let pending = std::mem::take(&mut *app.state::<Pending>().0.lock().unwrap());
    let (imports, projects): (Vec<_>, Vec<_>) =
        pending.into_iter().partition(|p| args::is_import(p));
    for path in projects {
        api::open_project(&app, path);
    }
    if !imports.is_empty() {
        api::import_files(&app, imports);
    }
    audio::check(&app, &state);
    #[cfg(target_os = "linux")]
    mpris::start(&app);
    #[cfg(target_os = "linux")]
    inhibit::start(&app);
}

/// Starts the studio in-process, on the port [`studio_server::desktop_port`] chooses. A project that fails to open is reported and
/// the studio starts with an empty one instead.
async fn start_server(app: &AppHandle, project: Option<PathBuf>) -> anyhow::Result<Shell> {
    let ui = app
        .path()
        .resource_dir()
        .ok()
        .map(|d| d.join("ui"))
        .filter(|d| d.join("index.html").is_file());
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = args::port(&args).map_err(anyhow::Error::msg)?;
    // A broken config file is the server's to complain about; the app starts without its port.
    let configured = studio_server::config::Config::load(
        &studio_server::config::default_config_path(),
        false,
    )
    .map_err(|e| eprintln!("config: {e:#}"))
    .ok()
    .and_then(|c| c.port);
    let (port, port_fallback) = studio_server::desktop_port(flag, configured);
    // The starter sample sets ship in the resources; the library lists them as installed.
    let banks = app
        .path()
        .resource_dir()
        .ok()
        .map(|d| d.join("soundbanks"))
        .filter(|d| d.is_dir());
    let mut opts = Options {
        port,
        port_fallback,
        ui,
        banks,
        project,
        data: args::data(),
        ..Options::default()
    };
    let running = match studio_server::start(&opts).await {
        Ok(r) => r,
        Err(e) if opts.project.is_some() => {
            opts.project = None;
            // `e` already names the file; say what happens next instead.
            error_dialog(
                app,
                format!("{e}\n\nThe studio started with a new, empty project instead."),
            );
            studio_server::start(&opts).await?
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

/// A line under the splash's logo (best effort: the page may not have loaded yet).
fn splash_status(app: &AppHandle, text: &str) {
    if let Some(w) = app.get_webview_window(MAIN) {
        let text = serde_json::to_string(text).unwrap_or_default();
        let _ = w.eval(format!("window.splash && window.splash.status({text})"));
    }
}

/// The studio cannot run: the splash and an error window say why, and closing it quits.
fn fatal(app: &AppHandle, message: String) {
    eprintln!("{message}");
    if let Some(w) = app.get_webview_window(MAIN) {
        let text = serde_json::to_string(&message).unwrap_or_default();
        let _ = w.eval(format!("window.splash && window.splash.fail({text})"));
    }
    let handle = app.clone();
    app.dialog()
        .message(message)
        .title("nervess studio")
        .kind(MessageDialogKind::Error)
        .buttons(MessageDialogButtons::OkCustom("Quit".into()))
        .show(move |_| handle.exit(1));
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

/// The window comes back where it was: size, position, maximized and full screen, saved in the
/// app's config folder when the window closes or the app quits. The first launch opens
/// maximized. (Wayland compositors place windows themselves, so there only the size and the
/// maximized and full-screen states are restored.)
fn window_state() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    use tauri_plugin_window_state::StateFlags;
    let flags =
        StateFlags::SIZE | StateFlags::POSITION | StateFlags::MAXIMIZED | StateFlags::FULLSCREEN;
    tauri_plugin_window_state::Builder::default()
        .with_state_flags(flags)
        .build()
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
