//! Media keys on Linux: the studio is an MPRIS player on the session bus
//! (`org.mpris.MediaPlayer2.nervess_studio`). Desktops and Wayland compositors route the
//! keyboard's play/pause/stop/previous keys to MPRIS players (GNOME and KDE do it themselves;
//! on Hyprland or Sway, `bindl = , XF86AudioPlay, exec, playerctl play-pause`), and status bars
//! and `playerctl` show what is playing. Unlike a global key grab this works under Wayland.
//!
//! Play/Pause toggles the transport (pausing keeps the position, like the space bar), Stop stops
//! and returns to the start, Next and Previous jump between the project's markers (Previous to
//! the start before the first). The calls go through the studio's
//! own `/api/transport` route, so they are logged as taste events like the UI's buttons.

use crate::{api, Shell};
use axum::http::Method;
use serde_json::json;
use std::collections::HashMap;
use std::time::Duration;
use studio_server::state::AppState;
use tauri::{AppHandle, Manager};
use zbus::interface;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{ObjectPath, OwnedValue, Value};

const BUS_NAME: &str = "org.mpris.MediaPlayer2.nervess_studio";
const PATH: &str = "/org/mpris/MediaPlayer2";
const TRACK_ID: &str = "/org/nervess/studio/project";

/// Registers the player. Without a session bus (a bare server, a container) there are simply
/// no media keys.
pub fn start(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(e) = serve(app).await {
            eprintln!("media keys (MPRIS) unavailable: {e}");
        }
    });
}

async fn serve(app: AppHandle) -> zbus::Result<()> {
    let state = app.state::<Shell>().state.clone();
    let conn = zbus::connection::Builder::session()?
        .name(BUS_NAME)?
        .serve_at(PATH, Root { app: app.clone() })?
        .serve_at(
            PATH,
            Player {
                state: state.clone(),
            },
        )?
        .build()
        .await?;
    // Status bars follow the PropertiesChanged signal: send it when playing or the project's
    // name changes. (Polled: the transport has no change feed of its own.)
    let player = conn.object_server().interface::<_, Player>(PATH).await?;
    let mut last = snapshot(&state);
    loop {
        tokio::time::sleep(Duration::from_millis(250)).await;
        let now = snapshot(&state);
        if now != last {
            let p = player.get().await;
            let emitter = player.signal_emitter();
            if now.0 != last.0 {
                p.playback_status_changed(emitter).await?;
            }
            if now.1 != last.1 {
                p.metadata_changed(emitter).await?;
            }
            last = now;
        }
    }
}

fn snapshot(state: &AppState) -> (&'static str, String) {
    let name = state.studio.lock().unwrap().session.project().name.clone();
    (playback_status(state), name)
}

/// `Playing`, or `Paused` away from the start, or `Stopped` at it.
fn playback_status(state: &AppState) -> &'static str {
    let t = state.audio.lock().unwrap().status();
    status_of(t.playing, t.position_beats)
}

fn status_of(playing: bool, position_beats: f64) -> &'static str {
    if playing {
        "Playing"
    } else if position_beats > 1e-6 {
        "Paused"
    } else {
        "Stopped"
    }
}

/// Runs a transport action on the server's runtime (the D-Bus executor is another one).
async fn transport(state: &AppState, body: serde_json::Value) {
    let state = state.clone();
    let job = tauri::async_runtime::spawn(async move {
        api::call(&state, Method::POST, "/api/transport", Some(body)).await
    });
    if let Ok(Err(e)) = job.await {
        eprintln!("media key: {e}");
    }
}

struct Root {
    app: AppHandle,
}

#[interface(name = "org.mpris.MediaPlayer2")]
impl Root {
    fn raise(&self) {
        crate::focus(&self.app);
    }

    /// Asks about unsaved changes like File › Quit.
    fn quit(&self) {
        crate::close::quit(&self.app);
    }

