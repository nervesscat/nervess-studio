//! Live input and recording, `/api/io/*` (`studio-io`):
//!
//! - `GET /api/io` → the IO status (ports, selected input, record settings and state, learn).
//! - `GET /api/io/midi/outputs` → `{ports: [{id, name}], open: [id]}`: the MIDI outputs an
//!   external instrument (`synth.external`, its `port` data) can play, and those in use.
//! - `POST /api/io/midi/clock-in {port|null}`: follow the clock, Start / Stop and Song
//!   Position of a MIDI input (an external master), or stop following.
//! - `POST /api/io/midi/timecode-in {follow}`: follow the clock master's MIDI Time Code instead of its clock
//! - `POST /api/io/midi/mtc-out {rate|null}`: send MIDI Time Code with the clock at 24, 25, 29.97 or 30
//! - `POST /api/io/midi/clock-out {port|null}`: send MIDI clock, Start / Stop / Song Position
//!   to an output port (the studio as clock master), or stop sending.
//! - `POST /api/io/midi/route {id, route: {channels, block, channel, transpose, thru}}`: what an
//!   input lets through (channel filter, kinds dropped, remap, transpose, MIDI thru).
//! - `POST /api/io/midi/connect {id}`, `/midi/disconnect {id}`, `/midi/rescan {}`.
//! - `POST /api/io/audio-input {device|null, first_channel?, stereo?}`, `/monitoring {on}`.
//! - `POST /api/io/settings` (part of the record settings: mode, quantize, punch, count_in,
//!   monitor `off|auto|on`, audio_offset_ms and midi_offset_ms for latency compensation).
//! - `POST /api/io/record {}` records on every armed track and starts the transport (after the
//!   count-in); `POST /api/io/record/stop {}` → `{status, created}` lands it as one undo step and
//!   logs a `recording` event. Stopping the transport also stops a recording.
//! - `POST /api/io/note {pitch, velocity, on, track?}` a live note (the computer keyboard).
//! - `POST /api/io/capture {track?, start?}` capture MIDI: the last phrase played while not
//!   recording becomes a clip (on `track`, else the armed instrument tracks), as one undo
//!   step, logged as a `recording` event with `capture: true`. → `{status, created, notes}`;
//!   400 when nothing was played. `status.capture_notes` says how many notes it would take.
//! - `POST /api/io/step {clip, cursor?, step?, gate?}` turns step input on (notes and chords
//!   played while not recording land in the clip at the cursor, which moves on by a step),
//!   `{clip: null}` turns it off; `POST /api/io/step/advance {steps}` rests (1) or goes back (-1).
//! - `POST /api/io/learn {target}`, `/learn/cancel {}`: MIDI learn.
//! - `GET /api/io/midi/monitor?since=<seq>` → `{messages, next, dropped}`: the MIDI monitor, the
//!   last messages from every connected input after `since` (oldest first), each
//!   `{seq, at_ms, port, bytes, length, kind, channel?, ...}`; ask again with `since=next`.
//!
//! Every change answers the new status and pushes `{type:"io"}` to the sockets.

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
use studio_core::{Actor, Beats, Id, MappingTarget, Source};
use studio_io::AudioInputChoice;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/io", get(status))
        .route("/api/io/midi/outputs", get(midi_outputs))
        .route("/api/io/midi/clock-out", post(clock_out))
        .route("/api/io/midi/mtc-out", post(mtc_out))
        .route("/api/io/midi/timecode-in", post(timecode_in))
        .route("/api/io/midi/clock-in", post(clock_in))
        .route("/api/io/midi/connect", post(connect))
        .route("/api/io/midi/route", post(midi_route))
        .route("/api/io/midi/disconnect", post(disconnect))
        .route("/api/io/midi/rescan", post(rescan))
        .route("/api/io/midi/monitor", get(midi_monitor))
        .route("/api/io/audio-input", post(audio_input))
        .route("/api/io/monitoring", post(monitoring))
        .route("/api/io/settings", post(settings))
        .route("/api/io/record", post(record))
        .route("/api/io/record/stop", post(record_stop))
        .route("/api/io/note", post(note))
        .route("/api/io/capture", post(capture))
        .route("/api/io/step", post(step))
        .route("/api/io/step/advance", post(step_advance))
        .route("/api/io/learn", post(learn))
        .route("/api/io/learn/cancel", post(learn_cancel))
}

