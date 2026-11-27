//! The native menu bar and the window title.
//!
//! File and Edit actions that touch the project run through the studio's routes ([`api`]), with
//! native file dialogs. Everything the UI already knows how to do (panels, dialogs, the keyboard
//! map) is sent to the page as a `nervess:menu` event naming the UI's own shortcut label, so the
//! menu and the keyboard always do the same thing.
//!
//! The menu has no accelerators for keys the UI binds itself (Ctrl+Z, Ctrl+S, F-keys...): a
//! native accelerator would take the key before the page sees it, breaking the panels' own
//! scoped shortcuts.

use crate::{api, Shell, MAIN};
use std::path::PathBuf;
use studio_server::state::AppState;
use tauri::menu::{
    AboutMetadata, Menu, MenuBuilder, MenuEvent, MenuItemBuilder, PredefinedMenuItem,
    SubmenuBuilder,
};
use tauri::{AppHandle, Manager, Wry};
use tauri_plugin_opener::OpenerExt;
use tokio::sync::broadcast::error::RecvError;

const DOCS: &str = "https://github.com/nervesscat/nervess-studio#readme";
const RECENT_PREFIX: &str = "recent:";

/// UI actions by menu id: the label of the UI's global shortcut that does it.
const UI_ACTIONS: &[(&str, &str, &str)] = &[
    // (menu id, menu text, UI shortcut label)
    ("new", "New Project", "New project"),
    (
        "import",
        "Import MIDI or Audio…",
        "Import MIDI, audio or DAWproject…",
    ),
    ("export-wav", "Export Audio…", "Export…"),
    ("view-playlist", "Playlist", "Focus playlist"),
    ("view-pianoroll", "Piano Roll", "Piano roll"),
    ("view-rack", "Device Rack", "Device rack"),
    ("view-mixer", "Mixer", "Mixer"),
    ("view-browser", "Browser", "Browser"),
    ("view-log", "Action Log", "Action log"),
    ("view-palette", "Command Palette…", "Command palette"),
    ("help-keys", "Keyboard Map", "Keyboard map"),
    (
        "view-workspace-arrange",
        "Arrange Workspace",
        "Layout: arrange",
    ),
    ("view-workspace-edit", "Edit Workspace", "Layout: edit"),
    ("view-workspace-mix", "Mix Workspace", "Layout: mix"),
    // Insert (the track kinds are the page's own menu actions, see ui/src/desktop.ts)
    (
        "insert-instrument",
        "Instrument Track",
        "Add track: Instrument",
    ),
    ("insert-audio", "Audio Track", "Add track: Audio"),
    ("insert-return", "Return Bus", "Add track: Return bus"),
    ("insert-group", "Group Track", "Add track: Group"),
    (
        "insert-marker",
        "Marker at Playhead",
        "Add a marker at the playhead",
    ),
    (
        "insert-time",
        "Insert Time",
        "Insert time: a gap the loop's length at its start (else a bar at the playhead)",
    ),
    (
        "duplicate-time",
        "Duplicate Time",
        "Duplicate time: repeat the loop region (else the section) after itself",
    ),
    (
        "remove-time",
        "Remove Time",
        "Remove time: the loop region (else the section at the playhead)",
    ),
    // Track
    (
        "track-duplicate",
        "Duplicate Track",
        "Duplicate the selected track (devices, clips and mixer)",
    ),
    (
        "track-group",
        "Group",
        "Group the selected track (or the selected clips' tracks)",
    ),
    (
        "track-ungroup",
        "Ungroup",
        "Ungroup: dissolve a group, or take a track out of one",
    ),
    ("track-mute", "Mute", "Mute selected track"),
    ("track-solo", "Solo", "Solo selected track"),
    (
        "track-delete",
        "Delete Track…",
        "Delete the selected track…",
    ),
    // Transport
    ("transport-play", "Play / Stop", "Play / stop"),
    ("transport-start", "Go to Start", "Go to start"),
    ("transport-end", "Go to Song End", "Go to the song end"),
    ("transport-loop", "Loop", "Loop on / off"),
    ("transport-metronome", "Metronome", "Metronome on / off"),
    ("transport-record", "Record", "Record / stop recording"),
    (
        "transport-prev-marker",
        "Previous Marker",
        "Previous marker",
    ),
    ("transport-next-marker", "Next Marker", "Next marker"),
    ("transport-tap", "Tap Tempo", "Tap tempo"),
];

/// Where the UI defines the labels above: its global and panel shortcuts, and the menu actions
/// of its own (checked by a test, so a renamed shortcut cannot leave a dead menu item).
#[cfg(test)]
const UI_SOURCES: &[&str] = &[
    include_str!("../../ui/src/shortcuts/global.ts"),
    include_str!("../../ui/src/panels/Playlist/index.tsx"),
    include_str!("../../ui/src/panels/Transport/index.tsx"),
    include_str!("../../ui/src/desktop.ts"),
];

