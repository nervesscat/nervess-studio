//! The transport: play/stop/seek and the playhead the UI follows.
//!
//! Until the realtime engine drives it, the playhead advances by wall clock at the project's
//! tempo, wrapping inside the loop region. [`run`] pushes `{type:"transport"}` (~30/s) and
//! `{type:"meters"}` (~20/s) to every socket while playing.

use crate::state::AppState;
use serde::Serialize;
use serde_json::{json, Value};
use std::time::{Duration, Instant};
use studio_core::{Beats, Project};

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct TransportStatus {
    pub playing: bool,
    pub position_beats: Beats,
}

/// What the transport needs from the project: read under the studio lock, used outside it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Timing {
    pub tempo_bpm: f64,
    pub loop_region: Option<(Beats, Beats)>,
}

impl Timing {
    pub fn of(p: &Project) -> Self {
        Self {
            tempo_bpm: p.tempo_bpm,
            loop_region: p.loop_region,
        }
    }
}

pub struct Transport {
    playing: bool,
    /// The position at `since` while playing; the position itself while stopped.
    anchor: Beats,
    since: Instant,
    /// Tempo the anchor was taken at, so a tempo change re-anchors instead of jumping.
    tempo: f64,
}

impl Default for Transport {
    fn default() -> Self {
        Self::new()
    }
}

impl Transport {
    pub fn new() -> Self {
        Self {
            playing: false,
            anchor: 0.0,
            since: Instant::now(),
            tempo: 120.0,
        }
    }

    pub fn status(&mut self, t: Timing) -> TransportStatus {
        self.status_at(t, Instant::now())
    }

    pub fn play(&mut self, t: Timing) -> TransportStatus {
        self.play_at(t, Instant::now())
    }

    pub fn stop(&mut self, t: Timing) -> TransportStatus {
        self.stop_at(t, Instant::now())
    }

    pub fn seek(&mut self, t: Timing, beats: Beats) -> TransportStatus {
        self.seek_at(t, beats, Instant::now())
    }

    pub fn toggle(&mut self, t: Timing) -> TransportStatus {
        if self.playing {
            self.stop(t)
        } else {
            self.play(t)
        }
    }

    pub fn is_playing(&self) -> bool {
        self.playing
    }

    fn status_at(&mut self, t: Timing, now: Instant) -> TransportStatus {
        if self.playing {
            let elapsed = now.saturating_duration_since(self.since).as_secs_f64();
            let mut pos = self.anchor + elapsed * self.tempo / 60.0;
            if let Some((a, b)) = t.loop_region.filter(|(a, b)| b > a) {
                if self.anchor < b && pos >= b {
                    pos = a + (pos - a).rem_euclid(b - a);
                }
            }
            // Re-anchor every time: keeps the loop wrap and tempo changes exact.
            self.anchor = pos;
            self.since = now;
            self.tempo = t.tempo_bpm.max(1.0);
        }
        TransportStatus {
            playing: self.playing,
            position_beats: self.anchor,
        }
    }

    fn play_at(&mut self, t: Timing, now: Instant) -> TransportStatus {
        if !self.playing {
            self.playing = true;
            self.since = now;
            self.tempo = t.tempo_bpm.max(1.0);
        }
        self.status_at(t, now)
    }

    fn stop_at(&mut self, t: Timing, now: Instant) -> TransportStatus {
        let s = self.status_at(t, now);
        self.playing = false;
        TransportStatus {
            playing: false,
            ..s
        }
    }

    fn seek_at(&mut self, t: Timing, beats: Beats, now: Instant) -> TransportStatus {
        self.anchor = beats.max(0.0);
        self.since = now;
        self.tempo = t.tempo_bpm.max(1.0);
        self.status_at(t, now)
    }
}

pub fn transport_msg(s: TransportStatus) -> Value {
    json!({ "type": "transport", "playing": s.playing, "position_beats": s.position_beats })
}

/// Pushes transport and meter messages to the sockets while playing.
pub async fn run(st: AppState) {
    let mut transport_tick = tokio::time::interval(Duration::from_millis(33));
    let mut meter_tick = tokio::time::interval(Duration::from_millis(50));
    transport_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    meter_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            _ = transport_tick.tick() => {
                if !st.transport.lock().unwrap().is_playing() {
                    continue;
                }
                let timing = Timing::of(st.studio.lock().unwrap().session.project());
                let s = st.transport.lock().unwrap().status(timing);
                if s.playing {
                    st.broadcast(&transport_msg(s));
                }
            }
            _ = meter_tick.tick() => {
                if !st.transport.lock().unwrap().is_playing() {
                    continue;
                }
                let msg = meters_msg(&st);
                st.broadcast(&msg);
            }
        }
    }
}

/// Linear peaks per track and master since the last message. The wall-clock transport makes
/// no sound, so these are silent until the realtime engine reports real levels.
fn meters_msg(st: &AppState) -> Value {
    let studio = st.studio.lock().unwrap();
    let tracks: serde_json::Map<String, Value> = studio
        .session
        .project()
        .tracks
        .iter()
        .map(|t| (t.id.to_string(), json!([0.0, 0.0])))
        .collect();
    json!({ "type": "meters", "tracks": tracks, "master": [0.0, 0.0] })
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: Timing = Timing {
        tempo_bpm: 120.0,
        loop_region: None,
    };

    #[test]
    fn advances_by_tempo_and_stops_in_place() {
        let mut tr = Transport::new();
        let t0 = Instant::now();
        tr.play_at(T, t0);
        let s = tr.status_at(T, t0 + Duration::from_secs(1));
        assert!(s.playing);
        assert!((s.position_beats - 2.0).abs() < 1e-9);
        let s = tr.stop_at(T, t0 + Duration::from_secs(2));
        assert!(!s.playing);
        assert!((s.position_beats - 4.0).abs() < 1e-9);
        let s = tr.status_at(T, t0 + Duration::from_secs(5));
        assert!((s.position_beats - 4.0).abs() < 1e-9);
    }

    #[test]
    fn wraps_in_the_loop_and_follows_tempo_changes() {
        let looped = Timing {
            loop_region: Some((4.0, 8.0)),
            ..T
        };
        let mut tr = Transport::new();
        let t0 = Instant::now();
        tr.seek_at(looped, 6.0, t0);
        tr.play_at(looped, t0);
        // 3 s at 120 bpm = 6 beats: 6 → 12, which wraps into [4, 8) as 4.
        let s = tr.status_at(looped, t0 + Duration::from_secs(3));
        assert!((s.position_beats - 4.0).abs() < 1e-9, "{s:?}");
        let fast = Timing {
            tempo_bpm: 240.0,
            ..T
        };
        let s = tr.status_at(fast, t0 + Duration::from_secs(4));
        // The second at 120 bpm (anchored before the change) adds 2 beats: 4 → 6.
        assert!((s.position_beats - 6.0).abs() < 1e-9, "{s:?}");
        let s = tr.status_at(fast, t0 + Duration::from_secs(5));
        assert!((s.position_beats - 10.0).abs() < 1e-9, "{s:?}");
    }
}
