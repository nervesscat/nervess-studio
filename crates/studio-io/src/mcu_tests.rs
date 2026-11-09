//! Live with a Mackie Control surface on fake ports: faders, V-pots, buttons and the
//! displays, both ways.

use crate::controllers::TransportAction;
use crate::fake::FakeMidiOut;
use crate::fake::{FakeAudio, FakeMidi};
use crate::mackie;
use crate::*;
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use studio_core::{Actor, Command, Id, Project, Session, Source, TrackKind};

const IN: &str = "X-Touch MIDI In";
const OUT: &str = "X-Touch MIDI Out";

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

struct Rig {
    live: Live,
    events: Receiver<LiveEvent>,
    midi: FakeMidi,
    out: FakeMidiOut,
    session: Session,
    lead: Id,
    synth: Id,
}

fn run(s: &mut Session, c: Command) -> Vec<Id> {
    s.execute(&Actor::human(), Source::Ui, c).unwrap().created
}

fn rig() -> Rig {
    let midi = FakeMidi::with_ports(&[IN]);
    let out = FakeMidiOut::new(&[OUT]);
    let (live, events) = Live::new(LiveConfig {
        midi: Box::new(midi.clone()),
        audio: Box::new(FakeAudio::new("Mic", 2, 48_000)),
        notes: Box::new(NoNotes),
        clock: Arc::new(Still),
        devices: Box::new(studio_engine::device_info),
        recordings_dir: std::env::temp_dir(),
        hardware: false,
    });
    let mut session = Session::new(Project::default());
    let lead = run(
        &mut session,
        Command::AddTrack {
            name: "Lead".into(),
            kind: TrackKind::Instrument,
            color: None,
            index: None,
        },
    )[0];
    let synth = run(
        &mut session,
        Command::SetInstrument {
            track: lead,
            kind: "synth.basic".into(),
            name: None,
        },
    )[0];
    live.set_project(session.project());
    live.set_midi_outputs(Box::new(out.clone()));
    live.connect_midi(IN).unwrap();
    Rig {
        live,
        events,
        midi,
        out,
        session,
        lead,
        synth,
    }
}

impl Rig {
    fn send(&mut self, bytes: &[u8]) -> Vec<TransportAction> {
        assert!(self.midi.send(IN, bytes));
        let mut transport = Vec::new();
        while let Ok(e) = self.events.try_recv() {
            match e {
                LiveEvent::Control { command, gesture } => {
                    self.session
                        .execute_gesture(&Actor::human(), Source::Ui, command, &gesture)
                        .unwrap();
                }
                LiveEvent::Transport(t) => transport.push(t),
                _ => {}
            }
        }
        self.live.set_project(self.session.project());
        transport
    }

    fn sent(&self) -> Vec<Vec<u8>> {
        self.out.take(OUT)
    }
}

#[test]
fn a_mackie_surface_shows_the_tracks_and_its_faders_move_them() {
    let mut r = rig();
    assert_eq!(
        r.live.controllers().controllers[0].script.as_deref(),
        Some("mackie.control")
    );
    // On connecting: the scribble strip names the track, the fader goes to unity.
    let first = r.sent();
    assert!(first.contains(&mackie::scribble_strip(0, 0, "Lead")));
    let unity = mackie::fader(0, mackie::unit_to_fader(0.75)).to_vec();
    assert!(first.contains(&unity), "fader 1 at unity");
    // Touch fader 1 and move it to the top: the lead goes to +6 dB, and the surface is not sent
    // its own fader back while touched.
    r.send(&[0x90, 0x68, 0x7f]);
    let top = mackie::fader(0, 16383);
    r.send(&top);
    let vol = r.session.project().track(r.lead).unwrap().bus.volume_db;
    assert!((vol - 6.0).abs() < 1e-3, "{vol}");
    assert!(!r.sent().iter().any(|m| m[0] == 0xe0));
    // Let go: it gets its position.
    r.send(&[0x90, 0x68, 0x00]);
    assert!(r.sent().contains(&top.to_vec()));
    // Mute 1 mutes and lights; V-pot 1 pans and the strip shows it.
    r.send(&[0x90, 0x10, 0x7f]);
    assert!(r.session.project().track(r.lead).unwrap().mute);
    assert!(r.sent().contains(&vec![0x90, 0x10, 0x7f]));
    r.send(&[0xb0, 0x10, 0x45]); // V-pot 1, 5 steps counter-clockwise
    let pan = r.session.project().track(r.lead).unwrap().bus.pan;
    assert!((pan + 0.1).abs() < 1e-4, "{pan}");
    assert!(r.sent().contains(&mackie::scribble_strip(0, 1, "L10")));
}