fn bad(e: impl std::fmt::Display) -> Response {
    error(StatusCode::BAD_REQUEST, e)
}

/// Pushes and answers the new status.
fn answer(st: &AppState) -> Response {
    let msg = st.io.status_msg();
    st.broadcast(&msg);
    Json(st.io.live.status()).into_response()
}

async fn status(State(st): State<AppState>) -> Response {
    Json(st.io.live.status()).into_response()
}

async fn midi_outputs(State(st): State<AppState>) -> Response {
    Json(json!({
        "ports": st.io.midi_out.ports(),
        "open": st.io.midi_out.open_ports(),
    }))
    .into_response()
}

#[derive(Deserialize)]
struct ClockOutBody {
    port: Option<String>,
}

async fn clock_in(State(st): State<AppState>, Json(b): Json<ClockOutBody>) -> Response {
    let port = b.port.filter(|p| !p.is_empty());
    if let Some(p) = &port {
        if !st.io.live.status().midi_inputs.iter().any(|i| &i.id == p) {
            return error(StatusCode::NOT_FOUND, format!("no MIDI input {p:?}"));
        }
    }
    st.io.live.set_clock_in(port);
    Json(st.io.live.status()).into_response()
}

#[derive(Deserialize)]
struct TimecodeInBody {
    /// Follow the clock master's MIDI Time Code (its clock input must be chosen first).
    follow: bool,
}

async fn timecode_in(State(st): State<AppState>, Json(b): Json<TimecodeInBody>) -> Response {
    if b.follow && st.io.live.status().clock_in.is_none() {
        return error(
            StatusCode::BAD_REQUEST,
            "choose a clock input (clock-in) before following its timecode",
        );
    }
    st.io.live.set_timecode_follow(b.follow);
    Json(st.io.live.status()).into_response()
}

#[derive(Deserialize)]
struct MtcOutBody {
    /// "24", "25", "29.97" or "30"; null stops it.
    rate: Option<String>,
}

async fn mtc_out(State(st): State<AppState>, Json(b): Json<MtcOutBody>) -> Response {
    let rate = match b.rate.as_deref() {
        None => None,
        Some(name) => match studio_io::sync::MtcRate::from_name(name) {
            Some(r) => Some(r),
            None => {
                return error(
                    StatusCode::BAD_REQUEST,
                    format!("MTC rate {name:?}: one of 24, 25, 29.97, 30"),
                )
            }
        },
    };
    st.io.live.set_clock_out_mtc(rate);
    Json(st.io.live.status()).into_response()
}

async fn clock_out(State(st): State<AppState>, Json(b): Json<ClockOutBody>) -> Response {
    let port = b.port.filter(|p| !p.is_empty());
    if let Some(p) = &port {
        if !st.io.midi_out.ports().iter().any(|o| &o.id == p) {
            return error(StatusCode::NOT_FOUND, format!("no MIDI output {p:?}"));
        }
    }
    st.io.live.set_clock_out(port);
    Json(st.io.live.status()).into_response()
}

#[derive(Deserialize)]
struct RouteBody {
    id: String,
    #[serde(default)]
    route: studio_io::input_route::InputRoute,
}

async fn midi_route(State(st): State<AppState>, Json(b): Json<RouteBody>) -> Response {
    match st.io.live.set_input_route(&b.id, b.route) {
        Ok(()) => Json(st.io.live.status()).into_response(),
        Err(e) => error(StatusCode::BAD_REQUEST, e),
    }
}

