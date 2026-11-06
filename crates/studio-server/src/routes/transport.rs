//! `POST /api/transport {action: "play"|"stop"|"seek"|"toggle", beats?}` → `{playing, position_beats}`.
//! Every change is also pushed to the sockets; play (with the loop region, if
//! any) and stop are logged as taste events.

use super::error;
use crate::state::AppState;
use crate::transport::{transport_msg, Timing};
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;
use studio_core::{Actor, Source};

pub fn router() -> Router<AppState> {
    Router::new().route("/api/transport", post(post_transport).get(get_transport))
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum TransportAction {
    Play,
    Stop,
    Seek,
    Toggle,
}

#[derive(Deserialize)]
struct TransportBody {
    action: TransportAction,
    beats: Option<f64>,
}

async fn get_transport(State(st): State<AppState>) -> Response {
    let timing = Timing::of(st.studio.lock().unwrap().session.project());
    let s = st.transport.lock().unwrap().status(timing);
    Json(s).into_response()
}

async fn post_transport(State(st): State<AppState>, Json(body): Json<TransportBody>) -> Response {
    // Stopping the transport stops a recording first (it reads the position it stops at).
    let stopping = match body.action {
        TransportAction::Stop => true,
        TransportAction::Toggle => st.transport.lock().unwrap().is_playing(),
        _ => false,
    };
    if stopping && st.io.live.is_recording() {
        if let Err(e) = super::io::finish_recording(&st) {
            return error(StatusCode::BAD_REQUEST, e);
        }
        st.broadcast(&st.io.status_msg());
    }
    let timing = Timing::of(st.studio.lock().unwrap().session.project());
    let (before, after) = {
        let mut t = st.transport.lock().unwrap();
        let before = t.is_playing();
        let after = match body.action {
            TransportAction::Play => t.play(timing),
            TransportAction::Stop => t.stop(timing),
            TransportAction::Toggle => t.toggle(timing),
            TransportAction::Seek => match body.beats.filter(|b| b.is_finite()) {
                Some(b) => t.seek(timing, b),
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
