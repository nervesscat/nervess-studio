//! The transport and live playing:
//! - `POST /api/transport {action: "play"|"stop"|"seek"|"toggle"|"panic", beats?}` →
//!   `{playing, position_beats}`; `GET /api/transport` → the same.
//! - `POST /api/audition {track, pitch, velocity?, on}`: plays (or releases) a note on a
//!   track's instrument now, for piano keys and note previews.
//! - `GET /api/audio` → `{device, sample_rate, channels, fallback, cpu_load, xruns, stalled,
//!   block_frames, buffer_size, latency_frames, output_latency_ms}` (`block_frames`: frames per callback, the buffer size in use; 0
//!   before it ran; `buffer_size`: the size asked for; `latency_frames`: how far delay compensation holds the
//!   audio back; `output_latency_ms`: render-to-speaker time as the device reports it); `GET /api/audio/devices` → `{devices, device, buffer_size}`;
//!   `POST /api/audio {action: "reopen", silent?}` closes the output and opens it again (the
//!   default device as it is now, or the silent clock), keeping position and playback.
//!
//! - `POST /api/loudness/reset` → 204: the master's integrated loudness, range and true peak
//!   (sent as `loudness` in the meter messages) start afresh.
//!
//! Every transport change is also pushed to the sockets; play (with the loop region, if any),
//! stop and auditions are logged as taste events.

use super::error;
use crate::state::AppState;
use crate::transport::transport_msg;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use studio_core::{Actor, Id, Source};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/transport", post(post_transport).get(get_transport))
        .route("/api/audition", post(post_audition))
        .route("/api/wheels", post(post_wheels))
        .route("/api/audio", get(get_audio).post(post_audio))
        .route("/api/loudness/reset", post(post_loudness_reset))
        .route("/api/audio/devices", get(get_audio_devices))
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum TransportAction {
    Play,
    Stop,
    Seek,
    Toggle,
    Panic,
}

#[derive(Deserialize)]
struct TransportBody {
    action: TransportAction,
    beats: Option<f64>,
}

/// `POST /api/loudness/reset`: the master's integrated loudness, range and true peak start
/// afresh (the meters' loudness readout, from the next audio block).
async fn post_loudness_reset(State(st): State<AppState>) -> Response {
    st.audio
        .lock()
        .unwrap()
        .monitor()
        .loudness()
        .request_reset();
    StatusCode::NO_CONTENT.into_response()
}

async fn get_transport(State(st): State<AppState>) -> Response {
    let s = st.audio.lock().unwrap().status();
    Json(s).into_response()
}

async fn post_transport(State(st): State<AppState>, Json(body): Json<TransportBody>) -> Response {
    // Stopping the transport stops a recording first (it reads the position it stops at).
    let stopping = match body.action {
        TransportAction::Stop => true,
        TransportAction::Toggle => st.audio.lock().unwrap().is_playing(),
        _ => false,
    };
    if stopping && st.io.live.is_recording() {
        if let Err(e) = super::io::finish_recording(&st) {
            return error(StatusCode::BAD_REQUEST, e);
        }
        st.broadcast(&st.io.status_msg());
    }
    // A panic also forgets live input's held and pedalled notes, so the next key press starts
    // clean. Before the audio lock: releasing plays note-offs through it.
    if matches!(body.action, TransportAction::Panic) {
        st.io.live.release_all();
    }
    let (before, after) = {
        let mut a = st.audio.lock().unwrap();
        let before = a.is_playing();
        let after = match body.action {
            TransportAction::Play => a.play(),
            TransportAction::Stop => a.stop(),
            TransportAction::Toggle => a.toggle(),
            TransportAction::Panic => {
                a.panic();
                a.status()
            }
            TransportAction::Seek => match body.beats.filter(|b| b.is_finite()) {
                Some(b) => a.seek(b),
                None => return error(StatusCode::BAD_REQUEST, "seek needs beats"),
            },
        };
        (before, after)
    };
    if before != after.playing {
        let mut s = st.studio.lock().unwrap();
        let (what, detail) = if after.playing {
            // Playing with the loop on is listening to that region over and over.
            let loop_region = s.session.project().loop_region;
            let detail =
                json!({ "position_beats": after.position_beats, "loop_region": loop_region });
            ("play", detail)
        } else {
            ("stop", json!({ "position_beats": after.position_beats }))
        };
        s.session
            .note_event(&Actor::human(), Source::Ui, what, detail);
    }
    st.broadcast(&transport_msg(after));
    Json(after).into_response()
}

