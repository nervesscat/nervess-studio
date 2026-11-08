//! MIDI files out and back in keep a clip's controller lanes: control changes, pitch bend and
//! channel aftertouch, as the steps the file held; a drawn slope goes out as the messages that
//! play it.

use studio_core::{apply, ClipContent, Command, ControlPoint, Controller, Project, TrackKind};
use studio_files::midi::{export, import, ImportOptions};

fn pt(beat: f64, value: f32) -> ControlPoint {
    ControlPoint { beat, value }
}

fn song(lanes: Vec<(Controller, Vec<ControlPoint>)>) -> Project {
    let mut p = Project::default();
    let run = |p: &mut Project, c: Command| apply(p, &c).unwrap().created.first().copied();
    let track = run(
        &mut p,
        Command::AddTrack {
            name: "Lead".into(),
            kind: TrackKind::Instrument,
            color: None,
            index: None,
        },
    )
    .unwrap();
    let clip = run(
        &mut p,
        Command::AddMidiClip {
            track,
            start: 4.0,
            length: 8.0,
            name: None,
        },
    )
    .unwrap();
    run(
        &mut p,
        Command::AddNotes {
            clip,
            notes: vec![studio_core::NoteSpec {
                pitch: 60,
                start: 0.0,
                length: 4.0,
                velocity: 0.8,
            }],
        },
    );
    for (controller, points) in lanes {
        run(
            &mut p,
            Command::SetControllerLane {
                clip,
                controller,
                points,
            },
        );
    }
    p
}

fn round_trip(p: &Project) -> Project {
    let bytes = export(p, None);
    let imp = import(&Project::default(), &bytes, &ImportOptions::default()).unwrap();
    let mut back = Project::default();
    for c in &imp.commands {
        apply(&mut back, c).unwrap();
    }
    back
}

/// A lane's value at `beat` of the clip.
fn at(p: &Project, controller: Controller, beat: f64) -> f32 {
    let clip = &p.clips[0];
    clip.controllers
        .iter()
        .find(|l| l.controller == controller)
        .map(|l| l.value_at(beat))
        .unwrap_or(controller.neutral())
}

#[test]
fn stepped_lanes_come_back_exactly() {
    let cc74 = Controller::Cc { number: 74 };
    // Values a file can hold exactly: CC in 127ths, bend in 8192ths.
    let p = song(vec![
        (
            Controller::PitchBend,
            vec![
                pt(0.0, 0.0),
                pt(1.0, 0.0),
                pt(1.0, 4096.0 / 8192.0),
                pt(3.0, 4096.0 / 8192.0),
                pt(3.0, -1.0),
            ],
        ),
        (
            cc74,
            vec![
                pt(0.0, 100.0 / 127.0),
                pt(2.0, 100.0 / 127.0),
                pt(2.0, 20.0 / 127.0),
            ],
        ),
        (
            Controller::Aftertouch,
            vec![pt(0.0, 0.0), pt(0.5, 0.0), pt(0.5, 90.0 / 127.0)],
        ),
    ]);
    let back = round_trip(&p);
    // Imported at beat 0 into an empty project the clip starts at 0: the song times are the
    // clip's (4 beats in) plus the lane's.
    let clip_start = back.clips[0].start;
    for (c, beat) in [
        (Controller::PitchBend, 0.5),
        (Controller::PitchBend, 1.5),
        (Controller::PitchBend, 3.5),
        (cc74, 1.0),
        (cc74, 2.5),
        (Controller::Aftertouch, 0.25),
        (Controller::Aftertouch, 1.0),
    ] {
        let want = at(&p, c, beat);
        let got = at(&back, c, beat + 4.0 - clip_start);
        assert!(
            (got - want).abs() < 1e-6,
            "{c:?} at {beat}: {got} vs {want}"
        );
    }
    // And a second trip changes nothing at all.
    assert_eq!(export(&back, None), export(&round_trip(&back), None));
}

#[test]
fn a_drawn_slope_goes_out_as_messages_that_follow_it() {
    let cc1 = Controller::Cc { number: 1 };
    let p = song(vec![(cc1, vec![pt(0.0, 0.0), pt(4.0, 1.0)])]);
    let back = round_trip(&p);
    let clip_start = back.clips[0].start;
    for beat in [0.5, 1.0, 2.0, 3.0, 3.9] {
        let want = at(&p, cc1, beat);
        let got = at(&back, cc1, beat + 4.0 - clip_start);
        assert!(
            (got - want).abs() <= 1.5 / 127.0,
            "at {beat}: {got} vs {want}"
        );
    }
    assert!(at(&back, cc1, 7.0 + 4.0 - clip_start) > 0.99);
}

#[test]
fn a_controller_only_track_imports_as_a_part() {
    // A file whose second track only bends: it still comes in, as a clip holding the lane.
    let mut p = song(vec![]);
    let run = |p: &mut Project, c: Command| apply(p, &c).unwrap().created.first().copied();
    let t = run(
        &mut p,
        Command::AddTrack {
            name: "Bend".into(),
            kind: TrackKind::Instrument,
            color: None,
            index: None,
        },
    )
    .unwrap();
    let clip = run(
        &mut p,
        Command::AddMidiClip {
            track: t,
            start: 0.0,
            length: 4.0,
            name: None,
        },
    )
    .unwrap();
    run(
        &mut p,
        Command::SetControllerLane {
            clip,
            controller: Controller::PitchBend,
            points: vec![pt(0.0, 0.5)],
        },
    );
    let back = round_trip(&p);
    let names: Vec<_> = back.tracks.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["Lead", "Bend"]);
    let bend = back
        .clips
        .iter()
        .find(|c| c.track == back.tracks[1].id)
        .unwrap();
    assert!(matches!(&bend.content, ClipContent::Midi { notes } if notes.is_empty()));
    assert_eq!(bend.controllers.len(), 1);
}

#[test]
fn a_hardware_synth_track_exports_on_its_channel_with_its_patch() {
    let mut p = song(vec![]);
    let track = p.tracks[0].id;
    let device = apply(
        &mut p,
        &Command::SetInstrument {
            track,
            kind: "synth.external".into(),
            name: None,
        },
    )
    .unwrap()
    .created[0];
    for (param, value) in [("channel", 5.0), ("program", 33.0), ("bank", 130.0)] {
        apply(
            &mut p,
            &Command::SetParam {
                device,
                param: param.into(),
                value,
            },
        )
        .unwrap();
    }
    let bytes = export(&p, None);
    let smf = midly::Smf::parse(&bytes).unwrap();
    let msgs: Vec<(u8, midly::MidiMessage)> = smf.tracks[1]
        .iter()
        .filter_map(|e| match e.kind {
            midly::TrackEventKind::Midi { channel, message } => Some((channel.as_int(), message)),
            _ => None,
        })
        .collect();
    assert!(
        msgs.iter().all(|(ch, _)| *ch == 4),
        "channel 5 is 4 on the wire"
    );
    use midly::num::u7;
    assert_eq!(
        msgs[0].1,
        midly::MidiMessage::Controller {
            controller: u7::new(0),
            value: u7::new(1)
        }
    );
    assert_eq!(
        msgs[1].1,
        midly::MidiMessage::Controller {
            controller: u7::new(32),
            value: u7::new(1)
        }
    );
    assert_eq!(
        msgs[2].1,
        midly::MidiMessage::ProgramChange {
            program: u7::new(32)
        }
    );
    assert!(matches!(msgs[3].1, midly::MidiMessage::NoteOn { .. }));
}
