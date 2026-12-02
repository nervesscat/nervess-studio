//! Files dropped on the window from the file manager.
//!
//! WebKitGTK does not give the page the files of an external drop (it sees a `text/uri-list`
//! drag with no files and an empty list), and would open the file as a page when nobody takes
//! it. So the shell takes file drops natively (Tauri's drag-drop handler, which only handles
//! drags that carry file URIs; drags inside the page are untouched) and:
//!
//! - opens a dropped `.nervess` project, as File › Open does;
//! - hands audio and MIDI files to the page as a real DOM drop at the point they were dropped:
//!   the bytes go over in chunks and become `File`s in a `DataTransfer`, dispatched as
//!   dragenter/dragover/drop on the element under the pointer. So the UI's own drop targets
//!   place them (the playlist where they land, a sampler on its pads), exactly as a browser drop.

use crate::{api, error_dialog, MAIN};
use base64::Engine;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, DragDropEvent, Manager, Window, WindowEvent};

/// Base64 characters per `eval` (the bytes of one file go over in several).
const CHUNK: usize = 1 << 20;
/// Files bigger than this are refused: the page holds them in memory while it imports.
const MAX_BYTES: u64 = 512 << 20;

pub fn on_window_event(window: &Window, event: &WindowEvent) {
    if window.label() != MAIN {
        return;
    }
    let WindowEvent::DragDrop(event) = event else {
        return;
    };
    let app = window.app_handle().clone();
    // The webview reports widget coordinates; the page's are those over its zoom.
    let zoom = crate::menu::zoom_factor();
    let at = |p: &tauri::PhysicalPosition<f64>| (p.x / zoom, p.y / zoom);
    match event {
        DragDropEvent::Enter { paths, position } => {
            // Projects open on drop wherever they land: no target to show for them.
            let for_page = !sort(paths.clone()).files.is_empty();
            HOVERING.store(for_page, Ordering::Relaxed);
            if for_page {
                let (x, y) = at(position);
                hover(&app, "dragenter", x, y);
            }
        }
        DragDropEvent::Over { position } if HOVERING.load(Ordering::Relaxed) => {
            let (x, y) = at(position);
            hover(&app, "dragover", x, y);
        }
        DragDropEvent::Leave => {
            if HOVERING.swap(false, Ordering::Relaxed) {
                eval(&app, LEAVE_JS);
            }
        }
        DragDropEvent::Drop { paths, position } => {
            HOVERING.store(false, Ordering::Relaxed);
            let (x, y) = at(position);
            dropped(&app, paths.clone(), x, y);
        }
        _ => {}
    }
}

/// Files for the page are being dragged over the window.
static HOVERING: AtomicBool = AtomicBool::new(false);

fn eval(app: &AppHandle, js: &str) {
    if let Some(w) = app.get_webview_window(MAIN) {
        let _ = w.eval(js);
    }
}

/// While files are dragged over the window the page gets the drag events a browser would
/// send (with a placeholder file, so `types` holds "Files"), so drop targets highlight where
/// the files would land. The real files follow on drop.
fn hover(app: &AppHandle, kind: &str, x: f64, y: f64) {
    eval(app, &hover_js(kind, x, y));
}

fn hover_js(kind: &str, x: f64, y: f64) -> String {
    format!(
        r#"(() => {{
  const dt = new DataTransfer();
  dt.items.add(new File([], "drop"));
  const el = document.elementFromPoint({x}, {y}) || document.body;
  const prev = window.__nervessHover;
  if (prev && prev !== el && prev.isConnected) prev.dispatchEvent(new DragEvent("dragleave", {{ bubbles: true, relatedTarget: el, dataTransfer: dt }}));
  window.__nervessHover = el;
  el.dispatchEvent(new DragEvent("{kind}", {{ bubbles: true, cancelable: true, composed: true, clientX: {x}, clientY: {y}, dataTransfer: dt }}));
}})();"#
    )
}

