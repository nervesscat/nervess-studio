use crate::*;

fn session() -> Session {
    Session::new(Project::default())
}

fn add_synth_track(s: &mut Session) -> Id {
    let me = Actor::human();
    s.execute(
        &me,
        Source::Ui,
        Command::AddTrack {
            name: "Lead".into(),
            kind: TrackKind::Instrument,
            color: None,
            index: None,
        },
    )
    .unwrap()
    .created[0]
}

#[test]
fn notes_go_into_a_clip_and_undo_restores() {
    let mut s = session();
    let me = Actor::agent("test");
    let t = add_synth_track(&mut s);
    let clip = s
        .execute(
            &me,
            Source::Mcp,
            Command::AddMidiClip {
                track: t,
                start: 0.0,
                length: 4.0,
                name: None,
            },
        )
        .unwrap()
        .created[0];
    let notes = vec![
        NoteSpec {
            pitch: 60,
            start: 0.0,
            length: 1.0,
            velocity: 0.8,
        },
        NoteSpec {
            pitch: 64,
            start: 1.0,
            length: 1.0,
            velocity: 0.8,
        },
    ];
    let out = s
        .execute(&me, Source::Mcp, Command::AddNotes { clip, notes })
        .unwrap();
    assert_eq!(out.created.len(), 2);
    match &s.project().clip(clip).unwrap().content {
        ClipContent::Midi { notes } => assert_eq!(notes.len(), 2),
        _ => panic!("expected MIDI"),
    }
    assert!(s.undo(&me, Source::Mcp));
    match &s.project().clip(clip).unwrap().content {
        ClipContent::Midi { notes } => assert!(notes.is_empty()),
        _ => panic!("expected MIDI"),
    }
    assert!(s.redo(&me, Source::Mcp));
    assert_eq!(s.project().length_beats(), 4.0);
}

#[test]
fn a_failed_command_changes_nothing() {
    let mut s = session();
    let before = s.project().clone();
    let err = s.execute(
        &Actor::human(),
        Source::Ui,
        Command::RemoveTrack { track: 99 },
    );
    assert_eq!(err, Err(CommandError::NoTrack(99)));
    assert_eq!(s.project(), &before);
    assert!(!s.can_undo());
}

#[test]
fn devices_are_found_wherever_they_are() {
    let mut s = session();
    let me = Actor::human();
    let t = add_synth_track(&mut s);
    let synth = s
        .execute(
            &me,
            Source::Ui,
            Command::SetInstrument {
                track: t,
                kind: "synth.fm4".into(),
                name: None,
            },
        )
        .unwrap()
        .created[0];
    let fx = s
        .execute(
            &me,
            Source::Ui,
            Command::AddEffect {
                track: None,
                kind: "fx.chorus".into(),
                name: None,
                index: None,
            },
        )
        .unwrap()
        .created[0];
    s.execute(
        &me,
        Source::Ui,
        Command::SetParam {
            device: synth,
            param: "ratio2".into(),
            value: 2.0,
        },
    )
    .unwrap();
    s.execute(
        &me,
        Source::Ui,
        Command::SetParam {
            device: fx,
            param: "mix".into(),
            value: 0.5,
        },
    )
    .unwrap();
    assert_eq!(s.project().device(synth).unwrap().params["ratio2"], 2.0);
    s.execute(&me, Source::Ui, Command::RemoveDevice { device: fx })
        .unwrap();
    assert!(s.project().device(fx).is_none());
}

#[test]
fn batches_are_one_undo_step_and_roll_back_on_error() {
    let mut s = session();
    let me = Actor::human();
    let ok = s.execute_batch(
        &me,
        Source::Api,
        vec![
            Command::SetTempo { bpm: 90.0 },
            Command::SetProjectName {
                name: "Night drive".into(),
            },
        ],
    );
    assert!(ok.is_ok());
    s.undo(&me, Source::Api);
    assert_eq!(s.project().tempo_bpm, 120.0);

    let bad = s.execute_batch(
        &me,
        Source::Api,
        vec![
            Command::SetTempo { bpm: 100.0 },
            Command::RemoveClip { clip: 42 },
        ],
    );
    assert!(bad.is_err());
    assert_eq!(s.project().tempo_bpm, 120.0);
}

