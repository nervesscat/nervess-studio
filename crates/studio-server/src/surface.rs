//! Controller buttons in the studio: what a hardware controller's transport and editing
//! buttons (`studio_io::controllers::TransportAction`) do. Play, stop and record behave like
//! the UI's buttons (logged the same way); loop, metronome and markers are commands; undo and
//! redo go through the session.

use crate::state::AppState;
use crate::transport::transport_msg;
use serde_json::json;
use studio_core::{Actor, Command, Source};
use studio_io::controllers::TransportAction;

fn run(st: &AppState, command: Command) {
    let ok = st
        .studio
        .lock()
        .unwrap()
        .session
        .execute(&Actor::human(), Source::Ui, command)
        .is_ok();
    if ok {
        st.changed();
    }
}

fn note(st: &AppState, what: &str, detail: serde_json::Value) {
    st.studio
        .lock()
        .unwrap()
        .session
        .note_event(&Actor::human(), Source::Ui, what, detail);
}

fn stop_recording(st: &AppState) {
    if st.io.live.is_recording() {
        if let Err(e) = crate::routes::io::finish_recording(st) {
            eprintln!("recording: {e}");
        }
        st.broadcast(&st.io.status_msg());
    }
}

/// Carries out a controller button.
pub fn transport(st: &AppState, action: TransportAction) {
    let me = Actor::human();
    let project = st.studio.lock().unwrap().session.project().clone();
    let bar = project.time_signature.0.max(1) as f64 * 4.0 / project.time_signature.1.max(1) as f64;
    let status = st.audio.lock().unwrap().status();
    let pos = status.position_beats.max(0.0);
    let seek = |beats: f64| {
        let t = st.audio.lock().unwrap().seek(beats.max(0.0));
        st.broadcast(&transport_msg(t));
    };
    match action {
        TransportAction::Play => {
            if !status.playing {
                let t = st.audio.lock().unwrap().play();
                note(
                    st,
                    "play",
                    json!({ "position_beats": t.position_beats, "loop_region": project.loop_region, "from": "controller" }),
                );
                st.broadcast(&transport_msg(t));
            }
        }
        TransportAction::Stop => {
            stop_recording(st);
            let t = st.audio.lock().unwrap().stop();
            if status.playing {
                note(
                    st,
                    "stop",
                    json!({ "position_beats": t.position_beats, "from": "controller" }),
                );
            }
            st.broadcast(&transport_msg(t));
        }
        TransportAction::Record => {
            if st.io.live.is_recording() {
                stop_recording(st);
                return;
            }
            match st.io.live.start_recording() {
                Ok(start) => {
                    let t = {
                        let mut a = st.audio.lock().unwrap();
                        a.set_run_past_end(true);
                        if start.was_playing {
                            a.status()
                        } else {
                            a.play_after(start.count_in_beats)
                        }
                    };
                    note(
                        st,
                        "record_start",
                        json!({ "start": start.start, "count_in_beats": start.count_in_beats, "from": "controller" }),
                    );
                    st.broadcast(&transport_msg(t));
                    st.broadcast(&st.io.status_msg());
                }
                Err(e) => eprintln!("record: {e}"),
            }
        }
        TransportAction::Rewind => seek((pos / bar).ceil() * bar - bar),
        TransportAction::Forward => seek((pos / bar).floor() * bar + bar),
        TransportAction::ToggleLoop => {
            let region = match project.loop_region {
                Some(_) => None,
                // Four bars from the bar the playhead is in.
                None => {
                    let start = (pos / bar).floor() * bar;
                    Some((start, start + 4.0 * bar))
                }
            };
            run(st, Command::SetLoopRegion { region });
        }
        TransportAction::ToggleMetronome => {
            let mut metronome = project.metronome.clone();
            metronome.enabled = !metronome.enabled;
            run(st, Command::SetMetronome { metronome });
        }
        TransportAction::Undo | TransportAction::Redo => {
            {
                let mut s = st.studio.lock().unwrap();
                if action == TransportAction::Undo {
                    s.session.undo(&me, Source::Ui);
                } else {
                    s.session.redo(&me, Source::Ui);
                }
            }
            st.changed();
        }
        TransportAction::MarkerSet => run(
            st,
            Command::AddMarker {
                beat: pos,
                name: None,
                color: None,
            },
        ),
        TransportAction::MarkerPrev => {
            // A little before the playhead, so pressing again while playing goes further back.
            let target = project
                .markers
                .iter()
                .rev()
                .find(|m| m.beat < pos - 0.25)
                .map_or(0.0, |m| m.beat);
            seek(target);
        }
        // A quarter of a beat per step of the jog wheel.
        TransportAction::Jog(steps) => seek(pos + steps as f64 * 0.25),
        TransportAction::MarkerNext => {
            if let Some(m) = project.markers.iter().find(|m| m.beat > pos + 1e-6) {
                seek(m.beat);
            }
        }
    }
}