/// The drag left the window: the last element hovered gets a dragleave to nowhere.
const LEAVE_JS: &str = r#"(() => {
  const el = window.__nervessHover;
  delete window.__nervessHover;
  if (el && el.isConnected) el.dispatchEvent(new DragEvent("dragleave", { bubbles: true, relatedTarget: null }));
})();"#;

/// What a drop holds: the projects to open and the files for the page.
#[derive(Debug, Default, PartialEq)]
struct Sorted {
    projects: Vec<PathBuf>,
    files: Vec<PathBuf>,
}

fn sort(paths: Vec<PathBuf>) -> Sorted {
    let mut s = Sorted::default();
    for p in paths {
        if p.is_dir() {
            continue;
        }
        let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("");
        if ext.eq_ignore_ascii_case("nervess") {
            s.projects.push(p);
        } else {
            s.files.push(p);
        }
    }
    s
}

fn dropped(app: &AppHandle, paths: Vec<PathBuf>, x: f64, y: f64) {
    let sorted = sort(paths);
    if let Some(project) = sorted.projects.into_iter().next() {
        // One project at a time; a project dropped with other files wins.
        crate::focus(app);
        return api::open_project(app, project);
    }
    if sorted.files.is_empty() {
        return;
    }
    // A SoundFont or SFZ is linked where it is, so the page gets its path, not a copy.
    if sorted.files.iter().any(|p| is_library(p)) {
        let uris: Vec<String> = sorted.files.iter().map(|p| file_uri(p)).collect();
        if let Some(w) = app.get_webview_window(MAIN) {
            let _ = w.eval(dispatch_paths_js(x, y, &uris.join("\r\n")));
        }
        return;
    }
    let app = app.clone();
    // Reading and encoding happen off the main thread; each eval is queued to the page.
    tauri::async_runtime::spawn_blocking(move || {
        if let Err(e) = hand_to_page(&app, &sorted.files, x, y) {
            error_dialog(&app, e);
        }
    });
}

fn hand_to_page(app: &AppHandle, files: &[PathBuf], x: f64, y: f64) -> Result<(), String> {
    let Some(w) = app.get_webview_window(MAIN) else {
        return Ok(());
    };
    let eval = |js: String| w.eval(js).map_err(|e| e.to_string());
    eval("window.__nervessDrop = [];".into())?;
    for (i, path) in files.iter().enumerate() {
        let len = std::fs::metadata(path)
            .map_err(|e| format!("{}: {e}", path.display()))?
            .len();
        if len > MAX_BYTES {
            return Err(format!(
                "{} is {} MB; files over {} MB cannot be dropped (import a shorter sample).",
                name_of(path),
                len >> 20,
                MAX_BYTES >> 20
            ));
        }
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
        let name = serde_json::to_string(&name_of(path)).unwrap_or_default();
        eval(format!(
            "window.__nervessDrop[{i}] = {{ name: {name}, chunks: [] }};"
        ))?;
        // Base64 has no quote or backslash, so a chunk goes in a plain string literal.
        for chunk in b64.as_bytes().chunks(CHUNK) {
            let chunk = std::str::from_utf8(chunk).unwrap_or_default();
            eval(format!("window.__nervessDrop[{i}].chunks.push('{chunk}');"))?;
        }
    }
    eval(dispatch_js(x, y))
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".into())
}

/// A SoundFont or SFZ library file (by extension, any case).
fn is_library(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("sf2") || e.eq_ignore_ascii_case("sfz"))
}