fn ui_label(id: &str) -> Option<&'static str> {
    UI_ACTIONS.iter().find(|a| a.0 == id).map(|a| a.2)
}

fn build(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    let ui = |id: &str| {
        let (id, text, _) = UI_ACTIONS.iter().find(|a| a.0 == id).expect("menu id");
        MenuItemBuilder::with_id(*id, *text).build(app)
    };

    let data_dir = app.state::<Shell>().data_dir.clone();
    let mut recent = SubmenuBuilder::new(app, "Open Recent");
    let entries = studio_files::project::recent(&data_dir);
    if entries.is_empty() {
        recent = recent.item(
            &MenuItemBuilder::with_id("recent-none", "No Recent Projects")
                .enabled(false)
                .build(app)?,
        );
    }
    for (i, e) in entries.iter().take(10).enumerate() {
        let text = format!("{}  —  {}", e.name, e.path.display());
        recent =
            recent.item(&MenuItemBuilder::with_id(format!("{RECENT_PREFIX}{i}"), text).build(app)?);
    }
    if !entries.is_empty() {
        recent = recent
            .separator()
            .item(&MenuItemBuilder::with_id("recent-clear", "Clear Recent Projects").build(app)?);
    }
    let has_file = app
        .state::<Shell>()
        .state
        .studio
        .lock()
        .unwrap()
        .path
        .is_some();

    let file = SubmenuBuilder::new(app, "File")
        .item(&ui("new")?)
        .item(&MenuItemBuilder::with_id("open", "Open…").build(app)?)
        .item(&recent.build()?)
        .separator()
        .item(&MenuItemBuilder::with_id("save", "Save").build(app)?)
        .item(&MenuItemBuilder::with_id("save-as", "Save As…").build(app)?)
        .separator()
        .item(&ui("import")?)
        .item(&ui("export-wav")?)
        .separator()
        .item(
            &MenuItemBuilder::with_id("reveal", "Show Project in Folder")
                .enabled(has_file)
                .build(app)?,
        )
        .item(&MenuItemBuilder::with_id("data-folder", "Show Data Folder").build(app)?)
        .separator()
        .item(
            &MenuItemBuilder::with_id("quit", "Quit")
                .accelerator("CmdOrCtrl+Q")
                .build(app)?,
        )
        .build()?;

    let edit = SubmenuBuilder::new(app, "Edit")
        .item(&MenuItemBuilder::with_id("undo", "Undo").build(app)?)
        .item(&MenuItemBuilder::with_id("redo", "Redo").build(app)?);
    // macOS text fields need the clipboard items to have Cmd+C/V at all. Elsewhere the webview
    // handles them itself, and their Ctrl+C/V/X/A accelerators would take the playlist's and the
    // piano roll's own copy, paste and select-all keys.
    #[cfg(target_os = "macos")]
    let edit = edit
        .separator()
        .item(&PredefinedMenuItem::cut(app, None)?)
        .item(&PredefinedMenuItem::copy(app, None)?)
        .item(&PredefinedMenuItem::paste(app, None)?)
        .item(&PredefinedMenuItem::select_all(app, None)?);
    let edit = edit.build()?;

    let view = SubmenuBuilder::new(app, "View")
        .item(&ui("view-playlist")?)
        .item(&ui("view-pianoroll")?)
        .item(&ui("view-rack")?)
        .item(&ui("view-mixer")?)
        .item(&ui("view-browser")?)
        .item(&ui("view-log")?)
        .separator()
        .item(&ui("view-palette")?)
        .separator()
        .item(&ui("view-workspace-arrange")?)
        .item(&ui("view-workspace-edit")?)
        .item(&ui("view-workspace-mix")?)
        .separator()
        .item(
            &MenuItemBuilder::with_id("zoom-in", "Zoom In")
                .accelerator("CmdOrCtrl+=")
                .build(app)?,
        )
        .item(
            &MenuItemBuilder::with_id("zoom-out", "Zoom Out")
                .accelerator("CmdOrCtrl+-")
                .build(app)?,
        )
        .item(
            &MenuItemBuilder::with_id("zoom-reset", "Actual Size")
                .accelerator("CmdOrCtrl+0")
                .build(app)?,
        )
        .item(
            &MenuItemBuilder::with_id("fullscreen", "Toggle Full Screen")
                .accelerator("F11")
                .build(app)?,
        )
        .separator()
        .item(&MenuItemBuilder::with_id("reload", "Reload").build(app)?)
        .build()?;

    let about = AboutMetadata {
        name: Some("nervess studio".into()),
        version: Some(env!("CARGO_PKG_VERSION").into()),
        comments: Some("A DAW for humans and AI agents.".into()),
        website: Some(DOCS.into()),
        ..Default::default()
    };
    let insert = SubmenuBuilder::new(app, "Insert")
        .item(&ui("insert-instrument")?)
        .item(&ui("insert-audio")?)
        .item(&ui("insert-return")?)
        .item(&ui("insert-group")?)
        .separator()
        .item(&ui("insert-marker")?)
        .separator()
        .item(&ui("insert-time")?)
        .item(&ui("duplicate-time")?)
        .item(&ui("remove-time")?)
        .build()?;

    let track = SubmenuBuilder::new(app, "Track")
        .item(&ui("track-duplicate")?)
        .item(&ui("track-group")?)
        .item(&ui("track-ungroup")?)
        .separator()
        .item(&ui("track-mute")?)
        .item(&ui("track-solo")?)
        .separator()
        .item(&ui("track-delete")?)
        .build()?;

    let transport = SubmenuBuilder::new(app, "Transport")
        .item(&ui("transport-play")?)
        .item(&ui("transport-start")?)
        .item(&ui("transport-end")?)
        .separator()
        .item(&ui("transport-loop")?)
        .item(&ui("transport-metronome")?)
        .item(&ui("transport-record")?)
        .separator()
        .item(&ui("transport-prev-marker")?)
        .item(&ui("transport-next-marker")?)
        .separator()
        .item(&ui("transport-tap")?)
        .build()?;

    let help = SubmenuBuilder::new(app, "Help")
        .item(&ui("help-keys")?)
        .item(&MenuItemBuilder::with_id("agents", "Connect an Agent (MCP)…").build(app)?)
        .item(&MenuItemBuilder::with_id("docs", "Documentation").build(app)?)
        .item(&MenuItemBuilder::with_id("log-file", "Show Log File").build(app)?)
        .separator()
        .item(&PredefinedMenuItem::about(
            app,
            Some("About nervess studio"),
            Some(about),
        )?)
        .build()?;

    MenuBuilder::new(app)
        .items(&[&file, &edit, &view, &insert, &track, &transport, &help])
        .build()
}