    #[zbus(property)]
    fn can_quit(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_raise(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn has_track_list(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn identity(&self) -> &str {
        "nervess studio"
    }

    /// The `.desktop` file's name, for the player's icon.
    #[zbus(property)]
    fn desktop_entry(&self) -> &str {
        "nervess-studio"
    }

    #[zbus(property)]
    fn supported_uri_schemes(&self) -> Vec<String> {
        Vec::new()
    }

    #[zbus(property)]
    fn supported_mime_types(&self) -> Vec<String> {
        Vec::new()
    }
}

struct Player {
    state: AppState,
}

#[interface(name = "org.mpris.MediaPlayer2.Player")]
impl Player {
    async fn play(&self) {
        transport(&self.state, json!({ "action": "play" })).await;
    }

    async fn pause(&self) {
        transport(&self.state, json!({ "action": "stop" })).await;
    }

    async fn play_pause(&self) {
        transport(&self.state, json!({ "action": "toggle" })).await;
    }

    async fn stop(&self) {
        transport(&self.state, json!({ "action": "stop" })).await;
        transport(&self.state, json!({ "action": "seek", "beats": 0.0 })).await;
    }

    /// The previous marker (a second press within a beat of it goes one further back), or the
    /// start.
    async fn previous(&self) {
        let (at, marks) = self.position_and_markers();
        let to = previous_mark(&marks, at).unwrap_or(0.0);
        transport(&self.state, json!({ "action": "seek", "beats": to })).await;
    }

    /// The next marker; nothing after the last one.
    async fn next(&self) {
        let (at, marks) = self.position_and_markers();
        if let Some(to) = next_mark(&marks, at) {
            transport(&self.state, json!({ "action": "seek", "beats": to })).await;
        }
    }

    fn seek(&self, _offset_us: i64) {}

    fn set_position(&self, _track: ObjectPath<'_>, _position_us: i64) {}

    fn open_uri(&self, _uri: &str) {}

    #[zbus(signal)]
    async fn seeked(emitter: &SignalEmitter<'_>, position_us: i64) -> zbus::Result<()>;

    #[zbus(property)]
    fn playback_status(&self) -> &str {
        playback_status(&self.state)
    }

    #[zbus(property)]
    fn metadata(&self) -> HashMap<String, OwnedValue> {
        let s = self.state.studio.lock().unwrap();
        let project = s.session.project();
        let length_us = (project.beats_to_seconds(project.length_beats()) * 1e6) as i64;
        metadata(&project.name, length_us)
    }

    /// Microseconds from the start of the song, through the tempo map.
    #[zbus(property(emits_changed_signal = "false"))]
    fn position(&self) -> i64 {
        let beats = self.state.audio.lock().unwrap().status().position_beats;
        let s = self.state.studio.lock().unwrap();
        (s.session.project().beats_to_seconds(beats) * 1e6) as i64
    }

    #[zbus(property)]
    fn rate(&self) -> f64 {
        1.0
    }

    #[zbus(property)]
    fn minimum_rate(&self) -> f64 {
        1.0
    }

    #[zbus(property)]
    fn maximum_rate(&self) -> f64 {
        1.0
    }

    #[zbus(property)]
    fn volume(&self) -> f64 {
        1.0
    }

    /// Next and Previous jump between the project's markers (its sections).
    #[zbus(property)]
    fn can_go_next(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_go_previous(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_play(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_pause(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_seek(&self) -> bool {
        false
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn can_control(&self) -> bool {
        true
    }
}

impl Player {
    fn position_and_markers(&self) -> (f64, Vec<f64>) {
        let at = self.state.audio.lock().unwrap().status().position_beats;
        let s = self.state.studio.lock().unwrap();
        let mut marks: Vec<f64> = s.session.project().markers.iter().map(|m| m.beat).collect();
        marks.sort_by(f64::total_cmp);
        (at, marks)
    }
}

/// How close after a marker still counts as at it, so Previous goes to the one before (as a
/// CD player's back button does after the first second).
const AT_MARK: f64 = 1.0;

fn previous_mark(sorted: &[f64], at: f64) -> Option<f64> {
    sorted.iter().rev().copied().find(|&m| m < at - AT_MARK)
}

fn next_mark(sorted: &[f64], at: f64) -> Option<f64> {
    sorted.iter().copied().find(|&m| m > at + 1e-6)
}

/// The track's title and length (microseconds), for a status bar or a lock screen.
fn metadata(name: &str, length_us: i64) -> HashMap<String, OwnedValue> {
    let mut m = HashMap::new();
    let mut put = |k: &str, v: Value<'_>| {
        if let Ok(v) = OwnedValue::try_from(v) {
            m.insert(k.to_string(), v);
        }
    };
    if let Ok(path) = ObjectPath::try_from(TRACK_ID) {
        put("mpris:trackid", Value::from(path));
    }
    put("mpris:length", Value::from(length_us));
    put("xesam:title", Value::from(name));
    put("xesam:artist", Value::from(vec!["nervess studio"]));
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_follows_the_transport() {
        assert_eq!(status_of(true, 0.0), "Playing");
        assert_eq!(status_of(false, 4.0), "Paused");
        assert_eq!(status_of(false, 0.0), "Stopped");
    }

    #[test]
    fn next_and_previous_follow_the_markers() {
        let marks = [8.0, 16.0, 32.0];
        assert_eq!(next_mark(&marks, 0.0), Some(8.0));
        assert_eq!(next_mark(&marks, 8.0), Some(16.0));
        assert_eq!(next_mark(&marks, 40.0), None);
        assert_eq!(previous_mark(&marks, 20.0), Some(16.0));
        // Just past a marker, Previous goes to the one before.
        assert_eq!(previous_mark(&marks, 16.5), Some(8.0));
        assert_eq!(previous_mark(&marks, 4.0), None);
    }

    #[test]
    fn metadata_names_the_project() {
        let m = metadata("Song", 90_000_000);
        assert_eq!(m.len(), 4);
        let title: String = m["xesam:title"].try_clone().unwrap().try_into().unwrap();
        assert_eq!(title, "Song");
        let length: i64 = m["mpris:length"].try_clone().unwrap().try_into().unwrap();
        assert_eq!(length, 90_000_000);
    }
}