#[derive(Deserialize)]
struct AuditionBody {
    track: Id,
    pitch: u8,
    #[serde(default = "full")]
    velocity: f32,
    on: bool,
}

fn full() -> f32 {
    1.0
}

async fn post_audition(State(st): State<AppState>, Json(b): Json<AuditionBody>) -> Response {
    if b.pitch > 127 || !(0.0..=1.0).contains(&b.velocity) {
        return error(StatusCode::BAD_REQUEST, "pitch 0..=127, velocity 0..=1");
    }
    {
        let mut s = st.studio.lock().unwrap();
        if s.session.project().track(b.track).is_none() {
            return error(StatusCode::NOT_FOUND, format!("no track {}", b.track));
        }
        if b.on {
            s.session.note_event(
                &Actor::human(),
                Source::Ui,
                "audition",
                json!({ "track": b.track, "pitch": b.pitch, "velocity": b.velocity }),
            );
        }
    }
    let mut a = st.audio.lock().unwrap();
    if b.on {
        a.note_on(b.track, b.pitch, b.velocity);
    } else {
        a.note_off(b.track, b.pitch);
    }
    Json(json!({ "ok": true })).into_response()
}

/// Live pitch and mod wheel positions for a track's instrument; either may be left out.
#[derive(Deserialize)]
struct WheelsBody {
    track: Id,
    #[serde(default)]
    bend: Option<f32>,
    #[serde(default)]
    mod_wheel: Option<f32>,
}

async fn post_wheels(State(st): State<AppState>, Json(b): Json<WheelsBody>) -> Response {
    let bend_ok = b.bend.is_none_or(|x| (-1.0..=1.0).contains(&x));
    let wheel_ok = b.mod_wheel.is_none_or(|x| (0.0..=1.0).contains(&x));
    if !bend_ok || !wheel_ok {
        return error(StatusCode::BAD_REQUEST, "bend -1..=1, mod_wheel 0..=1");
    }
    if st
        .studio
        .lock()
        .unwrap()
        .session
        .project()
        .track(b.track)
        .is_none()
    {
        return error(StatusCode::NOT_FOUND, format!("no track {}", b.track));
    }
    let mut a = st.audio.lock().unwrap();
    if let Some(bend) = b.bend {
        a.pitch_bend(b.track, bend);
    }
    if let Some(amount) = b.mod_wheel {
        a.mod_wheel(b.track, amount);
    }
    Json(json!({ "ok": true })).into_response()
}

#[derive(Deserialize)]
struct AudioBody {
    action: String,
    #[serde(default)]
    silent: Option<bool>,
    /// An output device by name; `""` is the system's default. Left out: as before.
    #[serde(default)]
    device: Option<String>,
    /// A buffer size in frames; 0 is the device's default. Left out: as before.
    #[serde(default)]
    buffer_size: Option<u32>,
    /// An audio API by name (`alsa`, `jack`); `""` is the platform's default. Left out: as before.
    #[serde(default)]
    host: Option<String>,
    /// A sample rate in Hz; 0 is the device's default. Left out: as before.
    #[serde(default)]
    sample_rate: Option<u32>,
    /// Also write the device and buffer size to the config file, for the next start.
    #[serde(default)]
    remember: bool,
}