/// Sets (or refreshes, e.g. after the recent projects changed) the app menu.
pub fn install(app: &AppHandle) -> tauri::Result<()> {
    let menu = build(app)?;
    app.set_menu(menu)?;
    Ok(())
}

pub fn on_event(app: &AppHandle, event: MenuEvent) {
    let id = event.id().as_ref();
    if let Some(label) = ui_label(id) {
        return ui_action(app, label);
    }
    if let Some(i) = id.strip_prefix(RECENT_PREFIX).and_then(|i| i.parse().ok()) {
        let data_dir = app.state::<Shell>().data_dir.clone();
        let entries: Vec<PathBuf> = studio_files::project::recent(&data_dir)
            .into_iter()
            .map(|e| e.path)
            .collect();
        if let Some(path) = entries.into_iter().nth(i) {
            api::open_project(app, path);
        }
        return;
    }
    let window = app.get_webview_window(MAIN);
    match id {
        "open" => api::open_dialog(app),
        "quit" => crate::close::quit(app),
        "save" => api::save(app),
        "save-as" => api::save_as_dialog(app),
        "undo" => api::undo(app),
        "redo" => api::redo(app),
        "reveal" => {
            let path = app
                .state::<Shell>()
                .state
                .studio
                .lock()
                .unwrap()
                .path
                .clone();
            if let Some(path) = path {
                // Opens the folder in the file manager with the project selected.
                if let Err(e) = app.opener().reveal_item_in_dir(&path) {
                    crate::error_dialog(app, format!("{}: {e}", path.display()));
                }
            }
        }
        "recent-clear" => clear_recent(app),
        "data-folder" => {
            let dir = app.state::<Shell>().data_dir.clone();
            let _ = app.opener().open_path(dir.to_string_lossy(), None::<&str>);
        }
        "log-file" => {
            // In the desktop's viewer for text files.
            let path = crate::logfile::path();
            if let Err(e) = app.opener().open_path(path.to_string_lossy(), None::<&str>) {
                crate::error_dialog(app, format!("{}: {e}", path.display()));
            }
        }
        "docs" => {
            let _ = app.opener().open_url(DOCS, None::<&str>);
        }
        "agents" => agents_dialog(app),
        "zoom-in" | "zoom-out" | "zoom-reset" => {
            if let Some(w) = window {
                zoom(&w, id);
            }
        }
        "fullscreen" => {
            if let Some(w) = window {
                let full = w.is_fullscreen().unwrap_or(false);
                let _ = w.set_fullscreen(!full);
            }
        }
        "reload" => {
            if let Some(w) = window {
                let _ = w.eval("location.reload()");
            }
        }
        _ => {}
    }
}