#[test]
fn plugin_mode_turns_the_focused_device_and_buttons_run_the_transport() {
    let mut r = rig();
    r.live.set_focus(None, Some(r.synth));
    r.sent();
    // Plugin: the V-pots turn the synth's first page, the bottom line names the parameters.
    r.send(&[0x90, 0x2b, 0x7f]);
    let p = &studio_engine::device_info("synth.basic").unwrap().params[0];
    assert!(r.sent().contains(&mackie::scribble_strip(0, 1, p.name)));
    let before = r
        .session
        .project()
        .device(r.synth)
        .unwrap()
        .params
        .get(p.id)
        .copied()
        .unwrap_or(p.default);
    r.send(&[0xb0, 0x10, 0x05]);
    let after = r
        .session
        .project()
        .device(r.synth)
        .unwrap()
        .params
        .get(p.id)
        .copied()
        .unwrap_or(p.default);
    assert!(after != before || before == p.max, "{before} → {after}");
    // Transport and the jog wheel.
    assert_eq!(r.send(&[0x90, 0x5e, 0x7f]), vec![TransportAction::Play]);
    assert!(r.send(&[0x90, 0x5e, 0x00]).is_empty());
    assert_eq!(r.send(&[0xb0, 0x3c, 0x41]), vec![TransportAction::Jog(-1)]);
    // The handshake: a surface's challenge is answered.
    let serial = [1, 2, 3, 4, 5, 6, 7];
    let challenge = [10, 20, 30, 40];
    let mut query = vec![0xf0, 0x00, 0x00, 0x66, 0x14, 0x01];
    query.extend(serial);
    query.extend(challenge);
    query.push(0xf7);
    r.send(&query);
    let mut reply = vec![0xf0, 0x00, 0x00, 0x66, 0x14, 0x02];
    reply.extend(serial);
    reply.extend(mackie::challenge_response(challenge));
    reply.push(0xf7);
    assert!(r.sent().contains(&reply));
}

#[test]
fn an_extender_works_the_next_eight_tracks_and_writes_its_own_display() {
    const XT_IN: &str = "X-Touch Extender MIDI In";
    const XT_OUT: &str = "X-Touch Extender MIDI Out";
    let midi = FakeMidi::with_ports(&[IN, XT_IN]);
    let out = FakeMidiOut::new(&[OUT, XT_OUT]);
    let (live, events) = Live::new(LiveConfig {
        midi: Box::new(midi.clone()),
        audio: Box::new(FakeAudio::new("Mic", 2, 48_000)),
        notes: Box::new(NoNotes),
        clock: Arc::new(Still),
        devices: Box::new(studio_engine::device_info),
        recordings_dir: std::env::temp_dir(),
        hardware: false,
    });
    let mut session = Session::new(Project::default());
    let tracks: Vec<Id> = (1..=10)
        .map(|n| {
            run(
                &mut session,
                Command::AddTrack {
                    name: format!("T{n}"),
                    kind: TrackKind::Audio,
                    color: None,
                    index: None,
                },
            )[0]
        })
        .collect();
    live.set_project(session.project());
    live.set_midi_outputs(Box::new(out.clone()));
    live.connect_midi(IN).unwrap();
    live.connect_midi(XT_IN).unwrap();
    let scripts: Vec<_> = live
        .controllers()
        .controllers
        .into_iter()
        .map(|c| c.script)
        .collect();
    assert_eq!(
        scripts,
        // Sorted by port name.
        vec![
            Some("mackie.extender".into()),
            Some("mackie.control".into())
        ]
    );
    // The extender's first strip is track 9, on the extender's own display (unit 0x15).
    let xt = out.take(XT_OUT);
    assert!(xt.contains(&mackie::lcd_on(mackie::McuUnit::Extender, 0, "T9     ")));
    assert!(
        !xt.iter().any(|m| m[0] == 0xe8),
        "no master fader on an extender"
    );
    assert!(out.take(OUT).contains(&mackie::scribble_strip(0, 0, "T1")));
    // Its fader 1 moves track 9.
    assert!(midi.send(XT_IN, &mackie::fader(0, 16383)));
    while let Ok(e) = events.try_recv() {
        if let LiveEvent::Control { command, gesture } = e {
            session
                .execute_gesture(&Actor::human(), Source::Ui, command, &gesture)
                .unwrap();
        }
    }
    let p = session.project();
    assert!((p.track(tracks[8]).unwrap().bus.volume_db - 6.0).abs() < 1e-3);
    assert_eq!(p.track(tracks[0]).unwrap().bus.volume_db, 0.0);
}