/// `{devices: [name], device, buffer_size}`: the outputs there are now, and what is asked for
/// (`null`: the defaults). Listing asks the system, so it runs off the async threads.
///
/// Also `hosts` (the audio APIs, `{id, available, default}`), `host` and `sample_rate` asked
/// for, and `details`: each device's usual rates and buffer range. `?host=jack` lists another
/// API's devices without switching to it.
async fn get_audio_devices(Query(q): Query<HostQuery>) -> Response {
    let listed = tokio::task::spawn_blocking(move || {
        let host = q.host.filter(|h| !h.is_empty());
        let details = crate::transport::output_devices_detail(host.as_deref());
        (crate::transport::output_hosts(), details)
    })
    .await;
    match listed {
        Ok((hosts, details)) => {
            let (device, buffer_size) = crate::transport::output_choice();
            let (host, sample_rate) = crate::transport::backend_choice();
            let devices: Vec<Value> = details.iter().map(|d| d["name"].clone()).collect();
            Json(json!({
                "devices": devices,
                "device": device,
                "buffer_size": buffer_size,
                "hosts": hosts,
                "host": host,
                "sample_rate": sample_rate,
                "details": details,
            }))
            .into_response()
        }
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

#[derive(Deserialize)]
struct HostQuery {
    #[serde(default)]
    host: Option<String>,
}

async fn post_audio(State(st): State<AppState>, Json(b): Json<AudioBody>) -> Response {
    if b.action != "reopen" {
        return error(StatusCode::BAD_REQUEST, "action: reopen");
    }
    let mode = b.silent.map(|s| {
        if s {
            crate::transport::AudioMode::Silent
        } else {
            crate::transport::AudioMode::Auto
        }
    });
    if b.device.is_some() || b.buffer_size.is_some() {
        let (device, buffer) = crate::transport::output_choice();
        let device = match b.device {
            Some(d) if d.is_empty() => None,
            Some(d) => Some(d),
            None => device,
        };
        let buffer = match b.buffer_size {
            Some(0) => None,
            Some(n) => Some(n),
            None => buffer,
        };
        st.studio.lock().unwrap().session.note_event(
            &Actor::human(),
            Source::Ui,
            "audio_output",
            json!({ "device": device, "buffer_size": buffer }),
        );
        crate::transport::set_output(device, buffer);
    }
    if let Some(r) = b
        .sample_rate
        .filter(|r| *r != 0 && !crate::config::RATE_RANGE.contains(r))
    {
        return error(
            StatusCode::BAD_REQUEST,
            format!("sample_rate {r} is outside 8000-384000 Hz"),
        );
    }
    if b.host.is_some() || b.sample_rate.is_some() {
        let (host, rate) = crate::transport::backend_choice();
        let host = match b.host {
            Some(h) if h.is_empty() => None,
            Some(h) => Some(h.to_ascii_lowercase()),
            None => host,
        };
        let rate = match b.sample_rate {
            Some(0) => None,
            Some(r) => Some(r),
            None => rate,
        };
        st.studio.lock().unwrap().session.note_event(
            &Actor::human(),
            Source::Ui,
            "audio_backend",
            json!({ "host": host, "sample_rate": rate }),
        );
        crate::transport::set_backend(host, rate);
    }
    if b.remember {
        let (device, buffer) = crate::transport::output_choice();
        let file = crate::config::active_file();
        if let Err(e) = crate::config::remember_audio(&file, device.as_deref(), buffer) {
            return error(StatusCode::INTERNAL_SERVER_ERROR, e);
        }
        let (host, rate) = crate::transport::backend_choice();
        if let Err(e) = crate::config::remember_backend(&file, host.as_deref(), rate) {
            return error(StatusCode::INTERNAL_SERVER_ERROR, e);
        }
    }
    let st2 = st.clone();
    if let Err(e) = tokio::task::spawn_blocking(move || crate::transport::reopen(&st2, mode)).await
    {
        return error(StatusCode::INTERNAL_SERVER_ERROR, e);
    }
    get_audio(State(st)).await.into_response()
}

async fn get_audio(State(st): State<AppState>) -> Json<Value> {
    Json(audio_json(&st))
}

/// `GET /api/audio`'s answer (also the MCP `get_audio_status` tool's).
pub fn audio_json(st: &AppState) -> Value {
    let mut a = st.audio.lock().unwrap();
    let stalled = a.stalled();
    let t = a.monitor().transport();
    let mut v = serde_json::to_value(a.info()).unwrap_or(Value::Null);
    v["cpu_load"] = json!(t.cpu_load);
    v["buffer_size"] = json!(crate::transport::output_choice().1);
    v["xruns"] = json!(t.xruns);
    v["block_frames"] = json!(a.monitor().block_frames());
    v["latency_frames"] = json!(t.latency_frames);
    v["output_latency_ms"] = json!(a.monitor().output_latency_ms(a.sample_rate()));
    v["stalled"] = json!(stalled);
    v
}
