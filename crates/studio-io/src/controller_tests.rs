//! Live with controller scripts: a nanoKONTROL2 and an MPK mini on fake ports.

use crate::controllers::TransportAction;
use crate::fake::{FakeAudio, FakeMidi};
use crate::*;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use studio_core::{Actor, Command, Id, MappingTarget, Project, Session, Source, TrackKind};

struct Still;

impl Clock for Still {
    fn now(&self) -> ClockReading {
        ClockReading {
            playing: false,
            counting_in: false,
            position_beats: 0.0,
        }
    }
}

type Played = Arc<Mutex<Vec<(Id, u8, bool)>>>;

struct Sink(Played);

impl NoteSink for Sink {
    fn note_on(&mut self, track: Id, pitch: u8, _: f32) {
        self.0.lock().unwrap().push((track, pitch, true));
    }
    fn note_off(&mut self, track: Id, pitch: u8) {
        self.0.lock().unwrap().push((track, pitch, false));
    }
}

const NANO: &str = "nanoKONTROL2 MIDI 1";
const MPK: &str = "MPK mini 3";

struct Rig {
    live: Live,
    events: Receiver<LiveEvent>,
    midi: FakeMidi,
    played: Played,
    session: Session,
    lead: Id,
    synth: Id,
    drums: Id,
}

fn run(s: &mut Session, c: Command) -> Vec<Id> {
    s.execute(&Actor::human(), Source::Ui, c).unwrap().created
}

fn rig() -> Rig {
    let midi = FakeMidi::with_ports(&[NANO, MPK]);
    let played: Played = Arc::default();
    let (live, events) = Live::new(LiveConfig {
        midi: Box::new(midi.clone()),
        audio: Box::new(FakeAudio::new("Mic", 2, 48_000)),
        notes: Box::new(Sink(played.clone())),
        clock: Arc::new(Still),
        devices: Box::new(studio_engine::device_info),
        recordings_dir: std::env::temp_dir(),
        hardware: false,
    });
    let mut session = Session::new(Project::default());
    let mut ids = Vec::new();
    for (name, kind) in [("Lead", "synth.basic"), ("Drums", "synth.drums")] {
        let t = run(
            &mut session,
            Command::AddTrack {
                name: name.into(),
                kind: TrackKind::Instrument,
                color: None,
                index: None,
            },
        )[0];
        let d = run(
            &mut session,
            Command::SetInstrument {
                track: t,
                kind: kind.into(),
                name: None,
            },
        )[0];
        ids.push((t, d));
    }
    live.set_project(session.project());
    live.connect_midi(NANO).unwrap();
    live.connect_midi(MPK).unwrap();
    Rig {
        live,
        events,
        midi,
        played,
        session,
        lead: ids[0].0,
        synth: ids[0].1,
        drums: ids[1].0,
    }
}

impl Rig {
    /// Runs what live input asked for, as the studio does; returns the transport actions.
    fn pump(&mut self) -> Vec<TransportAction> {
        let mut transport = Vec::new();
        while let Ok(e) = self.events.try_recv() {
            match e {
                LiveEvent::Control { command, gesture } => {
                    self.session
                        .execute_gesture(&Actor::human(), Source::Ui, command, &gesture)
                        .unwrap();
                }
                LiveEvent::Learned { command } => {
                    run(&mut self.session, command);
                }
                LiveEvent::Transport(t) => transport.push(t),
                _ => {}
            }
        }
        self.live.set_project(self.session.project());
        transport
    }

    fn send(&mut self, port: &str, bytes: &[u8]) -> Vec<TransportAction> {
        assert!(self.midi.send(port, bytes));
        self.pump()
    }
}

#[test]
fn controllers_get_their_scripts_and_knobs_follow_the_focused_device() {
    let mut r = rig();
    r.pump();
    let st = r.live.controllers();
    let scripts: Vec<_> = st
        .controllers
        .iter()
        .map(|c| (c.port.as_str(), c.script.as_deref()))
        .collect();
    assert_eq!(
        scripts,
        vec![
            (MPK, Some("akai.mpk-mini")),
            (NANO, Some("korg.nanokontrol2"))
        ]
    );
    // Select the lead's synth in the UI: the MPK's first knob turns its first parameter.
    r.live.set_focus(None, Some(r.synth));
    let first = studio_engine::device_info("synth.basic").unwrap().params[0].clone();
    for v in 0..=127 {
        r.send(MPK, &[0xb0, 70, v]);
    }
    let value = r.session.project().device(r.synth).unwrap().params[first.id];
    assert!((value - first.max).abs() < 1e-3, "{value}");
    let st = r.live.controllers();
    assert_eq!(st.focus.track, Some(r.lead));
    assert_eq!(
        st.controllers[0].view.as_ref().unwrap().knobs[0].label,
        first.name
    );
    // The swept knob follows its value.
    let view = st.controllers[0].view.clone().unwrap();
    assert!(view.knobs[0].following);
    assert_eq!(view.takeover, crate::controllers::Takeover::Pickup);
    r.live
        .set_takeover(MPK, Some(crate::controllers::Takeover::Jump));
    let view = r.live.controllers().controllers[0].view.clone().unwrap();
    assert_eq!(view.takeover, crate::controllers::Takeover::Jump);
    assert!(view.knobs.iter().all(|k| k.following));
    r.live.set_takeover(MPK, None);
    // The nanoKONTROL's transport comes back for the studio to run.
    assert_eq!(r.send(NANO, &[0xb0, 41, 127]), vec![TransportAction::Play]);
    assert!(r.send(NANO, &[0xb0, 41, 0]).is_empty());
}

