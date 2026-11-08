//! WebKitGTK workarounds decided before any window exists (Linux).
//!
//! With the NVIDIA proprietary driver, WebKitGTK's DMA-BUF renderer gives a blank or
//! flickering window, or fails with "Could not create default EGL display", most often under
//! Wayland compositors such as Hyprland. Turning that renderer off
//! (`WEBKIT_DISABLE_DMABUF_RENDERER=1`) is the known fix and costs little for a UI like ours,
//! so the app sets it when the NVIDIA driver is loaded and the user has not chosen either way.
//! `NERVESS_STUDIO_GPU=default` keeps WebKit's own choice.

use std::path::Path;

const DMABUF: &str = "WEBKIT_DISABLE_DMABUF_RENDERER";

/// Sets the workaround variables for this process. Call first thing in `main`, before any
/// thread starts (setting the environment is only sound then).
pub fn apply() {
    let nvidia = Path::new("/proc/driver/nvidia/version").exists();
    let user_set = std::env::var_os(DMABUF).is_some();
    let opt_out = std::env::var("NERVESS_STUDIO_GPU").is_ok_and(|v| v == "default");
    if wants_dmabuf_off(nvidia, user_set, opt_out) {
        std::env::set_var(DMABUF, "1");
    }
}

fn wants_dmabuf_off(nvidia: bool, user_set: bool, opt_out: bool) -> bool {
    nvidia && !user_set && !opt_out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_for_nvidia_and_never_over_the_users_choice() {
        assert!(wants_dmabuf_off(true, false, false));
        assert!(!wants_dmabuf_off(false, false, false));
        assert!(!wants_dmabuf_off(true, true, false));
        assert!(!wants_dmabuf_off(true, false, true));
    }
}
