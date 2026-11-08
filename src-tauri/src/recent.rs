//! Projects the studio opens and saves also go on the desktop's own recent list (GTK's
//! `recently-used.xbel`), so they show under "Recent" in file choosers, GNOME Files, KDE's
//! recent documents and launchers, with this app to open them.

use std::path::PathBuf;
use tauri::AppHandle;

const MIME: &str = "application/x-nervess-project";

/// Adds `path` to the recent list (on the main thread, where GTK lives).
pub fn note(app: &AppHandle, path: PathBuf) {
    let _ = app.run_on_main_thread(move || {
        use gtk::prelude::RecentManagerExt;
        let Some(manager) = gtk::RecentManager::default() else {
            return;
        };
        let Ok(uri) = gtk::glib::filename_to_uri(&path, None) else {
            return;
        };
        manager.add_full(&uri, &data());
    });
}

fn data() -> gtk::RecentData {
    gtk::RecentData {
        display_name: None,
        description: None,
        mime_type: MIME.into(),
        app_name: "nervess studio".into(),
        app_exec: "nervess-studio-desktop %u".into(),
        groups: vec!["nervess-studio".into()],
        is_private: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_name_the_project_type_and_this_app() {
        let d = data();
        assert_eq!(d.mime_type, MIME);
        assert!(d.app_exec.starts_with("nervess-studio-desktop "));
    }
}