#[derive(Deserialize)]
struct PortBody {
    id: String,
}

async fn connect(State(st): State<AppState>, Json(b): Json<PortBody>) -> Response {
    match st.io.live.connect_midi(&b.id) {
        Ok(()) => {
            st.studio.lock().unwrap().session.note_event(
                &Actor::human(),
                Source::Ui,
                "midi_connect",
                json!({ "port": b.id }),
            );
            answer(&st)
        }
        Err(e) => bad(e),
    }
}

async fn disconnect(State(st): State<AppState>, Json(b): Json<PortBody>) -> Response {
    st.io.live.disconnect_midi(&b.id);
    answer(&st)
}

async fn rescan(State(st): State<AppState>) -> Response {
    match st.io.live.rescan() {
        Ok(()) => answer(&st),
        Err(e) => bad(e),
    }
}

#[derive(Deserialize)]
struct MonitorQuery {
    #[serde(default)]
    since: u64,
}

async fn midi_monitor(State(st): State<AppState>, Query(q): Query<MonitorQuery>) -> Response {
    Json(st.io.live.midi_monitor(q.since)).into_response()
}

#[derive(Deserialize)]
struct AudioInputBody {
    device: Option<String>,
    #[serde(default)]
    first_channel: u16,
    #[serde(default = "yes")]
    stereo: bool,
}

fn yes() -> bool {
    true
}

async fn audio_input(State(st): State<AppState>, Json(b): Json<AudioInputBody>) -> Response {
    let choice = b.device.map(|device| AudioInputChoice {
        device,
        first_channel: b.first_channel,
        stereo: b.stereo,
    });
    match st.io.live.set_audio_input(choice) {
        Ok(()) => answer(&st),
        Err(e) => bad(e),
    }
}

#[derive(Deserialize)]
struct OnBody {
    on: bool,
}

async fn monitoring(State(st): State<AppState>, Json(b): Json<OnBody>) -> Response {
    st.io.live.set_monitoring(b.on);
    answer(&st)
}

/// A partial update of the record settings: absent fields stay, `null` clears.
async fn settings(State(st): State<AppState>, Json(b): Json<Value>) -> Response {
    match st.io.live.settings().patched(&b) {
        Ok(s) => {
            st.io.live.set_settings(s);
            answer(&st)
        }
        Err(e) => bad(e),
    }
}

async fn record(State(st): State<AppState>) -> Response {
    let start = match st.io.live.start_recording() {
        Ok(s) => s,
        Err(e) => return bad(e),
    };
    let t = {
        let mut a = st.audio.lock().unwrap();
        a.set_run_past_end(true);
        if start.was_playing {
            a.status()
        } else if let Some(from) = start.play_from {
            a.seek(from);
            a.play()
        } else {
            a.play_after(start.count_in_beats)
        }
    };
    st.studio.lock().unwrap().session.note_event(
        &Actor::human(),
        Source::Ui,
        "record_start",
        json!({ "start": start.start, "count_in_beats": start.count_in_beats, "pre_roll_from": start.play_from }),
    );
    st.broadcast(&transport_msg(t));
    answer(&st)
}

/// Stops a recording (if one runs) and lands it; returns the ids it created.
pub fn finish_recording(st: &AppState) -> Result<Vec<Id>, String> {
    let rec = st.io.live.stop_recording().map_err(|e| e.to_string())?;
    if rec.commands.is_empty() {
        return Ok(Vec::new());
    }
    let me = Actor::human();
    let created = {
        let mut studio = st.studio.lock().unwrap();
        let outcomes = studio
            .session
            .execute_batch(&me, Source::Ui, rec.commands)
            .map_err(|e| e.to_string())?;
        let created: Vec<Id> = outcomes.into_iter().flat_map(|o| o.created).collect();
        let mut detail = rec.detail;
        detail["created"] = json!(created);
        studio
            .session
            .note_event(&me, Source::Ui, "recording", detail);
        created
    };
    st.changed();
    Ok(created)
}