#[test]
fn pads_play_the_drums_keys_play_as_before_and_learned_mappings_win() {
    let mut r = rig();
    r.live.set_focus(Some(r.lead), None);
    // A pad goes to the drum track even with the lead focused; a key goes to the lead.
    r.send(MPK, &[0x99, 36, 100]);
    r.send(MPK, &[0x89, 36, 0]);
    r.send(MPK, &[0x90, 60, 100]);
    assert_eq!(
        *r.played.lock().unwrap(),
        vec![
            (r.drums, 36, true),
            (r.drums, 36, false),
            (r.lead, 60, true)
        ]
    );
    // MIDI learn takes the nanoKONTROL's fader 1 away from its script ...
    r.live.learn(Some(MappingTarget::Tempo)).unwrap();
    r.send(NANO, &[0xb0, 0, 10]);
    assert_eq!(r.session.project().midi_mappings.len(), 1);
    r.send(NANO, &[0xb0, 0, 127]);
    assert_eq!(r.session.project().tempo_bpm, 240.0);
    assert_eq!(
        r.session.project().track(r.lead).unwrap().bus.volume_db,
        0.0
    );
    // ... and choosing no script makes the nanoKONTROL plain MIDI.
    r.live.assign_controller(NANO, Some(None)).unwrap();
    assert!(r.send(NANO, &[0xb0, 41, 127]).is_empty());
    assert!(r
        .live
        .assign_controller(NANO, Some(Some("nope".into())))
        .is_err());
    r.live.assign_controller(NANO, None).unwrap();
    assert_eq!(r.send(NANO, &[0xb0, 42, 127]), vec![TransportAction::Stop]);
}

#[test]
fn controllers_light_their_buttons_and_only_what_changed_goes_out() {
    let mut r = rig();
    let out = crate::fake::FakeMidiOut::new(&[NANO, "Elsewhere"]);
    r.live.set_midi_outputs(Box::new(out.clone()));
    // On connecting, the nanoKONTROL's lights are all set once (it has LEDs; the MPK has no
    // output here).
    let first = out.take(NANO);
    assert!(
        first.contains(&vec![0xb0, 42, 127]),
        "stop is lit while stopped"
    );
    assert!(first.contains(&vec![0xb0, 48, 0]), "mute 1 dark");
    assert!(out.take("Elsewhere").is_empty());
    // Muting the lead from the controller lights M 1, and nothing else changes.
    r.send(NANO, &[0xb0, 48, 127]);
    assert!(r.session.project().track(r.lead).unwrap().mute);
    assert_eq!(out.take(NANO), vec![vec![0xb0, 48, 127]]);
    r.live.refresh_feedback();
    assert!(out.take(NANO).is_empty());
    // Selecting the drums lights its select... the nanoKONTROL has no select row: nothing.
    r.live.set_focus(Some(r.drums), None);
    assert!(out.take(NANO).is_empty());
}

#[test]
fn velocity_curves_shape_keys_and_pads_per_controller() {
    struct Loud(Arc<Mutex<Vec<f32>>>);
    impl NoteSink for Loud {
        fn note_on(&mut self, _: Id, _: u8, velocity: f32) {
            self.0.lock().unwrap().push(velocity);
        }
        fn note_off(&mut self, _: Id, _: u8) {}
    }
    let mut r = rig();
    let heard: Arc<Mutex<Vec<f32>>> = Arc::default();
    r.live.set_note_sink(Box::new(Loud(heard.clone())));
    r.live.set_focus(Some(r.lead), None);
    r.send(MPK, &[0x90, 60, 64]);
    r.live
        .set_velocity_curve(MPK, Some(crate::controllers::VelocityCurve::Fixed(127)));
    r.send(MPK, &[0x90, 62, 20]);
    r.send(MPK, &[0x99, 36, 20]); // a pad too
    r.live
        .set_velocity_curve(MPK, Some(crate::controllers::VelocityCurve::Soft));
    r.send(MPK, &[0x90, 64, 64]);
    let v = heard.lock().unwrap().clone();
    assert_eq!(v.len(), 4);
    assert!((v[0] - 64.0 / 127.0).abs() < 1e-6, "linear by default");
    assert_eq!((v[1], v[2]), (1.0, 1.0));
    assert!(v[3] > v[0]);
    assert_eq!(
        r.live.controllers().controllers[0].velocity,
        crate::controllers::VelocityCurve::Soft
    );
}