/// A `file://` URI for a path: every byte but unreserved ASCII and `/` is percent-encoded.
fn file_uri(path: &Path) -> String {
    let mut out = String::from("file://");
    for b in path.to_string_lossy().bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~' | b'/') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Drops a `text/uri-list` (paths, no files) on the element at (x, y), as a browser does for a
/// drag from the file manager that carries paths.
fn dispatch_paths_js(x: f64, y: f64, uri_list: &str) -> String {
    let list = serde_json::to_string(uri_list).unwrap_or_default();
    let x = serde_json::to_string(&x).unwrap_or_default();
    let y = serde_json::to_string(&y).unwrap_or_default();
    format!(
        r#"(() => {{
  const dt = new DataTransfer();
  dt.setData("text/uri-list", {list});
  const x = {x}, y = {y};
  const el = document.elementFromPoint(x, y) || document.body;
  const init = {{ bubbles: true, cancelable: true, composed: true, clientX: x, clientY: y, dataTransfer: dt }};
  el.dispatchEvent(new DragEvent("dragenter", init));
  el.dispatchEvent(new DragEvent("dragover", init));
  el.dispatchEvent(new DragEvent("drop", init));
}})();"#
    )
}

/// Builds the `File`s and drops them on the element at (x, y), as the browser would.
fn dispatch_js(x: f64, y: f64) -> String {
    format!(
        r#"(() => {{
  const parts = window.__nervessDrop || [];
  delete window.__nervessDrop;
  const dt = new DataTransfer();
  for (const p of parts) {{
    const bin = atob(p.chunks.join(""));
    const bytes = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
    dt.items.add(new File([bytes], p.name));
  }}
  const x = {x}, y = {y};
  const el = document.elementFromPoint(x, y) || document.body;
  const init = {{ bubbles: true, cancelable: true, composed: true, clientX: x, clientY: y, dataTransfer: dt }};
  el.dispatchEvent(new DragEvent("dragenter", init));
  el.dispatchEvent(new DragEvent("dragover", init));
  el.dispatchEvent(new DragEvent("drop", init));
}})();"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projects_open_and_other_files_go_to_the_page() {
        let dir = std::env::temp_dir().join("nervess-drop-test");
        std::fs::create_dir_all(&dir).unwrap();
        let song = dir.join("Song.NERVESS");
        let kick = dir.join("kick.wav");
        std::fs::write(&song, "{}").unwrap();
        std::fs::write(&kick, "RIFF").unwrap();
        let s = sort(vec![dir.clone(), kick.clone(), song.clone()]);
        assert_eq!(s.projects, vec![song]);
        assert_eq!(s.files, vec![kick]);
    }

    #[test]
    fn hovering_sends_the_browser_s_drag_events() {
        let js = hover_js("dragover", 10.0, 20.5);
        assert!(js.contains(r#"new DragEvent("dragover""#));
        assert!(js.contains("elementFromPoint(10, 20.5)"));
    }

    #[test]
    fn the_drop_lands_where_the_pointer_is() {
        let js = dispatch_js(120.5, 300.0);
        assert!(js.contains("const x = 120.5, y = 300"));
        assert!(js.contains(r#"new DragEvent("drop", init)"#));
    }

    #[test]
    fn file_uri_encodes_spaces_and_keeps_the_path() {
        assert_eq!(
            file_uri(Path::new("/home/me/My Banks/Test Piano.sf2")),
            "file:///home/me/My%20Banks/Test%20Piano.sf2"
        );
    }

    #[test]
    fn library_files_are_recognised_in_any_case() {
        assert!(is_library(Path::new("/a/SMSF_V3.SF2")));
        assert!(is_library(Path::new("/a/piano.sfz")));
        assert!(!is_library(Path::new("/a/kick.wav")));
        assert!(!is_library(Path::new("/a/sf2")));
    }

    #[test]
    fn a_path_drop_carries_a_uri_list_and_no_files() {
        let js = dispatch_paths_js(10.0, 20.0, "file:///a/b.sf2\r\nfile:///a/c.sfz");
        assert!(js.contains("text/uri-list"));
        assert!(!js.contains("new File"));
        assert!(js.contains(r#"new DragEvent("drop", init)"#));
    }
}