async fn record_stop(State(st): State<AppState>) -> Response {
    let created = match finish_recording(&st) {
        Ok(c) => c,
        Err(e) => return bad(e),
    };
    let t = st.audio.lock().unwrap().stop();
    st.broadcast(&transport_msg(t));
    let msg = st.io.status_msg();
    st.broadcast(&msg);
    Json(json!({ "status": st.io.live.status(), "created": created })).into_response()
}

#[derive(Deserialize, Default)]
struct CaptureBody {
    track: Option<Id>,
    start: Option<Beats>,
}

async fn capture(State(st): State<AppState>, body: Option<Json<CaptureBody>>) -> Response {
    let b = body.map(|Json(b)| b).unwrap_or_default();
    let cap = match st.io.live.capture(b.track, b.start) {
        Ok(Some(c)) => c,
        Ok(None) => return bad("nothing to capture: play something first"),
        Err(e) => return bad(e),
    };
    let notes = cap.detail["midi"]["notes"].clone();
    let me = Actor::human();
    let created = {
        let mut studio = st.studio.lock().unwrap();
        let outcomes = match studio.session.execute_batch(&me, Source::Ui, cap.commands) {
            Ok(o) => o,
            Err(e) => return bad(e),
        };
        let created: Vec<Id> = outcomes.into_iter().flat_map(|o| o.created).collect();
        let mut detail = cap.detail;
        detail["created"] = json!(created);
        studio
            .session
            .note_event(&me, Source::Ui, "recording", detail);
        created
    };
    st.changed();
    let msg = st.io.status_msg();
    st.broadcast(&msg);
    Json(json!({ "status": st.io.live.status(), "created": created, "notes": notes }))
        .into_response()
}

#[derive(Deserialize)]
struct NoteBody {
    pitch: u8,
    #[serde(default = "full")]
    velocity: f32,
    on: bool,
    track: Option<Id>,
}

fn full() -> f32 {
    0.8
}

async fn note(State(st): State<AppState>, Json(b): Json<NoteBody>) -> Response {
    if b.pitch > 127 || !b.velocity.is_finite() {
        return bad("pitch 0..127, velocity 0..1");
    }
    st.io.live.note(b.pitch, b.velocity, b.on, b.track);
    Json(json!({})).into_response()
}

#[derive(Deserialize)]
struct LearnBody {
    target: MappingTarget,
}

async fn learn(State(st): State<AppState>, Json(b): Json<LearnBody>) -> Response {
    match st.io.live.learn(Some(b.target)) {
        Ok(()) => answer(&st),
        Err(e) => bad(e),
    }
}

async fn learn_cancel(State(st): State<AppState>, _: Option<Json<Value>>) -> Response {
    let _ = st.io.live.learn(None);
    answer(&st)
}

#[derive(Deserialize)]
struct StepBody {
    clip: Option<Id>,
    cursor: Option<Beats>,
    step: Option<Beats>,
    gate: Option<f64>,
}

async fn step(State(st): State<AppState>, Json(b): Json<StepBody>) -> Response {
    let was = st.io.live.status().step_input;
    let input = b.clip.map(|clip| studio_io::StepInput {
        clip,
        cursor: b
            .cursor
            .or(was.filter(|w| w.clip == clip).map(|w| w.cursor))
            .unwrap_or(0.0),
        step: b.step.or(was.map(|w| w.step)).unwrap_or(0.25),
        gate: b.gate.or(was.map(|w| w.gate)).unwrap_or(1.0),
    });
    match st.io.live.set_step_input(input) {
        Ok(()) => answer(&st),
        Err(e) => bad(e),
    }
}

#[derive(Deserialize)]
struct StepsBody {
    steps: i32,
}

async fn step_advance(State(st): State<AppState>, Json(b): Json<StepsBody>) -> Response {
    match st.io.live.step_advance(b.steps) {
        Ok(()) => answer(&st),
        Err(e) => bad(e),
    }
}
