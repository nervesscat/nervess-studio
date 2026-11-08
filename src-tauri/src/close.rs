//! Closing the window, or File › Quit, with unsaved changes asks first: Save, Don't Save or
//! Cancel, as every editor does. Saving a project that has no file yet asks where with the
//! native save dialog and quits once it is written. Not saving still keeps the changes in an
//! autosave (the studio autosaves at shutdown), so nothing is lost by a wrong click.
//!
//! Ctrl+C or SIGTERM (logout) quit without asking: there is nobody to answer, and the shutdown
//! autosave keeps the work.

use crate::{api, error_dialog, Shell};
use axum::http::Method;
use serde_json::json;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Manager, Window, WindowEvent};
use tauri_plugin_dialog::{
    DialogExt, MessageDialogButtons, MessageDialogKind, MessageDialogResult,
};

/// Set once the user chose how to leave; the close that follows goes through.
static LEAVING: AtomicBool = AtomicBool::new(false);
/// A question is on screen: a second close request does not stack another one.
static ASKING: AtomicBool = AtomicBool::new(false);

/// `on_window_event`: holds a close of the main window while there are unsaved changes.
pub fn on_window_event(window: &Window, event: &WindowEvent) {
    if let WindowEvent::CloseRequested { api, .. } = event {
        if window.label() == crate::MAIN && !LEAVING.load(Ordering::SeqCst) {
            if let Some(question) = question(window.app_handle()) {
                api.prevent_close();
                ask(window.app_handle(), question);
            }
        }
    }
}

/// File › Quit.
pub fn quit(app: &AppHandle) {
    match question(app) {
        Some(q) => ask(app, q),
        None => leave(app),
    }
}

/// What to ask about: the project's name and file, when it has unsaved changes.
struct Question {
    name: String,
    path: Option<PathBuf>,
}

fn question(app: &AppHandle) -> Option<Question> {
    let shell = app.try_state::<Shell>()?;
    let s = shell.state.studio.lock().unwrap();
    s.dirty().then(|| Question {
        name: s.session.project().name.clone(),
        path: s.path.clone(),
    })
}

fn message(name: &str) -> String {
    format!(
        "Save the changes to “{name}” before closing?\n\nIf you don't save, the changes are \
         kept in an autosave that the studio's Open dialog lists."
    )
}

fn ask(app: &AppHandle, q: Question) {
    if ASKING.swap(true, Ordering::SeqCst) {
        return;
    }
    crate::focus(app);
    let handle = app.clone();
    app.dialog()
        .message(message(&q.name))
        .title("Unsaved changes")
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::YesNoCancelCustom(
            "Save".into(),
            "Don't Save".into(),
            "Cancel".into(),
        ))
        .show_with_result(move |answer| {
            ASKING.store(false, Ordering::SeqCst);
            match Answer::from(answer) {
                Answer::Save => save_then_leave(handle, q.path),
                Answer::Discard => leave(&handle),
                Answer::Cancel => {}
            }
        });
}

#[derive(Debug, PartialEq)]
enum Answer {
    Save,
    Discard,
    Cancel,
}

impl From<MessageDialogResult> for Answer {
    fn from(r: MessageDialogResult) -> Self {
        match r {
            MessageDialogResult::Yes | MessageDialogResult::Ok => Answer::Save,
            MessageDialogResult::No => Answer::Discard,
            MessageDialogResult::Custom(label) => match label.as_str() {
                "Save" => Answer::Save,
                "Don't Save" => Answer::Discard,
                _ => Answer::Cancel,
            },
            _ => Answer::Cancel,
        }
    }
}

fn save_then_leave(app: AppHandle, path: Option<PathBuf>) {
    match path {
        Some(_) => save_and_leave(app, "/api/files/save", None),
        None => {
            api::save_as_builder(&app).save_file(move |file| {
                // Cancelling the save dialog cancels the quit.
                if let Some(path) = file.and_then(|f| f.into_path().ok()) {
                    let body = json!({ "path": path });
                    save_and_leave(app, "/api/files/save-as", Some(body));
                }
            });
        }
    }
}

fn save_and_leave(app: AppHandle, route: &'static str, body: Option<serde_json::Value>) {
    tauri::async_runtime::spawn(async move {
        let state = app.state::<Shell>().state.clone();
        match api::call(&state, Method::POST, route, body).await {
            Ok(_) => leave(&app),
            // The project is still open and unsaved: say why and stay.
            Err(e) => error_dialog(&app, format!("The project was not saved: {e}")),
        }
    });
}

fn leave(app: &AppHandle) {
    LEAVING.store(true, Ordering::SeqCst);
    app.exit(0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_by_button() {
        let custom = |s: &str| Answer::from(MessageDialogResult::Custom(s.into()));
        assert_eq!(custom("Save"), Answer::Save);
        assert_eq!(custom("Don't Save"), Answer::Discard);
        assert_eq!(custom("Cancel"), Answer::Cancel);
        assert_eq!(Answer::from(MessageDialogResult::Yes), Answer::Save);
        assert_eq!(Answer::from(MessageDialogResult::No), Answer::Discard);
        assert_eq!(Answer::from(MessageDialogResult::Cancel), Answer::Cancel);
    }

    #[test]
    fn the_question_names_the_project() {
        assert!(message("Song").contains("“Song”"));
    }
}
