//! The audio device at startup. The studio never fails to start for want of one (it plays on a
//! silent clock instead), but a musician has to know: when the default device could not be
//! opened, a window says why and offers to try again (after plugging in an interface, or
//! closing whatever held the device) or to carry on without sound.

use crate::api;
use axum::http::Method;
use serde_json::json;
use studio_server::state::AppState;
use studio_server::transport::AudioMode;
use tauri::AppHandle;
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

/// Shows the no-device window if the studio fell back to the silent clock on its own (not when
/// it was asked to, with `NERVESS_STUDIO_NO_AUDIO`).
pub fn check(app: &AppHandle, state: &AppState) {
    if studio_server::Options::default().audio == AudioMode::Silent {
        return;
    }
    let fallback = state.audio.lock().unwrap().info().fallback.clone();
    if let Some(reason) = fallback {
        ask(app, state.clone(), reason);
    }
}

fn ask(app: &AppHandle, state: AppState, reason: String) {
    let handle = app.clone();
    app.dialog()
        .message(message(&reason))
        .title("No audio output")
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::OkCancelCustom(
            "Try Again".into(),
            "Continue Without Sound".into(),
        ))
        .show(move |retry| {
            if retry {
                tauri::async_runtime::spawn(reopen(handle, state));
            }
        });
}

/// `POST /api/audio {action: "reopen"}`, as the UI's audio menu does, then asks again if there
/// is still no device.
async fn reopen(app: AppHandle, state: AppState) {
    let body = json!({ "action": "reopen" });
    let reply = api::call(&state, Method::POST, "/api/audio", Some(body)).await;
    let reason = match reply {
        Ok(v) => v["fallback"].as_str().map(str::to_string),
        Err(e) => Some(e),
    };
    if let Some(reason) = reason {
        ask(&app, state, reason);
    }
}

fn message(reason: &str) -> String {
    format!(
        "The studio could not open an audio output, so it plays on a silent clock: everything \
         works, but you will hear nothing.\n\n{reason}\n\nCheck that an output device is \
         connected and not held by another program (with PipeWire or PulseAudio running, the \
         studio plays through them), then try again. Later, clicking the CPU meter in \
         the transport bar reopens it."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_message_gives_the_reason() {
        let m = message("no default output device");
        assert!(m.contains("no default output device"));
        assert!(m.contains("silent clock"));
    }
}
