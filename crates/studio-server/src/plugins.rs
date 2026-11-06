//! Hosted plugins in the running studio: their main thread, and what happens inside them
//! turned into project commands.
//!
//! [`spawn`] starts the plugins' own main thread ([`live::start_main_thread`]: callbacks,
//! restarts, timers and editor windows, all on one thread as plugins expect) and a recorder
//! thread. About 30 times a second the recorder turns parameters the user moved in a plugin's
//! own editor into `SetParams` commands: a sweep of one plugin's knobs makes one undo step (a
//! gesture), logged as the human's edit from the UI like any other. Every couple of seconds
//! (and on [`flush_states`], before a save) plugin state that changed is stored in the
//! device's data with `SetDeviceData`, so projects reopen with the sound the user dialled in.

use crate::state::{AppState, Shared, Studio};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use studio_core::{Actor, Command, Id, Source};
use studio_host::live::{self, ParamEdit};

/// How often editor edits are collected.
const TICK: Duration = Duration::from_millis(33);
/// How often plugin states are checked for changes (saving a state can be slow).
const STATE_EVERY: Duration = Duration::from_secs(2);

/// Starts the plugins' main thread and the recorder. The recorder stops by itself once the
/// studio is gone.
pub fn spawn(state: &AppState) -> std::thread::JoinHandle<()> {
    live::start_main_thread();
    let studio = Arc::downgrade(&state.studio);
    let audio = Arc::downgrade(&state.audio);
    let io = Arc::downgrade(&state.io);
    let changes = state.changes.clone();
    let live_tx = state.live.clone();
    let ui_dir = state.ui_dir.clone();
    std::thread::Builder::new()
        .name("plugin-edits".into())
        .spawn(move || {
            let mut states_at = Instant::now();
            loop {
                std::thread::sleep(TICK);
                let (Some(studio), Some(audio), Some(io)) =
                    (studio.upgrade(), audio.upgrade(), io.upgrade())
                else {
                    return;
                };
                let st = AppState {
                    studio,
                    audio,
                    io,
                    changes: changes.clone(),
                    live: live_tx.clone(),
                    ui_dir: ui_dir.clone(),
                };
                let mut changed = apply_edits(&st.studio, live::take_param_edits());
                if states_at.elapsed() >= STATE_EVERY {
                    states_at = Instant::now();
                    changed |= apply_states(&st.studio, live::take_states());
                }
                if changed {
                    st.changed();
                }
            }
        })
        .expect("spawn the plugin edit recorder")
}

/// Stores plugin states that changed (call before saving the project). Returns whether the
/// project changed; the caller then calls [`AppState::changed`].
pub fn flush_states(studio: &Shared<Studio>) -> bool {
    apply_states(studio, live::take_states())
}

fn gesture(device: Id) -> String {
    format!("plugin-editor:{device}")
}

/// Turns editor edits into one `SetParams` per device, as the human's gesture. Edits of
/// devices no longer in the project (an instance being torn down) are dropped. Returns
/// whether the project changed.
fn apply_edits(studio: &Shared<Studio>, edits: Vec<ParamEdit>) -> bool {
    if edits.is_empty() {
        return false;
    }
    let mut by_device: BTreeMap<Id, BTreeMap<String, f32>> = BTreeMap::new();
    for e in edits {
        by_device.entry(e.tag).or_default().insert(e.param, e.value);
    }
    let mut s = studio.lock().unwrap();
    let mut changed = false;
    for (device, mut params) in by_device {
        let Some(d) = s.session.project().device(device) else {
            continue;
        };
        // Only what actually moved: a plugin may echo back values the studio just sent it.
        params.retain(|k, v| d.params.get(k) != Some(v));
        if params.is_empty() {
            continue;
        }
        let cmd = Command::SetParams { device, params };
        changed |= s
            .session
            .execute_gesture(&Actor::human(), Source::Ui, cmd, &gesture(device))
            .is_ok();
    }
    changed
}

/// Stores changed plugin states in their devices' data. Not an undo step of its own worth
/// speaking of, but a command all the same, so the log and the saved project agree.
fn apply_states(studio: &Shared<Studio>, states: Vec<(u64, String, String)>) -> bool {
    let mut s = studio.lock().unwrap();
    let mut changed = false;
    for (device, key, value) in states {
        let Some(d) = s.session.project().device(device) else {
            continue;
        };
        if d.data.get(&key) == Some(&value) {
            continue;
        }
        let cmd = Command::SetDeviceData { device, key, value };
        changed |= s
            .session
            .execute_gesture(&Actor::human(), Source::Ui, cmd, &gesture(device))
            .is_ok();
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_core::{Project, Session};

    fn studio_with_device() -> (Shared<Studio>, Id) {
        let mut session = Session::new(Project::default());
        let human = Actor::human();
        let track = session
            .execute(
                &human,
                Source::Ui,
                Command::AddTrack {
                    name: "Synth".into(),
                    kind: studio_core::TrackKind::Instrument,
                    color: None,
                    index: None,
                },
            )
            .unwrap()
            .created[0];
        let device = session
            .execute(
                &human,
                Source::Ui,
                Command::SetInstrument {
                    track,
                    kind: "synth.basic".into(),
                    name: None,
                },
            )
            .unwrap()
            .created[0];
        (
            Shared::new(Studio::new(session, std::env::temp_dir())),
            device,
        )
    }

    fn edit(tag: Id, param: &str, value: f32) -> ParamEdit {
        ParamEdit {
            tag,
            kind: "clap:test".into(),
            param: param.into(),
            value,
        }
    }

    #[test]
    fn editor_edits_become_one_undo_step_per_sweep() {
        let (studio, device) = studio_with_device();
        let rev = studio.lock().unwrap().session.revision();
        assert!(apply_edits(&studio, vec![edit(device, "cutoff", 0.25)]));
        assert!(apply_edits(
            &studio,
            vec![edit(device, "cutoff", 0.5), edit(device, "res", 0.1)]
        ));
        // The same values again, or a device that is gone: nothing to do.
        assert!(!apply_edits(&studio, vec![edit(device, "cutoff", 0.5)]));
        assert!(!apply_edits(&studio, vec![edit(9999, "cutoff", 0.5)]));
        let mut s = studio.lock().unwrap();
        let d = s.session.project().device(device).unwrap();
        assert_eq!(d.params.get("cutoff"), Some(&0.5));
        assert_eq!(d.params.get("res"), Some(&0.1));
        assert_eq!(s.session.revision(), rev + 2);
        assert!(s.session.undo(&Actor::human(), Source::Ui));
        let d = s.session.project().device(device).unwrap();
        assert_eq!(
            d.params.get("cutoff"),
            None,
            "one undo takes back the sweep"
        );
    }

    #[test]
    fn changed_states_go_to_device_data() {
        let (studio, device) = studio_with_device();
        let state = |v: &str| vec![(device, "clap_state".to_string(), v.to_string())];
        assert!(apply_states(&studio, state("AAAA")));
        assert!(!apply_states(&studio, state("AAAA")), "unchanged");
        assert!(!apply_states(&studio, vec![(4242, "k".into(), "v".into())]));
        let s = studio.lock().unwrap();
        let d = s.session.project().device(device).unwrap();
        assert_eq!(d.data.get("clap_state").map(String::as_str), Some("AAAA"));
    }
}