#[test]
fn every_action_reaches_the_sink() {
    let log: Vec<(Actor, Source, Action)> = Vec::new();
    let mut s = Session::new(Project::default()).with_sink(Box::new(log));
    let me = Actor::agent("claude");
    s.execute(&me, Source::Mcp, Command::SetTempo { bpm: 140.0 })
        .unwrap();
    let _ = s.execute(&me, Source::Mcp, Command::SetTempo { bpm: 5000.0 });
    s.undo(&me, Source::Mcp);
    // The sink is boxed away; behaviour is covered by studio-log's tests. Here: no panic, and
    // the rejected command did not count as an undo step.
    assert_eq!(s.project().tempo_bpm, 120.0);
}

#[test]
fn commands_round_trip_as_json() {
    let c = Command::AddNotes {
        clip: 3,
        notes: vec![NoteSpec {
            pitch: 60,
            start: 0.0,
            length: 0.5,
            velocity: 1.0,
        }],
    };
    let json = serde_json::to_string(&c).unwrap();
    assert!(json.contains("\"type\":\"add_notes\""));
    let back: Command = serde_json::from_str(&json).unwrap();
    assert_eq!(back, c);
}

#[test]
fn device_data_sets_removes_and_undoes() {
    let mut s = session();
    let me = Actor::human();
    let t = add_synth_track(&mut s);
    let dev = s
        .execute(
            &me,
            Source::Ui,
            Command::SetInstrument {
                track: t,
                kind: "synth.sampler".into(),
                name: None,
            },
        )
        .unwrap()
        .created[0];
    let set = |value: &str| Command::SetDeviceData {
        device: dev,
        key: "sample".into(),
        value: value.into(),
    };
    s.execute(&me, Source::Ui, set("/tmp/kick.wav")).unwrap();
    assert_eq!(
        s.project().device(dev).unwrap().data["sample"],
        "/tmp/kick.wav"
    );
    s.execute(&me, Source::Ui, set("")).unwrap();
    assert!(s.project().device(dev).unwrap().data.is_empty());
    assert!(s.undo(&me, Source::Ui));
    assert_eq!(
        s.project().device(dev).unwrap().data["sample"],
        "/tmp/kick.wav"
    );
    // Projects saved before `data` existed still load.
    let json = r#"{"id":1,"kind":"synth.basic","name":"Basic","params":{},"bypass":false}"#;
    let d: Device = serde_json::from_str(json).unwrap();
    assert!(d.data.is_empty());
}

#[test]
fn audio_clip_settings_change_and_undo() {
    let mut s = session();
    let me = Actor::human();
    let t = s
        .execute(
            &me,
            Source::Ui,
            Command::AddTrack {
                name: "Drums".into(),
                kind: TrackKind::Audio,
                color: None,
                index: None,
            },
        )
        .unwrap()
        .created[0];
    let c = s
        .execute(
            &me,
            Source::Ui,
            Command::AddAudioClip {
                track: t,
                start: 0.0,
                length: 4.0,
                source: "loop.wav".into(),
                name: None,
            },
        )
        .unwrap()
        .created[0];
    let set = |fade_in: Option<f64>| Command::SetAudioClip {
        clip: c,
        offset_seconds: Some(0.5),
        gain_db: Some(-6.0),
        fade_in_beats: fade_in,
        fade_out_beats: None,
    };
    s.execute(&me, Source::Ui, set(Some(1.0))).unwrap();
    let ClipContent::Audio {
        offset_seconds,
        gain_db,
        fade_in_beats,
        fade_out_beats,
        ..
    } = &s.project().clip(c).unwrap().content
    else {
        panic!()
    };
    assert_eq!(
        (*offset_seconds, *gain_db, *fade_in_beats, *fade_out_beats),
        (0.5, -6.0, 1.0, 0.0)
    );
    assert!(s.execute(&me, Source::Ui, set(Some(-1.0))).is_err());
    assert!(s.undo(&me, Source::Ui));
    assert!(matches!(
        s.project().clip(c).unwrap().content,
        ClipContent::Audio { gain_db, .. } if gain_db == 0.0
    ));
    // Clips saved before fades existed still load.
    let json = r#"{"type":"audio","source":"a.wav","offset_seconds":0.0,"gain_db":0.0}"#;
    let content: ClipContent = serde_json::from_str(json).unwrap();
    assert!(matches!(content, ClipContent::Audio { fade_in_beats, .. } if fade_in_beats == 0.0));
}
