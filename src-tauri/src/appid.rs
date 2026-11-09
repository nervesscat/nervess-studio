//! The window's identity on the Linux desktop: the Wayland `app_id` and the X11 `WM_CLASS`,
//! which docks, taskbars and window rules use to find the app's desktop entry and icon. GTK
//! takes both from the program name, which is the binary's (`nervess-studio-desktop`) unless
//! set, while the installed entry is `nervess-studio.desktop`. KDE and wlroots bars (Waybar,
//! Hyprland's) look the entry up by `app_id`, so the window showed a generic icon there.

/// Must match the installed desktop entry's name (and `StartupWMClass` in the template).
pub const APP_ID: &str = "nervess-studio";

/// Call in `main` before any window is created.
pub fn set() {
    gtk::glib::set_prgname(Some(APP_ID));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_id_names_the_installed_desktop_entry() {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        // Tauri names the entry after the product.
        assert_eq!(conf["productName"], APP_ID);
        let template = include_str!("../linux/nervess-studio.desktop");
        assert!(template.contains(&format!("StartupWMClass={APP_ID}\n")));
        let metainfo = include_str!("../linux/com.nervesscat.nervess-studio.metainfo.xml");
        assert!(metainfo.contains(&format!("{APP_ID}.desktop</launchable>")));
    }
}