/// Open Recent › Clear Recent Projects: the studio's list is emptied (the UI's file dialog
/// shows the same list) and the menu rebuilt.
fn clear_recent(app: &AppHandle) {
    let app = app.clone();
    let state = app.state::<Shell>().state.clone();
    tauri::async_runtime::spawn(async move {
        let route = "/api/files/recent/forget";
        match api::call(
            &state,
            axum::http::Method::POST,
            route,
            Some(serde_json::json!({})),
        )
        .await
        {
            Ok(_) => {
                let _ = install(&app);
            }
            Err(e) => crate::error_dialog(&app, e),
        }
    });
}

/// Runs the UI's own action (a global shortcut, by label) in the page.
pub fn ui_action(app: &AppHandle, label: &str) {
    let Some(w) = app.get_webview_window(MAIN) else {
        return;
    };
    let detail = serde_json::to_string(label).unwrap_or_default();
    let _ = w.eval(format!(
        "window.dispatchEvent(new CustomEvent('nervess:menu', {{ detail: {detail} }}))"
    ));
}

/// The page zoom in percent; the webview does not report its zoom, so the shell keeps it.
static ZOOM: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(100);

/// The page zoom (View › Zoom In/Out): 1.0 at actual size.
pub fn zoom_factor() -> f64 {
    ZOOM.load(std::sync::atomic::Ordering::Relaxed) as f64 / 100.0
}

fn zoom(w: &tauri::WebviewWindow, id: &str) {
    use std::sync::atomic::Ordering;
    let now = ZOOM.load(Ordering::Relaxed);
    let next = match id {
        "zoom-in" => (now + 10).min(200),
        "zoom-out" => now.saturating_sub(10).max(50),
        _ => 100,
    };
    ZOOM.store(next, Ordering::Relaxed);
    let _ = w.set_zoom(next as f64 / 100.0);
}

fn agents_dialog(app: &AppHandle) {
    use tauri_plugin_dialog::DialogExt;
    let url = app.state::<Shell>().url.clone();
    app.dialog()
        .message(format!(
            "While nervess studio is open, agents can compose, edit and mix this project over MCP \
             (streamable HTTP):\n\n    {url}/mcp\n\nThe app takes port 7340 when it is free, \
             so this address stays the same between runs (--port <n> or `port` in the config file \
             choose another). If 7340 is taken it uses a free port, and `studio.lock` in the data \
             folder says which. `nervess-studio --stdio` finds the running app through that file \
             and relays to it."
        ))
        .title("Connect an agent")
        .show(|_| {});
}

/// `● name — nervess studio` (the mark while there are unsaved changes), as the UI titles its
/// browser tab.
pub fn title(state: &AppState) -> String {
    let s = state.studio.lock().unwrap();
    title_of(&s.session.project().name, s.dirty())
}

fn title_of(name: &str, dirty: bool) -> String {
    format!("{}{name} — nervess studio", if dirty { "● " } else { "" })
}

/// Keeps the window title on the project and the recent-projects menu on the files opened and
/// saved, from the studio's own change feed (so it follows edits from the UI and from agents).
pub fn follow_project(app: &AppHandle, state: AppState) {
    let app = app.clone();
    let mut changes = state.changes.subscribe();
    tauri::async_runtime::spawn(async move {
        let mut last_path = state.studio.lock().unwrap().path.clone();
        let mut last_title = title(&state);
        // Saving and opening send a change too, so the file status follows.
        while let Ok(()) | Err(RecvError::Lagged(_)) = changes.recv().await.map(|_| ()) {
            let t = title(&state);
            if t != last_title {
                if let Some(w) = app.get_webview_window(MAIN) {
                    let _ = w.set_title(&t);
                }
                last_title = t;
            }
            let path = state.studio.lock().unwrap().path.clone();
            if path != last_path {
                #[cfg(target_os = "linux")]
                if let Some(p) = &path {
                    crate::recent::note(&app, p.clone());
                }
                last_path = path;
                let _ = install(&app);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_mark_unsaved_changes() {
        assert_eq!(title_of("Song", false), "Song — nervess studio");
        assert_eq!(title_of("Song", true), "● Song — nervess studio");
    }

    #[test]
    fn ui_actions_have_unique_ids() {
        let mut ids: Vec<_> = UI_ACTIONS.iter().map(|a| a.0).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), UI_ACTIONS.len());
    }

    #[test]
    fn ui_actions_name_real_ui_shortcuts() {
        for (id, _, label) in UI_ACTIONS {
            // As the UI writes it: `label: "…"` (JSON quoting matches the TS string for these).
            let needle = format!("label: {label:?}");
            assert!(
                UI_SOURCES.iter().any(|src| src.contains(&needle)),
                "menu item {id}: the UI has no shortcut or menu action labelled {label:?}"
            );
        }
    }
}
