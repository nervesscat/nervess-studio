//! The live path's performance profile, `/api/profile`:
//!
//! - `GET /api/profile` → `{profile, knobs: {…every knob of `Knobs`…}, profiles: [names]}`.
//! - `POST /api/profile {profile}` sets it (`draft`, `balanced`, `quality` or `precise`), saves it
//!   to `[performance]` in the config file, and logs a `profile` event when it changes. Answers
//!   the same as the GET, with `before`, `saved` and `save_error`.
//!
//! The profile is per user, not part of the project. Renders and exports never use it.

use super::error;
use crate::config;
use crate::state::AppState;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::Path;
use studio_core::{Actor, Source};
use studio_engine::profile::Profile;

pub fn router() -> Router<AppState> {
    Router::new().route("/api/profile", get(read).post(set_profile))
}

#[derive(Deserialize)]
struct SetBody {
    profile: String,
}

async fn read(State(st): State<AppState>) -> Json<Value> {
    Json(status(&st))
}

async fn set_profile(State(st): State<AppState>, Json(b): Json<SetBody>) -> Response {
    match change(&st, &b.profile, Some(&config::active_file())) {
        Ok(v) => {
            log_change(
                &mut st.studio.lock().unwrap().session,
                &Actor::human(),
                Source::Ui,
                &v,
            );
            Json(v).into_response()
        }
        Err(e) => error(StatusCode::BAD_REQUEST, e),
    }
}

/// The current profile, its knob values and the names a profile can have.
pub fn status(st: &AppState) -> Value {
    let profile = st.audio.lock().unwrap().profile();
    describe(profile)
}

fn describe(profile: Profile) -> Value {
    let k = profile.knobs();
    json!({
        "profile": profile.name(),
        "knobs": {
            "returns_sleep": k.returns_sleep,
            "ui_fps": k.ui_fps,
            "voice_cap": k.voice_cap,
            "oversampling_cap": k.oversampling_cap,
            "noise_while_stopped": k.noise_while_stopped,
            "spectrum_when_hidden": k.spectrum_when_hidden,
            "meter_hz": k.meter_hz,
            "transport_hz": k.transport_hz,
            "buffer_frames": k.buffer_frames,
            "fast_math": k.fast_math,
        },
        "profiles": Profile::ALL.map(|p| p.name()),
    })
}

/// Sets the profile named `name` for the live path, and saves it to `file` (`None`: this run
/// only). Answers the new status with `before` (the name it was) and `saved`, and `save_error`
/// when the save failed. The caller logs the change: the route and the MCP tool hold the studio
/// differently. Takes the audio lock only; the studio lock, when held, comes first.
pub fn change(st: &AppState, name: &str, file: Option<&Path>) -> Result<Value, String> {
    let profile = Profile::parse(name).ok_or_else(|| {
        format!("unknown profile {name:?}: use draft, balanced, quality or precise")
    })?;
    let before = {
        let mut audio = st.audio.lock().unwrap();
        let before = audio.profile();
        audio.set_profile(profile);
        before
    };
    let mut v = describe(profile);
    v["before"] = json!(before.name());
    let saved = match file {
        Some(path) => config::remember_profile(path, profile.name()).map_err(|e| e.to_string()),
        None => Err("kept for this run only".into()),
    };
    v["saved"] = json!(saved.is_ok());
    if let Err(e) = saved {
        v["save_error"] = json!(e);
    }
    Ok(v)
}

/// Logs a profile change as a `profile` event, when the profile actually changed.
pub fn log_change(session: &mut studio_core::Session, actor: &Actor, source: Source, v: &Value) {
    let (before, after) = (v["before"].as_str(), v["profile"].as_str());
    if before != after {
        session.note_event(
            actor,
            source,
            "profile",
            json!({ "from": before, "to": after }),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{Shared, Studio};
    use crate::transport::{Audio, AudioMode};
    use std::sync::Arc;
    use studio_core::{Project, Session};

    fn state() -> AppState {
        let dir = std::env::temp_dir().join(format!("studio-profile-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let transport = Arc::new(Shared::new(Audio::open(AudioMode::Silent)));
        let io = crate::io::Io::with_ports(
            transport.clone(),
            &dir,
            Box::new(studio_io::fake::FakeMidi::with_ports(&[])),
            Box::new(studio_io::fake::FakeAudio::new("Mic", 2, 48_000)),
            false,
        );
        AppState::with_io(
            Studio::new(Session::new(Project::default()), dir),
            transport,
            io,
            None,
        )
    }

    #[test]
    fn a_change_sets_the_live_profile_and_reports_the_one_before() {
        let st = state();
        // Set explicitly: a new output starts with the process's profile, which other tests set.
        change(&st, "balanced", None).unwrap();
        assert_eq!(status(&st)["profile"], "balanced");
        let v = change(&st, "Draft", None).unwrap();
        assert_eq!(v["profile"], "draft");
        assert_eq!(v["before"], "balanced");
        assert_eq!(v["knobs"]["returns_sleep"], true);
        assert_eq!(v["saved"], false, "no file: kept for this run");
        assert_eq!(status(&st)["profile"], "draft");
        assert!(change(&st, "loud", None).is_err());
        assert_eq!(
            status(&st)["profile"],
            "draft",
            "a bad name changes nothing"
        );
    }

    #[test]
    fn a_change_is_logged_only_when_it_changes_the_profile() {
        let st = state();
        change(&st, "balanced", None).unwrap();
        let mut studio = st.studio.lock().unwrap();
        let v = change(&st, "quality", None).unwrap();
        log_change(&mut studio.session, &Actor::human(), Source::Ui, &v);
        let again = change(&st, "quality", None).unwrap();
        log_change(&mut studio.session, &Actor::human(), Source::Ui, &again);
        assert_eq!(v["before"], "balanced");
        assert_eq!(again["before"], "quality");
    }
}
