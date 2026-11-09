//! Live with a HUI surface on fake ports.

use crate::controllers::TransportAction;
use crate::fake::FakeMidiOut;
use crate::fake::{FakeAudio, FakeMidi};
use crate::hui::{self, HuiButton};
use crate::*;
use std::sync::Arc;
use studio_core::{Actor, Command, Project, Session, Source, TrackKind};

const PORT: &str = "Control Surface HUI";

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

/// A switch press or release as the surface sends it: zone select, then port.
fn switch(b: HuiButton, pressed: bool) -> [[u8; 3]; 2] {
    let (zone, port) = b.zone_port();
    [
        [0xb0, 0x0f, zone],
        [0xb0, 0x2f, port | (pressed as u8) << 6],
    ]
}

#[test]
fn a_hui_surface_moves_faders_switches_and_transport_and_shows_names() {
    let midi = FakeMidi::with_ports(&[PORT]);
    let out = FakeMidiOut::new(&[PORT]);
    let (live, events) = Live::new(LiveConfig {
        midi: Box::new(midi.clone()),
        audio: Box::new(FakeAudio::new("Mic", 2, 48_000)),
        notes: Box::new(NoNotes),
        clock: Arc::new(Still),
        devices: Box::new(studio_engine::device_info),
        recordings_dir: std::env::temp_dir(),
        hardware: false,
    });
    let me = Actor::human();
    let mut s = Session::new(Project::default());
    let t = s
        .execute(
            &me,
            Source::Ui,
            Command::AddTrack {
                name: "Bass".into(),
                kind: TrackKind::Instrument,
                color: None,
                index: None,
            },
        )
        .unwrap()
        .created[0];
    live.set_project(s.project());
    live.set_midi_outputs(Box::new(out.clone()));
    live.connect_midi(PORT).unwrap();
    assert_eq!(
        live.controllers().controllers[0].script.as_deref(),
        Some("mackie.hui")
    );
    let first = out.take(PORT);
    assert!(first.contains(&hui::scribble_strip(0, "Bass")));
    assert!(first.contains(&hui::ping().to_vec()), "pings the surface");
    let pump = |s: &mut Session| {
        let mut transport = Vec::new();
        while let Ok(e) = events.try_recv() {
            match e {
                LiveEvent::Control { command, gesture } => {
                    s.execute_gesture(&me, Source::Ui, command, &gesture)
                        .unwrap();
                }
                LiveEvent::Transport(a) => transport.push(a),
                _ => {}
            }
        }
        live.set_project(s.project());
        transport
    };
    let send = |bytes: &[u8]| assert!(midi.send(PORT, bytes));
    // Touch, move fader 1 to the top (hi byte, then lo byte), release.
    for m in switch(HuiButton::FaderTouch(0), true) {
        send(&m);
    }
    let top = hui::fader(0, 16383);
    send(&top[..3]);
    send(&top[3..]);
    pump(&mut s);
    assert!((s.project().track(t).unwrap().bus.volume_db - 6.0).abs() < 1e-3);
    // Mute 1, then play.
    for m in switch(HuiButton::Mute(0), true) {
        send(&m);
    }
    pump(&mut s);
    assert!(s.project().track(t).unwrap().mute);
    assert!(out
        .take(PORT)
        .contains(&hui::led(HuiButton::Mute(0), true).to_vec()));
    for m in switch(HuiButton::Play, true) {
        send(&m);
    }
    assert_eq!(pump(&mut s), vec![TransportAction::Play]);
    // V-pot 1 counter-clockwise pans left.
    send(&[0xb0, 0x40, 0x3b]);
    pump(&mut s);
    assert!(s.project().track(t).unwrap().bus.pan < 0.0);
}
