//! Autosave: the open project is written to its sidecar in `<data>/autosave` every
//! `interval_secs` while it has unsaved changes, and `idle_secs` after the last edit of a burst,
//! so a crash loses at most a few seconds of a pause. The project is cloned under the studio
//! lock and written on a blocking thread: the audio thread never waits for it.
//!
//! The settings live in `<data>/autosave/settings.json` (changed from the UI, the MCP or by
//! hand; read again when the file changes). `NERVESS_AUTOSAVE_INTERVAL` and
//! `NERVESS_AUTOSAVE_IDLE` (seconds) override them, for tests and scripts.
//!
//! [`begin_session`] marks the session as running, so a studio killed mid-session is known to
//! have crashed at the next start.

use crate::state::AppState;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime};
use studio_files::project as files;
pub use studio_files::recovery::{load_settings, save_settings, settings_path, Settings};

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// Marks the session as running (see [`studio_files::recovery`]); says so when the last one did
/// not stop cleanly.
pub fn begin_session(data_dir: &Path) {
    match studio_files::recovery::begin_session(data_dir) {
        Ok(Some(prev)) => tracing::warn!(
            "the last session (pid {}) did not stop cleanly: its unsaved work is at /api/files/unsaved",
            prev.pid
        ),
        Ok(None) => {}
        Err(e) => tracing::warn!("session marker: {e}"),
    }
}

/// When an autosave is due, given the last edit and the last autosave.
pub fn due(s: &Settings, now: Instant, last_edit: Instant, last_write: Instant) -> bool {
    if !s.enabled {
        return false;
    }
    let idle = s.idle_secs > 0 && now.duration_since(last_edit) >= Duration::from_secs(s.idle_secs);
    let interval = now.duration_since(last_write) >= Duration::from_secs(s.interval_secs);
    idle || interval
}

/// Autosaves until the task is aborted.
pub async fn run(st: AppState) {
    let data_dir = st.studio.lock().unwrap().data_dir.clone();
    let mut settings = load_settings(&data_dir);
    let mut settings_mtime = modified(&settings_path(&data_dir));
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut seen_revision = st.studio.lock().unwrap().session.revision();
    let mut last_edit = Instant::now();
    let mut last_write = Instant::now();
    loop {
        tick.tick().await;
        let m = modified(&settings_path(&data_dir));
        if m != settings_mtime {
            settings_mtime = m;
            settings = load_settings(&data_dir);
        }
        let now = Instant::now();
        let job = {
            let mut s = st.studio.lock().unwrap();
            let revision = s.session.revision();
            if revision != seen_revision {
                seen_revision = revision;
                last_edit = now;
            }
            let pending = s.dirty() && s.autosaved_revision != revision;
            (pending && due(&settings, now, last_edit, last_write)).then(|| {
                let to = s.autosave_target();
                (to, s.path.clone(), s.session.project().clone(), revision)
            })
        };
        let Some((to, path, project, revision)) = job else {
            if !settings.enabled {
                last_write = now;
            }
            continue;
        };
        let written =
            tokio::task::spawn_blocking(move || files::autosave_at(&to, path.as_deref(), &project))
                .await;
        last_write = Instant::now();
        match written {
            Ok(Ok(_)) => {
                let mut s = st.studio.lock().unwrap();
                s.autosaved_revision = revision;
            }
            Ok(Err(e)) => tracing::error!("autosave failed: {e}"),
            Err(e) => tracing::error!("autosave failed: {e}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn due_on_idle_or_on_the_interval() {
        let s = Settings {
            enabled: true,
            interval_secs: 60,
            idle_secs: 5,
            ..Settings::default()
        };
        let t0 = Instant::now();
        let at = |secs| t0 + Duration::from_secs(secs);
        // Still editing (last edit 1 s ago), last write 10 s ago: not yet.
        assert!(!due(&s, at(10), at(9), t0));
        // Five seconds of quiet: idle autosave.
        assert!(due(&s, at(14), at(9), t0));
        // Editing nonstop: the interval still saves.
        assert!(due(&s, at(60), at(60), t0));
        let off = Settings {
            enabled: false,
            ..s
        };
        assert!(!due(&off, at(600), t0, t0));
        let no_idle = Settings { idle_secs: 0, ..s };
        assert!(!due(&no_idle, at(30), t0, t0));
    }
}
