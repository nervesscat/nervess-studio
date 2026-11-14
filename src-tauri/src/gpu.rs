//! WebKitGTK workarounds decided before any window exists (Linux).
//!
//! With the NVIDIA proprietary driver, WebKitGTK's DMA-BUF renderer gives a blank or
//! flickering window, or fails with "Could not create default EGL display", most often under
//! Wayland compositors such as Hyprland. Turning that renderer off
//! (`WEBKIT_DISABLE_DMABUF_RENDERER=1`) is the known fix, but it also moves all drawing to the
//! CPU, so it is applied only when the NVIDIA GPU drives a connected display. On a laptop whose
//! iGPU drives the screen, the NVIDIA module can be loaded without being in the drawing path,
//! and the renderer stays on.
//!
//! `NERVESS_STUDIO_GPU=default` keeps WebKit's own choice, and so does a value the user has
//! already set for the variable. The decision is logged on stderr, which the log file keeps.

use std::fs;
use std::path::Path;

const DMABUF: &str = "WEBKIT_DISABLE_DMABUF_RENDERER";
const DRM_CLASS: &str = "/sys/class/drm";

/// Sets the workaround variables for this process. Call first thing in `main`, before any
/// thread starts (setting the environment is only sound then).
pub fn apply() {
    let user_set = std::env::var_os(DMABUF).is_some();
    let opt_out = std::env::var("NERVESS_STUDIO_GPU").is_ok_and(|v| v == "default");
    let drivers = display_drivers(Path::new(DRM_CLASS));
    let (dmabuf_off, reason) = decide(&drivers, user_set, opt_out);
    if dmabuf_off {
        std::env::set_var(DMABUF, "1");
    }
    eprintln!("gpu: {reason}");
}

/// Whether the DMA-BUF renderer should be turned off, with the reason for the log line.
fn decide(display_drivers: &[String], user_set: bool, opt_out: bool) -> (bool, String) {
    if user_set {
        return (
            false,
            format!("{DMABUF} is set in the environment; left as it is"),
        );
    }
    if opt_out {
        return (
            false,
            "NERVESS_STUDIO_GPU=default: WebKit's own choice".into(),
        );
    }
    if display_drivers.iter().any(|d| d.starts_with("nvidia")) {
        return (
            true,
            "DMA-BUF renderer off: the NVIDIA GPU drives the display".into(),
        );
    }
    if display_drivers.is_empty() {
        return (
            false,
            "DMA-BUF renderer: WebKit's choice (display driver not found)".into(),
        );
    }
    (
        false,
        format!(
            "DMA-BUF renderer: WebKit's choice (display driven by {})",
            display_drivers.join(", ")
        ),
    )
}

/// The kernel driver of each GPU that has a connected display, read from sysfs, sorted and
/// without repeats. Empty when there is no such sysfs tree or no connected display.
fn display_drivers(drm: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(drm) else {
        return Vec::new();
    };
    let mut drivers: Vec<String> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        // Connectors are named like `card0-eDP-1`; the GPU they belong to is `card0`.
        let Some((card, _)) = name.split_once('-') else {
            continue;
        };
        if !card.starts_with("card") {
            continue;
        }
        let connected =
            fs::read_to_string(entry.path().join("status")).is_ok_and(|s| s.trim() == "connected");
        if !connected {
            continue;
        }
        let Ok(link) = fs::read_link(drm.join(card).join("device/driver")) else {
            continue;
        };
        let Some(driver) = link.file_name().and_then(|d| d.to_str()) else {
            continue;
        };
        if !drivers.iter().any(|d| d == driver) {
            drivers.push(driver.to_string());
        }
    }
    drivers.sort();
    drivers
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn only_when_nvidia_drives_the_display_and_never_over_the_users_choice() {
        assert!(decide(&names(&["nvidia"]), false, false).0);
        assert!(decide(&names(&["i915", "nvidia"]), false, false).0);
        assert!(!decide(&names(&["i915"]), false, false).0);
        assert!(!decide(&[], false, false).0);
        assert!(!decide(&names(&["nvidia"]), true, false).0);
        assert!(!decide(&names(&["nvidia"]), false, true).0);
    }

    #[test]
    fn reads_connected_displays_per_gpu_from_sysfs() {
        let root = std::env::temp_dir().join(format!("nervess-gpu-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for (card, driver) in [("card0", "i915"), ("card1", "nvidia")] {
            fs::create_dir_all(root.join(card).join("device")).unwrap();
            std::os::unix::fs::symlink(
                format!("/sys/bus/pci/drivers/{driver}"),
                root.join(card).join("device/driver"),
            )
            .unwrap();
        }
        fs::create_dir_all(root.join("card0-eDP-1")).unwrap();
        fs::write(root.join("card0-eDP-1/status"), "connected\n").unwrap();
        fs::create_dir_all(root.join("card1-DP-1")).unwrap();
        fs::write(root.join("card1-DP-1/status"), "disconnected\n").unwrap();

        // The NVIDIA GPU has no connected display: the iGPU drives the screen.
        assert_eq!(display_drivers(&root), names(&["i915"]));

        fs::write(root.join("card1-DP-1/status"), "connected\n").unwrap();
        assert_eq!(display_drivers(&root), names(&["i915", "nvidia"]));
        assert!(decide(&display_drivers(&root), false, false).0);

        assert_eq!(display_drivers(&root.join("missing")), Vec::<String>::new());
        let _ = fs::remove_dir_all(&root);
    }
}
