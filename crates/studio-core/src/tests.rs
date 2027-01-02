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
fn a_new_track_never_has_the_colour_of_the_one_beside_it() {
    let mut s = session();
    let me = Actor::human();
    let a = add_synth_track(&mut s);
    let b = add_synth_track(&mut s);
    s.execute(&me, Source::Ui, Command::RemoveTrack { track: a })
        .unwrap();
    // One track is left, as when the second was added: the next must not repeat its colour.
    let c = add_synth_track(&mut s);
    let color = |s: &Session, t| s.project().track(t).unwrap().color.clone();
    assert_ne!(color(&s, b), color(&s, c));
    // With every colour in use, one put on top still differs from the track below it.
    for _ in 0..7 {
        add_synth_track(&mut s);
    }
    let add = Command::AddTrack {
        name: "Top".into(),
        kind: TrackKind::Instrument,
        color: None,
        index: Some(0),
    };
    let top = s.execute(&me, Source::Ui, add).unwrap().created[0];
    assert_ne!(color(&s, top), color(&s, b));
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
fn a_removal_says_what_it_removed() {
    let mut s = session();
    let me = Actor::human();
    let t = add_synth_track(&mut s);
    let name = s.project().track(t).unwrap().name.clone();
    let effect = Command::AddEffect {
        track: Some(t),
        kind: "fx.delay".into(),
        name: Some("Echo".into()),
        index: None,
    };
    let device = s.execute(&me, Source::Ui, effect).unwrap().created[0];
    let clip = Command::AddMidiClip {
        track: t,
        start: 0.0,
        length: 4.0,
        name: Some("Riff".into()),
    };
    let clip = s.execute(&me, Source::Ui, clip).unwrap().created[0];
    for (c, want) in [
        (Command::RemoveClip { clip }, "Riff".to_string()),
        (Command::RemoveDevice { device }, "Echo".to_string()),
        (Command::RemoveTrack { track: t }, name),
    ] {
        let out = s.execute(&me, Source::Ui, c).unwrap();
        assert_eq!(out.removed, Some(want));
    }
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
fn markers_stay_sorted_make_sections_and_undo() {
    let mut s = session();
    let me = Actor::human();
    let add = |s: &mut Session, beat: f64, name: Option<&str>| {
        s.execute(
            &me,
            Source::Ui,
            Command::AddMarker {
                beat,
                name: name.map(Into::into),
                color: None,
            },
        )
        .unwrap()
        .created[0]
    };
    let drop = add(&mut s, 32.0, Some("Drop"));
    let intro = add(&mut s, 0.0, Some("Intro"));
    let third = add(&mut s, 16.0, None);
    let p = s.project();
    let names: Vec<&str> = p.markers.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, ["Intro", "Marker 3", "Drop"]);
    assert_eq!(p.section(intro), Some((0.0, Some(16.0))));
    assert_eq!(p.section(drop), Some((32.0, None)));

    s.execute(
        &me,
        Source::Ui,
        Command::MoveMarker {
            marker: third,
            beat: 48.0,
        },
    )
    .unwrap();
    s.execute(
        &me,
        Source::Ui,
        Command::RenameMarker {
            marker: third,
            name: "Outro".into(),
        },
    )
    .unwrap();
    let p = s.project();
    assert_eq!(p.markers.last().unwrap().name, "Outro");
    assert_eq!(p.section(intro), Some((0.0, Some(32.0))));

    assert!(s
        .execute(
            &me,
            Source::Ui,
            Command::MoveMarker {
                marker: third,
                beat: -1.0
            }
        )
        .is_err());
    assert!(s
        .execute(&me, Source::Ui, Command::RemoveMarker { marker: 999 })
        .is_err());
    s.execute(&me, Source::Ui, Command::RemoveMarker { marker: drop })
        .unwrap();
    assert_eq!(s.project().markers.len(), 2);
    assert!(s.undo(&me, Source::Ui));
    assert!(s.project().marker(drop).is_some());

    // Projects saved before markers existed still load.
    let mut v = serde_json::to_value(Project::default()).unwrap();
    v.as_object_mut().unwrap().remove("markers");
    let old: Project = serde_json::from_value(v).unwrap();
    assert!(old.markers.is_empty());
}

#[test]
fn a_project_round_trips_through_json_exactly() {
    // These parse one bit off without serde_json's `float_roundtrip`.
    let mut s = session();
    let me = Actor::human();
    let t = add_synth_track(&mut s);
    let clip = s
        .execute(
            &me,
            Source::Ui,
            Command::AddMidiClip {
                track: t,
                start: 0.0,
                length: 15.000002711898919,
                name: None,
            },
        )
        .unwrap()
        .created[0];
    s.execute(
        &me,
        Source::Ui,
        Command::AddNotes {
            clip,
            notes: vec![NoteSpec {
                pitch: 24,
                start: 11.310521520410061,
                length: 0.25,
                velocity: 0.0,
            }],
        },
    )
    .unwrap();
    s.execute(
        &me,
        Source::Ui,
        Command::AddMarker {
            beat: 1.1436919425698523e250,
            name: None,
            color: None,
        },
    )
    .unwrap();
    let p = s.project();
    let back: Project = serde_json::from_str(&serde_json::to_string(p).unwrap()).unwrap();
    assert_eq!(&back, p);
}

#[test]
fn non_finite_values_and_overflowing_spans_are_rejected() {
    // Each of these used to be accepted and left a NaN, infinity or negative position in the
    // project, which JSON then saves as null (and cannot open again).
    let mut s = session();
    let me = Actor::human();
    let t = add_synth_track(&mut s);
    let clip = s
        .execute(
            &me,
            Source::Ui,
            Command::AddMidiClip {
                track: t,
                start: 8e307,
                length: 8e307,
                name: None,
            },
        )
        .unwrap()
        .created[0];
    let before = s.project().clone();
    let bad = [
        Command::SetTrackVolume {
            track: t,
            volume_db: f32::NAN,
        },
        Command::SetTrackPan {
            track: t,
            pan: f32::NAN,
        },
        Command::SetMasterVolume {
            volume_db: f32::NAN,
        },
        Command::SetLoopRegion {
            region: Some((f64::NAN, 4.0)),
        },
        Command::SetLoopRegion {
            region: Some((0.0, f64::INFINITY)),
        },
        Command::DuplicateClip {
            clip,
            start: Some(f64::NAN),
            track: None,
        },
        Command::DuplicateClip {
            clip,
            start: Some(-4.0),
            track: None,
        },
        // Ends past the largest finite beat.
        Command::DuplicateClip {
            clip,
            start: None,
            track: None,
        },
        Command::ResizeClip {
            clip,
            length: f64::MAX,
        },
        Command::MoveClip {
            clip,
            start: f64::MAX,
            track: None,
        },
        Command::AddMidiClip {
            track: t,
            start: f64::MAX,
            length: f64::MAX,
            name: None,
        },
    ];
    for c in bad {
        assert!(s.execute(&me, Source::Ui, c.clone()).is_err(), "{c:?}");
        assert_eq!(s.project(), &before, "{c:?}");
    }
    // Out-of-range finite levels are still clamped, not rejected.
    s.execute(
        &me,
        Source::Ui,
        Command::SetTrackVolume {
            track: t,
            volume_db: 1e9,
        },
    )
    .unwrap();
    assert_eq!(s.project().track(t).unwrap().bus.volume_db, 24.0);
}

#[test]
fn sidechain_keys_an_effect_from_another_track() {
    let mut s = session();
    let me = Actor::human();
    let kick = add_synth_track(&mut s);
    let bass = add_synth_track(&mut s);
    let run = |s: &mut Session, c: Command| s.execute(&me, Source::Ui, c);
    let comp = run(
        &mut s,
        Command::AddEffect {
            track: Some(bass),
            kind: "fx.compressor".into(),
            name: None,
            index: None,
        },
    )
    .unwrap()
    .created[0];
    let key = |source| Command::SetSidechain {
        device: comp,
        source,
    };
    run(&mut s, key(Some(kick))).unwrap();
    assert_eq!(s.project().device(comp).unwrap().sidechain, Some(kick));
    // Not from its own track, not from a track that is not there.
    assert!(run(&mut s, key(Some(bass))).is_err());
    assert!(run(&mut s, key(Some(9999))).is_err());
    // Instruments take no sidechain.
    let inst = run(
        &mut s,
        Command::SetInstrument {
            track: bass,
            kind: "synth.basic".into(),
            name: None,
        },
    )
    .unwrap()
    .created[0];
    let on_inst = Command::SetSidechain {
        device: inst,
        source: Some(kick),
    };
    assert!(run(&mut s, on_inst).is_err());
    // Removing the source track lets go of it; undo brings both back.
    run(&mut s, Command::RemoveTrack { track: kick }).unwrap();
    assert_eq!(s.project().device(comp).unwrap().sidechain, None);
    assert!(s.undo(&me, Source::Ui));
    assert_eq!(s.project().device(comp).unwrap().sidechain, Some(kick));
    // Old projects load; unset sidechains are not written out.
    let json = r#"{"id":1,"kind":"fx.gate","name":"Gate","params":{},"bypass":false}"#;
    let d: Device = serde_json::from_str(json).unwrap();
    assert_eq!(d.sidechain, None);
    assert!(!serde_json::to_string(&d).unwrap().contains("sidechain"));
}

fn add_return(s: &mut Session, name: &str) -> Id {
    s.execute(
        &Actor::human(),
        Source::Ui,
        Command::AddTrack {
            name: name.into(),
            kind: TrackKind::Return,
            color: None,
            index: None,
        },
    )
    .unwrap()
    .created[0]
}

#[test]
fn sends_go_to_returns_and_update_in_place() {
    let mut s = session();
    let me = Actor::human();
    let t = add_synth_track(&mut s);
    let verb = add_return(&mut s, "Reverb");
    let send = |level_db, pre_fader| Command::SetSend {
        track: t,
        target: verb,
        level_db,
        pre_fader,
    };
    s.execute(&me, Source::Ui, send(-6.0, false)).unwrap();
    s.execute(&me, Source::Ui, send(-3.0, true)).unwrap();
    let sends = &s.project().track(t).unwrap().sends;
    assert_eq!(
        sends,
        &vec![Send {
            target: verb,
            level_db: -3.0,
            pre_fader: true
        }]
    );
    assert!(s.undo(&me, Source::Ui));
    assert_eq!(s.project().track(t).unwrap().sends[0].level_db, -6.0);

    // Not to a normal track, not to itself, not from a return, not to nowhere.
    let other = add_synth_track(&mut s);
    let bad = [
        (t, other),
        (verb, verb),
        (verb, add_return(&mut s, "Delay")),
        (t, 999),
    ];
    for (track, target) in bad {
        let cmd = Command::SetSend {
            track,
            target,
            level_db: 0.0,
            pre_fader: false,
        };
        assert!(
            s.execute(&me, Source::Ui, cmd).is_err(),
            "{track} -> {target}"
        );
    }

    s.execute(
        &me,
        Source::Ui,
        Command::RemoveSend {
            track: t,
            target: verb,
        },
    )
    .unwrap();
    assert!(s.project().track(t).unwrap().sends.is_empty());
    assert!(s
        .execute(
            &me,
            Source::Ui,
            Command::RemoveSend {
                track: t,
                target: verb
            }
        )
        .is_err());
}

#[test]
fn removing_a_return_removes_the_sends_to_it_and_undo_restores_them() {
    let mut s = session();
    let me = Actor::human();
    let t = add_synth_track(&mut s);
    let verb = add_return(&mut s, "Reverb");
    s.execute(
        &me,
        Source::Ui,
        Command::SetSend {
            track: t,
            target: verb,
            level_db: -10.0,
            pre_fader: false,
        },
    )
    .unwrap();
    s.execute(&me, Source::Ui, Command::RemoveTrack { track: verb })
        .unwrap();
    assert!(s.project().track(t).unwrap().sends.is_empty());
    assert!(s.undo(&me, Source::Ui));
    assert_eq!(s.project().track(t).unwrap().sends[0].target, verb);
}

#[test]
fn return_tracks_take_no_clips_or_instrument() {
    let mut s = session();
    let me = Actor::human();
    let verb = add_return(&mut s, "Reverb");
    let midi = Command::AddMidiClip {
        track: verb,
        start: 0.0,
        length: 4.0,
        name: None,
    };
    assert!(s.execute(&me, Source::Ui, midi).is_err());
    let audio = Command::AddAudioClip {
        track: verb,
        start: 0.0,
        length: 4.0,
        source: "a.wav".into(),
        name: None,
    };
    assert!(s.execute(&me, Source::Ui, audio).is_err());
    let inst = Command::SetInstrument {
        track: verb,
        kind: "synth.basic".into(),
        name: None,
    };
    assert!(s.execute(&me, Source::Ui, inst).is_err());
    // Effects are what a return is for.
    let fx = Command::AddEffect {
        track: Some(verb),
        kind: "fx.reverb".into(),
        name: None,
        index: None,
    };
    s.execute(&me, Source::Ui, fx).unwrap();
}

#[test]
fn tracks_without_sends_serialise_as_before() {
    let mut s = session();
    let t = add_synth_track(&mut s);
    let v = serde_json::to_value(s.project()).unwrap();
    assert!(v["tracks"][0].get("sends").is_none());
    let back: Project = serde_json::from_value(v).unwrap();
    assert!(back.track(t).unwrap().sends.is_empty());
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

#[test]
fn tempo_changes_shape_time_and_undo() {
    let mut s = session();
    let me = Actor::human();
    // 120 bpm for 4 beats (2 s), then 60 bpm (1 s per beat).
    s.execute(
        &me,
        Source::Ui,
        Command::AddTempoChange {
            beat: 4.0,
            bpm: 60.0,
        },
    )
    .unwrap();
    let p = s.project();
    assert_eq!(p.tempo_at(3.9), 120.0);
    assert_eq!(p.tempo_at(4.0), 60.0);
    assert_eq!(p.next_tempo_change(0.0), Some(4.0));
    assert_eq!(p.next_tempo_change(4.0), None);
    assert!((p.beats_to_seconds(6.0) - 4.0).abs() < 1e-12);
    assert!((p.seconds_to_beats(4.0) - 6.0).abs() < 1e-12);
    assert!((p.seconds_to_beats(1.0) - 2.0).abs() < 1e-12);
    for bad in [(0.0, 100.0), (-1.0, 100.0), (f64::NAN, 100.0), (2.0, 5.0)] {
        let cmd = Command::AddTempoChange {
            beat: bad.0,
            bpm: bad.1,
        };
        assert!(s.execute(&me, Source::Ui, cmd).is_err(), "{bad:?}");
    }
    // Same beat replaces; changes stay sorted.
    for (beat, bpm) in [(8.0, 90.0), (2.0, 100.0), (8.0, 140.0)] {
        s.execute(&me, Source::Ui, Command::AddTempoChange { beat, bpm })
            .unwrap();
    }
    let beats: Vec<(f64, f64)> = s
        .project()
        .tempo_changes
        .iter()
        .map(|c| (c.beat, c.bpm))
        .collect();
    assert_eq!(beats, [(2.0, 100.0), (4.0, 60.0), (8.0, 140.0)]);
    s.execute(&me, Source::Ui, Command::RemoveTempoChange { beat: 4.0 })
        .unwrap();
    assert!(s
        .execute(&me, Source::Ui, Command::RemoveTempoChange { beat: 4.0 })
        .is_err());
    assert_eq!(s.project().tempo_at(5.0), 100.0);
    assert!(s.undo(&me, Source::Ui));
    assert_eq!(s.project().tempo_at(5.0), 60.0);
    // Projects saved before tempo changes existed still load, and save without them.
    let json = serde_json::to_string(&Project::default()).unwrap();
    assert!(!json.contains("tempo_changes"));
}

#[test]
fn grouping_tracks_makes_a_folder_and_undo_restores() {
    let mut s = session();
    let me = Actor::human();
    let a = add_synth_track(&mut s);
    let b = add_synth_track(&mut s);
    let c = add_synth_track(&mut s);
    let before = s.project().clone();
    let g = s
        .execute(
            &me,
            Source::Ui,
            Command::GroupTracks {
                tracks: vec![c, a],
                name: None,
            },
        )
        .unwrap()
        .created[0];
    let p = s.project();
    let order: Vec<Id> = p.tracks.iter().map(|t| t.id).collect();
    assert_eq!(
        order,
        vec![g, a, c, b],
        "the group sits where its first track was"
    );
    assert_eq!(p.track(g).unwrap().kind, TrackKind::Group);
    assert_eq!(p.track(g).unwrap().name, "Group 1");
    assert_eq!(p.track(a).unwrap().group, Some(g));
    assert_eq!(p.track(c).unwrap().group, Some(g));
    assert_eq!(p.track(b).unwrap().group, None);
    assert!(s.undo(&me, Source::Ui));
    assert_eq!(s.project(), &before);
}

#[test]
fn groups_nest_but_never_inside_themselves() {
    let mut s = session();
    let me = Actor::human();
    let a = add_synth_track(&mut s);
    let inner = s
        .execute(
            &me,
            Source::Ui,
            Command::GroupTracks {
                tracks: vec![a],
                name: Some("Drums".into()),
            },
        )
        .unwrap()
        .created[0];
    let outer = s
        .execute(
            &me,
            Source::Ui,
            Command::GroupTracks {
                tracks: vec![inner, a],
                name: None,
            },
        )
        .unwrap()
        .created[0];
    let p = s.project();
    assert_eq!(p.track(inner).unwrap().group, Some(outer));
    assert_eq!(
        p.track(a).unwrap().group,
        Some(inner),
        "a stays inside its own group"
    );
    assert_eq!(p.ancestors(a), vec![inner, outer]);

    let into_child = Command::SetTrackGroup {
        track: outer,
        group: Some(inner),
    };
    assert!(matches!(
        s.execute(&me, Source::Ui, into_child),
        Err(CommandError::Invalid(_))
    ));
    let into_self = Command::SetTrackGroup {
        track: inner,
        group: Some(inner),
    };
    assert!(s.execute(&me, Source::Ui, into_self).is_err());
    let into_non_group = Command::SetTrackGroup {
        track: inner,
        group: Some(a),
    };
    assert!(s.execute(&me, Source::Ui, into_non_group).is_err());
    assert!(
        s.execute(
            &me,
            Source::Ui,
            Command::AddMidiClip {
                track: outer,
                start: 0.0,
                length: 4.0,
                name: None
            }
        )
        .is_err(),
        "groups hold no clips"
    );

    s.execute(
        &me,
        Source::Ui,
        Command::SetTrackGroup {
            track: a,
            group: None,
        },
    )
    .unwrap();
    assert_eq!(s.project().track(a).unwrap().group, None);
}

#[test]
fn removing_a_group_moves_its_tracks_up() {
    let mut s = session();
    let me = Actor::human();
    let a = add_synth_track(&mut s);
    let inner = s
        .execute(
            &me,
            Source::Ui,
            Command::GroupTracks {
                tracks: vec![a],
                name: None,
            },
        )
        .unwrap()
        .created[0];
    let outer = s
        .execute(
            &me,
            Source::Ui,
            Command::GroupTracks {
                tracks: vec![inner],
                name: None,
            },
        )
        .unwrap()
        .created[0];
    s.execute(&me, Source::Ui, Command::RemoveTrack { track: inner })
        .unwrap();
    assert_eq!(s.project().track(a).unwrap().group, Some(outer));
    // Old projects (no `group` field) still load, and ungrouped tracks do not write one.
    let json = serde_json::to_value(s.project()).unwrap();
    assert!(json["tracks"][0].get("group").is_none());
    assert_eq!(json["tracks"][1]["group"], serde_json::json!(outer));
}

#[test]
fn return_tracks_stay_out_of_groups() {
    let mut s = session();
    let me = Actor::human();
    let a = add_synth_track(&mut s);
    let ret = s
        .execute(
            &me,
            Source::Ui,
            Command::AddTrack {
                name: "Verb".into(),
                kind: TrackKind::Return,
                color: None,
                index: None,
            },
        )
        .unwrap()
        .created[0];
    assert!(s
        .execute(
            &me,
            Source::Ui,
            Command::GroupTracks {
                tracks: vec![ret],
                name: None
            }
        )
        .is_err());
    let g = s
        .execute(
            &me,
            Source::Ui,
            Command::GroupTracks {
                tracks: vec![a, ret],
                name: None,
            },
        )
        .unwrap()
        .created[0];
    assert_eq!(s.project().track(a).unwrap().group, Some(g));
    assert_eq!(
        s.project().track(ret).unwrap().group,
        None,
        "the return is left out"
    );
    assert!(s
        .execute(
            &me,
            Source::Ui,
            Command::SetTrackGroup {
                track: ret,
                group: Some(g)
            }
        )
        .is_err());
}

#[test]
fn duplicating_a_track_copies_its_devices_and_clips_with_new_ids() {
    let mut s = session();
    let me = Actor::human();
    let t = add_synth_track(&mut s);
    s.execute(
        &me,
        Source::Ui,
        Command::SetInstrument {
            track: t,
            kind: "synth.basic".into(),
            name: None,
        },
    )
    .unwrap();
    s.execute(
        &me,
        Source::Ui,
        Command::AddEffect {
            track: Some(t),
            kind: "fx.bitcrush".into(),
            name: None,
            index: None,
        },
    )
    .unwrap();
    s.execute(
        &me,
        Source::Ui,
        Command::SetTrackVolume {
            track: t,
            volume_db: -6.0,
        },
    )
    .unwrap();
    let c = s
        .execute(
            &me,
            Source::Ui,
            Command::AddMidiClip {
                track: t,
                start: 0.0,
                length: 4.0,
                name: None,
            },
        )
        .unwrap()
        .created[0];
    s.execute(
        &me,
        Source::Ui,
        Command::AddNotes {
            clip: c,
            notes: vec![NoteSpec {
                pitch: 60,
                start: 0.0,
                length: 1.0,
                velocity: 0.8,
            }],
        },
    )
    .unwrap();
    let other = add_synth_track(&mut s);
    let out = s
        .execute(
            &me,
            Source::Ui,
            Command::DuplicateTrack {
                track: t,
                name: None,
            },
        )
        .unwrap();
    let p = s.project();
    let copy = p.track(out.created[0]).unwrap();
    assert_eq!(
        p.tracks.iter().map(|x| x.id).collect::<Vec<_>>(),
        vec![t, copy.id, other],
        "right below"
    );
    assert_eq!(copy.name, "Lead 2");
    assert_eq!(copy.bus.volume_db, -6.0);
    let orig = p.track(t).unwrap();
    assert_ne!(
        copy.instrument.as_ref().unwrap().id,
        orig.instrument.as_ref().unwrap().id
    );
    assert_ne!(copy.bus.effects[0].id, orig.bus.effects[0].id);
    let copied: Vec<&Clip> = p.clips.iter().filter(|x| x.track == copy.id).collect();
    assert_eq!(copied.len(), 1);
    let (ClipContent::Midi { notes: a }, ClipContent::Midi { notes: b }) =
        (&copied[0].content, &p.clip(c).unwrap().content)
    else {
        panic!()
    };
    assert_eq!((a[0].pitch, a[0].start), (b[0].pitch, b[0].start));
    assert_ne!(a[0].id, b[0].id);
    // Again: the next free name.
    let again = s
        .execute(
            &me,
            Source::Ui,
            Command::DuplicateTrack {
                track: t,
                name: None,
            },
        )
        .unwrap()
        .created[0];
    assert_eq!(s.project().track(again).unwrap().name, "Lead 3");
    assert!(s.undo(&me, Source::Ui));
    assert!(s.project().track(again).is_none());
}

/// A track with one 8-beat MIDI clip at beat 4 holding a note every 2 beats, and markers at 0
/// and 8.
fn arrangement() -> (Session, Id, Id) {
    let mut s = session();
    let me = Actor::human();
    let t = add_synth_track(&mut s);
    let c = s
        .execute(
            &me,
            Source::Ui,
            Command::AddMidiClip {
                track: t,
                start: 4.0,
                length: 8.0,
                name: None,
            },
        )
        .unwrap()
        .created[0];
    let notes = (0..4)
        .map(|i| NoteSpec {
            pitch: 60 + i,
            start: i as f64 * 2.0,
            length: 2.0,
            velocity: 0.8,
        })
        .collect();
    s.execute(&me, Source::Ui, Command::AddNotes { clip: c, notes })
        .unwrap();
    for beat in [0.0, 8.0] {
        s.execute(
            &me,
            Source::Ui,
            Command::AddMarker {
                beat,
                name: None,
                color: None,
            },
        )
        .unwrap();
    }
    (s, t, c)
}

fn spans(p: &Project) -> Vec<(f64, f64, Vec<u8>)> {
    let mut v: Vec<_> = p
        .clips
        .iter()
        .map(|c| {
            let ClipContent::Midi { notes } = &c.content else {
                unreachable!()
            };
            (c.start, c.length, notes.iter().map(|n| n.pitch).collect())
        })
        .collect();
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    v
}

#[test]
fn inserting_time_cuts_clips_and_moves_what_follows() {
    let (mut s, _, c) = arrangement();
    let me = Actor::human();
    let before = s.project().clone();
    s.execute(
        &me,
        Source::Ui,
        Command::InsertTime {
            at: 8.0,
            length: 4.0,
        },
    )
    .unwrap();
    let p = s.project();
    assert_eq!(
        spans(p),
        vec![(4.0, 4.0, vec![60, 61]), (12.0, 4.0, vec![62, 63])]
    );
    assert!(p.clip(c).is_some(), "the left part keeps the clip's id");
    assert_eq!(
        p.markers.iter().map(|m| m.beat).collect::<Vec<_>>(),
        vec![0.0, 12.0]
    );
    assert!(s.undo(&me, Source::Ui));
    assert_eq!(s.project(), &before);
}

#[test]
fn removing_time_closes_the_gap() {
    let (mut s, _, _) = arrangement();
    let me = Actor::human();
    s.execute(
        &me,
        Source::Ui,
        Command::SetLoopRegion {
            region: Some((6.0, 16.0)),
        },
    )
    .unwrap();
    s.execute(
        &me,
        Source::Ui,
        Command::RemoveTime {
            start: 6.0,
            end: 10.0,
        },
    )
    .unwrap();
    let p = s.project();
    // 4..6 keeps note 60, 10..12 (note 63) closes up to 6.
    assert_eq!(spans(p), vec![(4.0, 2.0, vec![60]), (6.0, 2.0, vec![63])]);
    assert_eq!(
        p.markers.iter().map(|m| m.beat).collect::<Vec<_>>(),
        vec![0.0],
        "the marker inside went"
    );
    assert_eq!(p.loop_region, Some((6.0, 12.0)));
    assert!(s
        .execute(
            &me,
            Source::Ui,
            Command::RemoveTime {
                start: 4.0,
                end: 4.0
            }
        )
        .is_err());
}

#[test]
fn duplicating_time_repeats_a_section() {
    let (mut s, _, _) = arrangement();
    let me = Actor::human();
    let out = s
        .execute(
            &me,
            Source::Ui,
            Command::DuplicateTime {
                start: 8.0,
                end: 16.0,
            },
        )
        .unwrap();
    assert_eq!(out.created.len(), 1);
    let p = s.project();
    assert_eq!(
        spans(p),
        vec![(4.0, 8.0, vec![60, 61, 62, 63]), (16.0, 4.0, vec![62, 63])],
        "the part of the clip inside 8..16 is copied after it"
    );
    assert_eq!(
        p.markers.iter().map(|m| m.beat).collect::<Vec<_>>(),
        vec![0.0, 8.0, 16.0]
    );
    let mut ids: Vec<Id> = p
        .clips
        .iter()
        .flat_map(|c| match &c.content {
            ClipContent::Midi { notes } => notes.iter().map(|n| n.id).collect(),
            _ => vec![],
        })
        .collect();
    let n = ids.len();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), n, "note ids stay unique");
}

#[test]
fn time_edits_carry_the_tempo_map() {
    let (mut s, _, _) = arrangement();
    let me = Actor::human();
    let change = |beat, bpm| Command::AddTempoChange { beat, bpm };
    s.execute(&me, Source::Ui, change(8.0, 90.0)).unwrap();
    s.execute(&me, Source::Ui, change(12.0, 140.0)).unwrap();
    let tempos = |s: &Session| {
        s.project()
            .tempo_changes
            .iter()
            .map(|c| (c.beat, c.bpm))
            .collect::<Vec<_>>()
    };
    s.execute(
        &me,
        Source::Ui,
        Command::InsertTime {
            at: 4.0,
            length: 4.0,
        },
    )
    .unwrap();
    assert_eq!(tempos(&s), vec![(12.0, 90.0), (16.0, 140.0)]);
    s.undo(&me, Source::Ui);
    // Taking out 6..10 drops the change at 8; from 6 the song plays at 90 as it did at 10.
    s.execute(
        &me,
        Source::Ui,
        Command::RemoveTime {
            start: 6.0,
            end: 10.0,
        },
    )
    .unwrap();
    assert_eq!(tempos(&s), vec![(6.0, 90.0), (8.0, 140.0)]);
    s.undo(&me, Source::Ui);
    // Repeating 4..10: the copy at 10..16 starts at 120, changes to 90 at 14, and the song
    // after it is back at 90 then 140 as before.
    s.execute(
        &me,
        Source::Ui,
        Command::DuplicateTime {
            start: 4.0,
            end: 10.0,
        },
    )
    .unwrap();
    assert_eq!(
        tempos(&s),
        vec![(8.0, 90.0), (10.0, 120.0), (14.0, 90.0), (18.0, 140.0)]
    );
}

#[test]
fn splitting_a_clip_cuts_it_in_two_and_undoes_in_one_step() {
    let (mut s, _, c) = arrangement();
    let me = Actor::human();
    let before = s.project().clone();
    let out = s
        .execute(&me, Source::Ui, Command::SplitClip { clip: c, at: 7.0 })
        .unwrap();
    let right = out.created[0];
    let p = s.project();
    // Notes at 4, 6 stay left (the one at 6 is cut at 7); 8 and 10 move right.
    assert_eq!(
        spans(p),
        vec![(4.0, 3.0, vec![60, 61]), (7.0, 5.0, vec![62, 63])]
    );
    let ClipContent::Midi { notes } = &p.clip(c).unwrap().content else {
        unreachable!()
    };
    assert_eq!(notes[1].length, 1.0, "the note across the cut ends at it");
    assert_eq!(p.clip(right).unwrap().track, p.clip(c).unwrap().track);
    for at in [4.0, 12.0, 20.0, f64::NAN] {
        assert!(s
            .execute(&me, Source::Ui, Command::SplitClip { clip: c, at })
            .is_err());
    }
    assert!(s.undo(&me, Source::Ui));
    assert_eq!(s.project(), &before);
}

#[test]
fn joining_clips_merges_their_notes_into_the_first() {
    let (mut s, t, c) = arrangement();
    let me = Actor::human();
    let right = s
        .execute(&me, Source::Ui, Command::SplitClip { clip: c, at: 8.0 })
        .unwrap()
        .created[0];
    s.execute(
        &me,
        Source::Ui,
        Command::MoveClip {
            clip: right,
            start: 16.0,
            track: None,
        },
    )
    .unwrap();
    let before = s.project().clone();
    s.execute(
        &me,
        Source::Ui,
        Command::JoinClips {
            clips: vec![right, c],
        },
    )
    .unwrap();
    let p = s.project();
    assert_eq!(p.clips.len(), 1);
    assert_eq!(spans(p), vec![(4.0, 16.0, vec![60, 61, 62, 63])]);
    let ClipContent::Midi { notes } = &p.clip(c).unwrap().content else {
        unreachable!()
    };
    assert_eq!(
        notes.iter().map(|n| n.start).collect::<Vec<_>>(),
        vec![0.0, 2.0, 12.0, 14.0],
        "notes keep their place in the song"
    );
    assert!(s.undo(&me, Source::Ui));
    assert_eq!(s.project(), &before);

    // One clip, or clips on two tracks, do not join.
    assert!(s
        .execute(&me, Source::Ui, Command::JoinClips { clips: vec![c, c] })
        .is_err());
    let other = add_synth_track(&mut s);
    assert_ne!(other, t);
    s.execute(
        &me,
        Source::Ui,
        Command::MoveClip {
            clip: right,
            start: 16.0,
            track: Some(other),
        },
    )
    .unwrap();
    assert!(s
        .execute(
            &me,
            Source::Ui,
            Command::JoinClips {
                clips: vec![c, right]
            }
        )
        .is_err());
}

#[test]
fn freezing_a_track_sets_its_audio_and_undoes() {
    let mut s = session();
    let me = Actor::human();
    let t = add_synth_track(&mut s);
    let freeze = |source: &str| Command::FreezeTrack {
        track: t,
        source: source.into(),
    };
    assert!(s.execute(&me, Source::Ui, freeze(" ")).is_err());
    assert!(s
        .execute(&me, Source::Ui, Command::UnfreezeTrack { track: 9999 })
        .is_err());
    s.execute(&me, Source::Ui, freeze("freeze/a.wav")).unwrap();
    assert_eq!(
        s.project().track(t).unwrap().frozen.as_deref(),
        Some("freeze/a.wav")
    );
    s.execute(&me, Source::Ui, Command::UnfreezeTrack { track: t })
        .unwrap();
    assert!(s.project().track(t).unwrap().frozen.is_none());
    assert!(s.undo(&me, Source::Ui));
    assert!(s.project().track(t).unwrap().frozen.is_some());
    // Unfrozen tracks save without the field.
    let json = serde_json::to_string(&session().project()).unwrap();
    assert!(!json.contains("frozen"));
}

#[test]
fn duplicate_clip_onto_another_track_is_one_undo_step() {
    let mut s = session();
    let me = Actor::human();
    let a = add_synth_track(&mut s);
    let b = add_synth_track(&mut s);
    let audio = s
        .execute(
            &me,
            Source::Ui,
            Command::AddTrack {
                name: "Vox".into(),
                kind: TrackKind::Audio,
                color: None,
                index: None,
            },
        )
        .unwrap()
        .created[0];
    let clip = s
        .execute(
            &me,
            Source::Ui,
            Command::AddMidiClip {
                track: a,
                start: 0.0,
                length: 4.0,
                name: None,
            },
        )
        .unwrap()
        .created[0];
    let before = s.project().clone();

    // A MIDI clip does not go onto an audio track, and nothing changes.
    let bad = Command::DuplicateClip {
        clip,
        start: Some(8.0),
        track: Some(audio),
    };
    assert!(s.execute(&me, Source::Ui, bad).is_err());
    assert_eq!(s.project().clips, before.clips);

    let copy = s
        .execute(
            &me,
            Source::Ui,
            Command::DuplicateClip {
                clip,
                start: Some(8.0),
                track: Some(b),
            },
        )
        .unwrap()
        .created[0];
    let c = s.project().clip(copy).unwrap();
    assert_eq!((c.track, c.start, c.length), (b, 8.0, 4.0));
    assert_eq!(s.project().clip(clip).unwrap().track, a);

    // One undo takes the copy away entirely.
    assert!(s.undo(&me, Source::Ui));
    assert_eq!(s.project().clips, before.clips);

    // Without a track the copy stays on the clip's own track.
    let same = s
        .execute(
            &me,
            Source::Ui,
            Command::DuplicateClip {
                clip,
                start: None,
                track: None,
            },
        )
        .unwrap()
        .created[0];
    assert_eq!(s.project().clip(same).unwrap().track, a);
    // And JSON without `track` still parses.
    let cmd: Command =
        serde_json::from_str(r#"{"type":"duplicate_clip","clip":1,"start":null}"#).unwrap();
    assert!(matches!(cmd, Command::DuplicateClip { track: None, .. }));
}

#[test]
fn effects_move_between_chains_and_undo_restores() {
    let mut s = session();
    let me = Actor::human();
    let a = add_synth_track(&mut s);
    let b = add_synth_track(&mut s);
    let run = |s: &mut Session, c: Command| s.execute(&me, Source::Ui, c);
    let add = |s: &mut Session, track| {
        run(
            s,
            Command::AddEffect {
                track,
                kind: "fx.compressor".into(),
                name: None,
                index: None,
            },
        )
        .unwrap()
        .created[0]
    };
    let comp = add(&mut s, Some(a));
    let other = add(&mut s, Some(b));
    run(
        &mut s,
        Command::SetParam {
            device: comp,
            param: "threshold".into(),
            value: -20.0,
        },
    )
    .unwrap();
    run(
        &mut s,
        Command::SetBypass {
            device: comp,
            bypass: true,
        },
    )
    .unwrap();
    run(
        &mut s,
        Command::SetSidechain {
            device: comp,
            source: Some(b),
        },
    )
    .unwrap();
    let before = s.project().clone();
    let chain = |s: &Session, t: Id| -> Vec<Id> {
        s.project()
            .track(t)
            .unwrap()
            .bus
            .effects
            .iter()
            .map(|d| d.id)
            .collect()
    };
    let mv = |track, index| Command::MoveEffectToTrack {
        device: comp,
        track,
        index,
    };
    // To the front of b's chain: same id, params and bypass; a key from b itself is let go.
    run(&mut s, mv(Some(b), 0)).unwrap();
    assert_eq!(chain(&s, a), Vec::<Id>::new());
    assert_eq!(chain(&s, b), vec![comp, other]);
    let d = s.project().device(comp).unwrap();
    assert_eq!(d.params.get("threshold"), Some(&-20.0));
    assert!(d.bypass);
    assert_eq!(d.sidechain, None);
    assert!(s.undo(&me, Source::Ui));
    assert_eq!(s.project(), &before);
    // An index past the end clamps; the master is `None`.
    run(&mut s, mv(None, 99)).unwrap();
    assert_eq!(s.project().master.effects.last().unwrap().id, comp);
    assert_eq!(s.project().device(comp).unwrap().sidechain, Some(b));
    // Unknown device or track, and instruments, are refused.
    assert!(run(&mut s, mv(Some(9999), 0)).is_err());
    let missing = Command::MoveEffectToTrack {
        device: 9999,
        track: Some(a),
        index: 0,
    };
    assert!(run(&mut s, missing).is_err());
    let inst = run(
        &mut s,
        Command::SetInstrument {
            track: a,
            kind: "synth.basic".into(),
            name: None,
        },
    )
    .unwrap()
    .created[0];
    let on_inst = Command::MoveEffectToTrack {
        device: inst,
        track: Some(b),
        index: 0,
    };
    assert!(run(&mut s, on_inst).is_err());
}

fn transform(
    s: &mut Session,
    clip: Id,
    notes: Vec<Id>,
    t: NoteTransform,
) -> Result<(), CommandError> {
    s.execute(
        &Actor::human(),
        Source::Ui,
        Command::TransformNotes {
            clip,
            notes,
            transform: t,
        },
    )
    .map(|_| ())
}

fn notes_of(s: &Session, clip: Id) -> Vec<Note> {
    match &s.project().clip(clip).unwrap().content {
        ClipContent::Midi { notes } => notes.clone(),
        _ => unreachable!(),
    }
}

#[test]
fn note_transforms_change_the_notes_and_undo() {
    let (mut s, _, c) = arrangement();
    let me = Actor::human();
    let before = s.project().clone();
    let ids: Vec<Id> = notes_of(&s, c).iter().map(|n| n.id).collect();

    transform(
        &mut s,
        c,
        vec![ids[0]],
        NoteTransform::Transpose { semitones: 12 },
    )
    .unwrap();
    let pitches: Vec<u8> = notes_of(&s, c).iter().map(|n| n.pitch).collect();
    assert_eq!(pitches, vec![72, 61, 62, 63], "only the chosen note moves");
    assert!(transform(
        &mut s,
        c,
        vec![],
        NoteTransform::Transpose { semitones: 100 }
    )
    .is_err());

    transform(&mut s, c, vec![], NoteTransform::Stretch { factor: 0.5 }).unwrap();
    let starts: Vec<f64> = notes_of(&s, c).iter().map(|n| n.start).collect();
    assert_eq!(starts, vec![0.0, 1.0, 2.0, 3.0]);

    transform(&mut s, c, vec![], NoteTransform::Reverse).unwrap();
    let pitches: Vec<u8> = notes_of(&s, c).iter().map(|n| n.pitch).collect();
    assert_eq!(pitches, vec![63, 62, 61, 72]);

    transform(
        &mut s,
        c,
        vec![],
        NoteTransform::ScaleVelocity {
            factor: 2.0,
            offset: 0.0,
        },
    )
    .unwrap();
    assert!(notes_of(&s, c).iter().all(|n| n.velocity == 1.0));

    // Four undos take every transform back, one step each.
    for _ in 0..4 {
        assert!(s.undo(&me, Source::Ui));
    }
    assert_eq!(s.project(), &before);
    assert!(transform(&mut s, c, vec![9999], NoteTransform::Legato).is_err());
}

#[test]
fn legato_holds_a_chord_played_by_hand_to_the_next_one() {
    let (mut s, _, c) = arrangement();
    let me = Actor::human();
    let old: Vec<Id> = notes_of(&s, c).iter().map(|n| n.id).collect();
    let note = |pitch, start| NoteSpec {
        pitch,
        start,
        length: 0.5,
        velocity: 0.8,
    };
    s.execute(
        &me,
        Source::Ui,
        Command::RemoveNotes {
            clip: c,
            notes: old,
        },
    )
    .unwrap();
    s.execute(
        &me,
        Source::Ui,
        Command::AddNotes {
            clip: c,
            notes: vec![note(60, 0.0), note(64, 0.02), note(62, 2.0), note(65, 2.01)],
        },
    )
    .unwrap();
    transform(&mut s, c, vec![], NoteTransform::Legato).unwrap();
    let lengths: Vec<f64> = notes_of(&s, c).iter().map(|n| n.length).collect();
    for (got, want) in lengths.iter().zip([2.0, 1.98, 0.5, 0.5]) {
        assert!((got - want).abs() < 1e-9, "{lengths:?}");
    }
}

#[test]
fn notes_mute_and_unmute_in_one_undo_step() {
    let (mut s, _, c) = arrangement();
    let me = Actor::human();
    let before = s.project().clone();
    let ids: Vec<Id> = notes_of(&s, c).iter().map(|n| n.id).collect();
    let mute = |notes: Vec<Id>, muted: bool| Command::SetNotesMuted {
        clip: c,
        notes,
        muted,
    };
    s.execute(&me, Source::Ui, mute(vec![ids[0], ids[2]], true))
        .unwrap();
    let muted: Vec<bool> = notes_of(&s, c).iter().map(|n| n.muted).collect();
    assert_eq!(muted, vec![true, false, true, false]);
    // A muted note round-trips through JSON; an unmuted one leaves the field out.
    let json = serde_json::to_value(notes_of(&s, c)).unwrap();
    assert_eq!(json[0]["muted"], true);
    assert!(json[1].get("muted").is_none());
    let back: Vec<Note> = serde_json::from_value(json).unwrap();
    assert_eq!(back, notes_of(&s, c));

    // An unknown note fails the whole command and changes nothing.
    assert!(s
        .execute(&me, Source::Ui, mute(vec![ids[1], 9999], true))
        .is_err());
    assert!(!notes_of(&s, c)[1].muted);
    s.execute(&me, Source::Ui, mute(vec![ids[0]], false))
        .unwrap();
    assert!(!notes_of(&s, c)[0].muted && notes_of(&s, c)[2].muted);

    assert!(s.undo(&me, Source::Ui));
    assert!(s.undo(&me, Source::Ui));
    assert_eq!(s.project(), &before);
}

#[test]
fn quantize_and_legato() {
    let (mut s, _, c) = arrangement();
    let notes = vec![
        NoteSpec {
            pitch: 60,
            start: 0.1,
            length: 0.3,
            velocity: 0.8,
        },
        NoteSpec {
            pitch: 62,
            start: 1.4,
            length: 0.2,
            velocity: 0.8,
        },
    ];
    s.execute(
        &Actor::human(),
        Source::Ui,
        Command::SetNotes { clip: c, notes },
    )
    .unwrap();
    transform(
        &mut s,
        c,
        vec![],
        NoteTransform::Quantize {
            grid: 0.5,
            strength: 1.0,
            ends: false,
        },
    )
    .unwrap();
    let n = notes_of(&s, c);
    assert_eq!((n[0].start, n[1].start), (0.0, 1.5));
    assert!((n[0].length - 0.4).abs() < 1e-9, "the end stays put");
    transform(&mut s, c, vec![], NoteTransform::Legato).unwrap();
    let n = notes_of(&s, c);
    assert_eq!(n[0].length, 1.5);
    assert!(
        (n[1].length - 0.1).abs() < 1e-9,
        "the last keeps its length"
    );
    assert!(transform(
        &mut s,
        c,
        vec![],
        NoteTransform::Quantize {
            grid: 0.0,
            strength: 1.0,
            ends: true
        }
    )
    .is_err());
}

#[test]
fn moving_time_swaps_sections_and_undoes_in_one_step() {
    // Two sections: A (0..8, a clip at 4..12 crossing into B) and B (8..16).
    let (mut s, _, c) = arrangement();
    let me = Actor::human();
    let before = s.project().clone();
    let markers = |s: &Session| {
        s.project()
            .markers
            .iter()
            .map(|m| (m.beat, m.name.clone()))
            .collect::<Vec<_>>()
    };
    // Move B (8..16) to the start: it becomes 0..8 and A follows at 8..16.
    s.execute(
        &me,
        Source::Ui,
        Command::MoveTime {
            start: 8.0,
            end: 16.0,
            to: 0.0,
        },
    )
    .unwrap();
    assert_eq!(
        markers(&s),
        vec![(0.0, "Marker 2".into()), (8.0, "Marker 1".into())]
    );
    // The clip's B half (notes 62, 63) now opens the song; its A half follows B at 12..16.
    assert_eq!(
        spans(s.project()),
        vec![(0.0, 4.0, vec![62, 63]), (12.0, 4.0, vec![60, 61])]
    );
    assert!(s.project().clip(c).is_some(), "the left part keeps the id");
    assert!(s
        .execute(
            &me,
            Source::Ui,
            Command::MoveTime {
                start: 0.0,
                end: 8.0,
                to: 4.0
            }
        )
        .is_err());
    assert!(s.undo(&me, Source::Ui));
    assert_eq!(s.project(), &before);
}

#[test]
fn split_audio_joins_back_into_one_take() {
    let mut s = session();
    let me = Actor::human();
    let t = s
        .execute(
            &me,
            Source::Ui,
            Command::AddTrack {
                name: "Vox".into(),
                kind: TrackKind::Audio,
                color: None,
                index: None,
            },
        )
        .unwrap()
        .created[0];
    let take = |s: &mut Session, start, source: &str| {
        s.execute(
            &Actor::human(),
            Source::Ui,
            Command::AddAudioClip {
                track: t,
                start,
                length: 8.0,
                source: source.into(),
                name: None,
            },
        )
        .unwrap()
        .created[0]
    };
    let c = take(&mut s, 0.0, "vox.wav");
    let whole = s.project().clip(c).unwrap().clone();
    let right = s
        .execute(&me, Source::Ui, Command::SplitClip { clip: c, at: 3.0 })
        .unwrap()
        .created[0];
    s.execute(
        &me,
        Source::Ui,
        Command::JoinClips {
            clips: vec![c, right],
        },
    )
    .unwrap();
    assert_eq!(
        s.project().clip(c).unwrap(),
        &whole,
        "split then join is a no-op"
    );
    assert_eq!(s.project().clips.len(), 1);

    // Another take, or the same sample out of line, does not join.
    let other = take(&mut s, 8.0, "gtr.wav");
    let join = |a, b| Command::JoinClips { clips: vec![a, b] };
    assert!(s.execute(&me, Source::Ui, join(c, other)).is_err());
    let again = take(&mut s, 16.0, "vox.wav");
    assert!(s.execute(&me, Source::Ui, join(c, again)).is_err());
}

#[test]
fn trimming_a_clip_start_keeps_the_end_and_the_notes_in_place() {
    let mut s = session();
    let me = Actor::human();
    let t = add_synth_track(&mut s);
    let c = s
        .execute(
            &me,
            Source::Ui,
            Command::AddMidiClip {
                track: t,
                start: 4.0,
                length: 8.0,
                name: None,
            },
        )
        .unwrap()
        .created[0];
    let notes = (0..4)
        .map(|i| NoteSpec {
            pitch: 60 + i,
            start: i as f64 * 2.0,
            length: 1.0,
            velocity: 0.8,
        })
        .collect();
    s.execute(&me, Source::Ui, Command::AddNotes { clip: c, notes })
        .unwrap();
    s.execute(
        &me,
        Source::Ui,
        Command::TrimClipStart {
            clip: c,
            start: 7.0,
        },
    )
    .unwrap();
    let clip = s.project().clip(c).unwrap();
    assert_eq!((clip.start, clip.length), (7.0, 5.0));
    let ClipContent::Midi { notes } = &clip.content else {
        panic!()
    };
    // Notes at song beats 8 and 10 stay there (clip beats 1 and 3); 4 and 6 are gone.
    assert_eq!(
        notes.iter().map(|n| (n.pitch, n.start)).collect::<Vec<_>>(),
        vec![(62, 1.0), (63, 3.0)]
    );
    // Extending back to the left keeps them in place too.
    s.execute(
        &me,
        Source::Ui,
        Command::TrimClipStart {
            clip: c,
            start: 5.0,
        },
    )
    .unwrap();
    let ClipContent::Midi { notes } = &s.project().clip(c).unwrap().content else {
        panic!()
    };
    assert_eq!(notes[0].start, 3.0);
    assert!(
        s.execute(
            &me,
            Source::Ui,
            Command::TrimClipStart {
                clip: c,
                start: 12.0
            }
        )
        .is_err(),
        "past the end"
    );
}

#[test]
fn audio_clips_trim_into_their_sample() {
    let mut s = session();
    let me = Actor::human();
    let t = s
        .execute(
            &me,
            Source::Ui,
            Command::AddTrack {
                name: "A".into(),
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
                start: 8.0,
                length: 8.0,
                source: "loop.wav".into(),
                name: None,
            },
        )
        .unwrap()
        .created[0];
    // 120 bpm: 2 beats = 1 s into the sample.
    s.execute(
        &me,
        Source::Ui,
        Command::TrimClipStart {
            clip: c,
            start: 10.0,
        },
    )
    .unwrap();
    let audio = |s: &Session| match s.project().clip(c).unwrap().content {
        ClipContent::Audio {
            offset_seconds,
            gain_db,
            ..
        } => (offset_seconds, gain_db),
        _ => panic!(),
    };
    assert_eq!(audio(&s), (1.0, 0.0));
    // Back past the sample's start: stops at it.
    s.execute(
        &me,
        Source::Ui,
        Command::TrimClipStart {
            clip: c,
            start: 0.0,
        },
    )
    .unwrap();
    assert_eq!(s.project().clip(c).unwrap().start, 8.0);
    assert_eq!(audio(&s).0, 0.0);
    // The gain line sends set_audio_clip with only the gain.
    s.execute(
        &me,
        Source::Ui,
        Command::SetAudioClip {
            clip: c,
            offset_seconds: None,
            gain_db: Some(-40.0),
            fade_in_beats: None,
            fade_out_beats: None,
        },
    )
    .unwrap();
    assert_eq!(audio(&s), (0.0, -40.0));
}

fn pt(beat: f64, value: f32) -> AutomationPoint {
    AutomationPoint {
        beat,
        value,
        curve: 0.0,
        shape: Default::default(),
    }
}

#[test]
fn automation_lanes_add_edit_and_undo() {
    let mut s = session();
    let me = Actor::human();
    let t = add_synth_track(&mut s);
    let target = AutomationTarget::TrackVolume { track: t };
    let lane = s
        .execute(
            &me,
            Source::Ui,
            Command::AddAutomationLane {
                target: target.clone(),
                points: vec![pt(4.0, -6.0), pt(0.0, 0.0)],
            },
        )
        .unwrap()
        .created[0];
    let l = s.project().automation_lane(lane).unwrap();
    assert!(l.enabled);
    assert_eq!(l.points, vec![pt(0.0, 0.0), pt(4.0, -6.0)]);

    // One lane per target; the target must exist.
    assert!(s
        .execute(
            &me,
            Source::Ui,
            Command::AddAutomationLane {
                target,
                points: vec![]
            }
        )
        .is_err());
    assert_eq!(
        s.execute(
            &me,
            Source::Ui,
            Command::AddAutomationLane {
                target: AutomationTarget::TrackPan { track: 999 },
                points: vec![]
            }
        ),
        Err(CommandError::NoTrack(999))
    );

    // Points: replaced and sorted, clamped to the fader's range, rejected when not finite.
    s.execute(
        &me,
        Source::Ui,
        Command::SetAutomationPoints {
            lane,
            points: vec![pt(8.0, 100.0), pt(2.0, -3.0)],
        },
    )
    .unwrap();
    assert_eq!(
        s.project().automation_lane(lane).unwrap().points,
        vec![pt(2.0, -3.0), pt(8.0, 24.0)]
    );
    assert!(s
        .execute(
            &me,
            Source::Ui,
            Command::SetAutomationPoints {
                lane,
                points: vec![pt(f64::NAN, 0.0)],
            },
        )
        .is_err());
    s.execute(
        &me,
        Source::Ui,
        Command::AddAutomationPoint {
            lane,
            point: pt(4.0, -1.0),
        },
    )
    .unwrap();
    s.execute(
        &me,
        Source::Ui,
        Command::RemoveAutomationPoints {
            lane,
            from: 7.0,
            to: 9.0,
        },
    )
    .unwrap();
    assert_eq!(
        s.project().automation_lane(lane).unwrap().points,
        vec![pt(2.0, -3.0), pt(4.0, -1.0)]
    );
    s.execute(
        &me,
        Source::Ui,
        Command::SetAutomationEnabled {
            lane,
            enabled: false,
        },
    )
    .unwrap();
    assert!(!s.project().automation_lane(lane).unwrap().enabled);

    s.execute(&me, Source::Ui, Command::RemoveAutomationLane { lane })
        .unwrap();
    assert!(s.project().automation.is_empty());
    assert!(s.undo(&me, Source::Ui));
    assert!(s.project().automation_lane(lane).is_some());

    // Projects without automation still load and save without the field.
    let mut v = serde_json::to_value(Project::default()).unwrap();
    assert!(v.get("automation").is_none());
    v.as_object_mut().unwrap().remove("automation");
    let old: Project = serde_json::from_value(v).unwrap();
    assert!(old.automation.is_empty());
    let p = s.project();
    let back: Project = serde_json::from_str(&serde_json::to_string(p).unwrap()).unwrap();
    assert_eq!(&back, p);
}

#[test]
fn removing_a_track_or_device_removes_its_lanes_and_undo_restores_them() {
    let mut s = session();
    let me = Actor::human();
    let t = add_synth_track(&mut s);
    let synth = s
        .execute(
            &me,
            Source::Ui,
            Command::SetInstrument {
                track: t,
                kind: "synth.basic".into(),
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
                kind: "fx.delay".into(),
                name: None,
                index: None,
            },
        )
        .unwrap()
        .created[0];
    for target in [
        AutomationTarget::TrackPan { track: t },
        AutomationTarget::DeviceParam {
            device: synth,
            param: "cutoff".into(),
        },
        AutomationTarget::DeviceParam {
            device: fx,
            param: "mix".into(),
        },
        AutomationTarget::MasterVolume,
    ] {
        s.execute(
            &me,
            Source::Ui,
            Command::AddAutomationLane {
                target,
                points: vec![pt(0.0, 0.5)],
            },
        )
        .unwrap();
    }
    assert_eq!(s.project().automation.len(), 4);

    s.execute(&me, Source::Ui, Command::RemoveDevice { device: fx })
        .unwrap();
    assert_eq!(s.project().automation.len(), 3);
    s.execute(&me, Source::Ui, Command::RemoveTrack { track: t })
        .unwrap();
    // The track's pan and its instrument's lane went with it.
    assert_eq!(
        s.project()
            .automation
            .iter()
            .map(|l| &l.target)
            .collect::<Vec<_>>(),
        vec![&AutomationTarget::MasterVolume]
    );
    assert!(s.undo(&me, Source::Ui));
    assert_eq!(s.project().automation.len(), 3);
}

#[test]
fn duplicating_a_track_copies_its_automation() {
    let mut s = session();
    let me = Actor::human();
    let t = add_synth_track(&mut s);
    let synth = s
        .execute(
            &me,
            Source::Ui,
            Command::SetInstrument {
                track: t,
                kind: "synth.basic".into(),
                name: None,
            },
        )
        .unwrap()
        .created[0];
    for target in [
        AutomationTarget::TrackVolume { track: t },
        AutomationTarget::DeviceParam {
            device: synth,
            param: "cutoff".into(),
        },
        AutomationTarget::MasterVolume,
    ] {
        s.execute(
            &me,
            Source::Ui,
            Command::AddAutomationLane {
                target,
                points: vec![pt(0.0, -3.0), pt(4.0, -9.0)],
            },
        )
        .unwrap();
    }
    let copy = s
        .execute(
            &me,
            Source::Ui,
            Command::DuplicateTrack {
                track: t,
                name: None,
            },
        )
        .unwrap()
        .created[0];
    let new_synth = s
        .project()
        .track(copy)
        .unwrap()
        .instrument
        .as_ref()
        .unwrap()
        .id;
    let p = s.project();
    assert_eq!(p.automation.len(), 5, "the master lane is not copied");
    let vol = p
        .lane_for(&AutomationTarget::TrackVolume { track: copy })
        .unwrap();
    assert_eq!(vol.points, vec![pt(0.0, -3.0), pt(4.0, -9.0)]);
    assert!(p
        .lane_for(&AutomationTarget::DeviceParam {
            device: new_synth,
            param: "cutoff".into(),
        })
        .is_some());
    let ids: std::collections::HashSet<Id> = p.automation.iter().map(|l| l.id).collect();
    assert_eq!(ids.len(), 5);
    assert!(s.undo(&me, Source::Ui));
    assert_eq!(s.project().automation.len(), 3);
}

#[test]
fn time_edits_move_automation_with_the_song() {
    let mut s = session();
    let me = Actor::human();
    let t = add_synth_track(&mut s);
    let lane = s
        .execute(
            &me,
            Source::Ui,
            Command::AddAutomationLane {
                target: AutomationTarget::TrackPan { track: t },
                points: vec![pt(0.0, -1.0), pt(8.0, 1.0)],
            },
        )
        .unwrap()
        .created[0];
    let points = |s: &Session| -> Vec<(f64, f32)> {
        s.project()
            .automation_lane(lane)
            .unwrap()
            .points
            .iter()
            .map(|q| (q.beat, q.value))
            .collect()
    };
    // Inserting 4 beats at 4 holds the value there (0) across the gap.
    let ins = Command::InsertTime {
        at: 4.0,
        length: 4.0,
    };
    s.execute(&me, Source::Ui, ins).unwrap();
    assert_eq!(
        points(&s),
        [(0.0, -1.0), (4.0, 0.0), (8.0, 0.0), (12.0, 1.0)]
    );
    // Removing that time again leaves the original ramp (with a point where it was cut).
    let rem = Command::RemoveTime {
        start: 4.0,
        end: 8.0,
    };
    s.execute(&me, Source::Ui, rem).unwrap();
    assert_eq!(points(&s), [(0.0, -1.0), (4.0, 0.0), (8.0, 1.0)]);
    // Duplicating 0..4 plays the first half of the ramp again at 4.
    let dup = Command::DuplicateTime {
        start: 0.0,
        end: 4.0,
    };
    s.execute(&me, Source::Ui, dup).unwrap();
    let p = points(&s);
    assert_eq!(p.first(), Some(&(0.0, -1.0)));
    assert_eq!(p.last(), Some(&(12.0, 1.0)));
    assert!(p.contains(&(4.0, -1.0)), "{p:?}");
    assert!(p.windows(2).all(|w| w[0].0 <= w[1].0));
    for _ in 0..3 {
        assert!(s.undo(&me, Source::Ui));
    }
    assert_eq!(points(&s), [(0.0, -1.0), (8.0, 1.0)]);
}

#[test]
fn strip_trim_phase_width_and_pan_law_clamp_and_undo() {
    let mut s = session();
    let me = Actor::human();
    let t = add_synth_track(&mut s);
    let before = s.project().clone();
    for cmd in [
        Command::SetTrackTrim {
            track: t,
            trim_db: 40.0,
        },
        Command::SetTrackPhase {
            track: t,
            invert: true,
        },
        Command::SetTrackWidth {
            track: t,
            width: 3.0,
        },
        Command::SetPanLaw {
            law: PanLaw::Minus4_5,
        },
    ] {
        s.execute(&me, Source::Ui, cmd).unwrap();
    }
    let bus = &s.project().track(t).unwrap().bus;
    assert_eq!(
        (bus.trim_db, bus.phase_invert, bus.width),
        (24.0, true, 2.0)
    );
    assert_eq!(s.project().pan_law, PanLaw::Minus4_5);
    for bad in [
        Command::SetTrackTrim {
            track: t,
            trim_db: f32::NAN,
        },
        Command::SetTrackWidth {
            track: t,
            width: f32::INFINITY,
        },
    ] {
        assert!(s.execute(&me, Source::Ui, bad).is_err());
    }
    for _ in 0..4 {
        assert!(s.undo(&me, Source::Ui));
    }
    assert_eq!(s.project(), &before);
}

#[test]
fn old_projects_open_with_a_neutral_strip() {
    let mut p = Project::default();
    p.tracks.push(Track {
        id: 1,
        name: "A".into(),
        kind: TrackKind::Audio,
        color: "#fff".into(),
        instrument: None,
        bus: Bus::default(),
        mute: false,
        solo: false,
        armed: false,
        group: None,
        frozen: None,
        sends: Vec::new(),
        solo_safe: false,
        link: None,
        vca: None,
        icon: None,
        automation_mode: Default::default(),
    });
    let json = serde_json::to_string(&p).unwrap();
    // Defaults are left out, so a project saved before the strip had them reads the same.
    assert!(!json.contains("trim_db") && !json.contains("width") && !json.contains("pan_law"));
    let back: Project = serde_json::from_str(&json).unwrap();
    assert_eq!(back.tracks[0].bus.width, 1.0);
    assert_eq!(back, p);
}

#[test]
fn removing_the_tempo_change_at_a_beat_that_is_not_a_number_removes_nothing() {
    let mut p = Project::default();
    for beat in [4.0, 8.0] {
        apply(&mut p, &Command::AddTempoChange { beat, bpm: 100.0 }).unwrap();
    }
    for beat in [f64::NAN, f64::INFINITY] {
        assert!(apply(&mut p, &Command::RemoveTempoChange { beat }).is_err());
    }
    assert_eq!(p.tempo_changes.len(), 2);
}

#[test]
fn controller_lanes_set_replace_remove_split_and_undo() {
    let mut s = session();
    let me = Actor::human();
    let t = add_synth_track(&mut s);
    let clip = s
        .execute(
            &me,
            Source::Ui,
            Command::AddMidiClip {
                track: t,
                start: 0.0,
                length: 4.0,
                name: None,
            },
        )
        .unwrap()
        .created[0];
    let pt = |beat, value| ControlPoint { beat, value };
    let bend = |points: Vec<ControlPoint>| Command::SetControllerLane {
        clip,
        controller: Controller::PitchBend,
        points,
    };
    s.execute(&me, Source::Ui, bend(vec![pt(4.0, 1.0), pt(0.0, -1.0)]))
        .unwrap();
    let lanes = &s.project().clip(clip).unwrap().controllers;
    assert_eq!(lanes.len(), 1);
    assert_eq!(lanes[0].points[0], pt(0.0, -1.0), "points are sorted");
    assert_eq!(lanes[0].value_at(2.0), 0.0);

    // A second controller is its own lane; out-of-range values are refused.
    let modw = Command::SetControllerLane {
        clip,
        controller: Controller::Cc { number: 1 },
        points: vec![pt(0.0, 0.5)],
    };
    s.execute(&me, Source::Ui, modw).unwrap();
    assert_eq!(s.project().clip(clip).unwrap().controllers.len(), 2);
    assert!(s
        .execute(&me, Source::Ui, bend(vec![pt(0.0, 2.0)]))
        .is_err());

    // Splitting keeps the curve where it was in the song.
    let right = s
        .execute(&me, Source::Ui, Command::SplitClip { clip, at: 2.0 })
        .unwrap()
        .created[0];
    let r = s.project().clip(right).unwrap();
    let rb = r
        .controllers
        .iter()
        .find(|l| l.controller == Controller::PitchBend)
        .unwrap();
    assert_eq!(rb.value_at(0.0), 0.0);
    assert_eq!(rb.value_at(2.0), 1.0);
    assert!(s.undo(&me, Source::Ui));

    // No points removes the lane; one undo brings it back.
    s.execute(&me, Source::Ui, bend(vec![])).unwrap();
    let lanes = &s.project().clip(clip).unwrap().controllers;
    assert!(lanes.iter().all(|l| l.controller != Controller::PitchBend));
    assert!(s.undo(&me, Source::Ui));
    assert_eq!(s.project().clip(clip).unwrap().controllers.len(), 2);

    // Joining the split parts puts the curve back together.
    let right = s
        .execute(&me, Source::Ui, Command::SplitClip { clip, at: 1.0 })
        .unwrap()
        .created[0];
    s.execute(
        &me,
        Source::Ui,
        Command::JoinClips {
            clips: vec![clip, right],
        },
    )
    .unwrap();
    let c = s.project().clip(clip).unwrap();
    let jb = c
        .controllers
        .iter()
        .find(|l| l.controller == Controller::PitchBend)
        .unwrap();
    assert!((jb.value_at(3.0) - 0.5).abs() < 1e-6);
}

#[test]
fn controller_lanes_round_trip_as_json() {
    let cmd = Command::SetControllerLane {
        clip: 3,
        controller: Controller::Cc { number: 74 },
        points: vec![ControlPoint {
            beat: 1.0,
            value: 0.25,
        }],
    };
    let json = serde_json::to_string(&cmd).unwrap();
    assert!(json.contains("\"set_controller_lane\""), "{json}");
    assert_eq!(serde_json::from_str::<Command>(&json).unwrap(), cmd);
    // Old projects have no lanes.
    let clip: Clip = serde_json::from_str(
        r#"{"id":1,"track":2,"name":"p","start":0,"length":4,"content":{"type":"midi","notes":[]}}"#,
    )
    .unwrap();
    assert!(clip.controllers.is_empty());
}

#[test]
fn project_info_sets_given_fields_and_undoes() {
    let mut s = Session::new(Project::default());
    let h = Actor::human();
    s.execute(
        &h,
        Source::Ui,
        Command::SetProjectInfo {
            artist: Some("  Nerve  ".into()),
            genre: Some("Lo-fi".into()),
            key: None,
            notes: Some("bridge needs work\n\n".into()),
            tags: Some(vec![
                "chill".into(),
                " ".into(),
                "Chill".into(),
                "rain".into(),
            ]),
        },
    )
    .unwrap();
    let info = &s.project().info;
    assert_eq!(info.artist, "Nerve");
    assert_eq!(info.genre, "Lo-fi");
    assert_eq!(info.notes, "bridge needs work");
    assert_eq!(info.tags, ["chill", "rain"]);
    // Only the fields given change.
    s.execute(
        &h,
        Source::Ui,
        Command::SetProjectInfo {
            artist: None,
            genre: None,
            key: Some("F minor".into()),
            notes: None,
            tags: None,
        },
    )
    .unwrap();
    assert_eq!(s.project().info.artist, "Nerve");
    assert_eq!(s.project().info.key, "F minor");
    // Too long is refused and changes nothing.
    assert!(s
        .execute(
            &h,
            Source::Ui,
            Command::SetProjectInfo {
                artist: Some("x".repeat(ProjectInfo::MAX_FIELD + 1)),
                genre: None,
                key: None,
                notes: None,
                tags: None,
            },
        )
        .is_err());
    assert!(s.undo(&h, Source::Ui));
    assert!(s.undo(&h, Source::Ui));
    assert!(s.project().info.is_empty());
    // An empty info is left out of the saved project, and old projects load without it.
    let v = serde_json::to_value(s.project()).unwrap();
    assert!(v.get("info").is_none());
}

/// Duplicating a group copies the tracks inside it, nested groups too, into the copy and after
/// the group's last track; it used to make an empty group wedged between the original group
/// and its first track. One undo takes it all back.
#[test]
fn duplicating_a_group_copies_the_tracks_inside_it() {
    let mut s = session();
    let me = Actor::human();
    let a = add_synth_track(&mut s);
    let b = add_synth_track(&mut s);
    let after = add_synth_track(&mut s);
    let inner = s
        .execute(
            &me,
            Source::Ui,
            Command::GroupTracks {
                tracks: vec![b],
                name: Some("Inner".into()),
            },
        )
        .unwrap()
        .created[0];
    let outer = s
        .execute(
            &me,
            Source::Ui,
            Command::GroupTracks {
                tracks: vec![a, inner],
                name: Some("Outer".into()),
            },
        )
        .unwrap()
        .created[0];
    let before = s.project().clone();
    let order = |p: &Project| p.tracks.iter().map(|t| t.id).collect::<Vec<_>>();
    assert_eq!(order(&before), vec![outer, a, inner, b, after]);

    let out = s
        .execute(
            &me,
            Source::Ui,
            Command::DuplicateTrack {
                track: outer,
                name: None,
            },
        )
        .unwrap();
    let p = s.project();
    assert_eq!(p.tracks.len(), 9);
    let copies = &p.tracks[5..8];
    let outer2 = &p.tracks[4];
    assert_eq!(outer2.id, out.created[0]);
    assert_eq!(
        (outer2.name.as_str(), outer2.kind),
        ("Outer 2", TrackKind::Group)
    );
    assert_eq!(
        p.tracks[8].id, after,
        "the copies come before the next track"
    );
    // Each copy is in the copy of its own group.
    assert_eq!(copies[0].group, Some(outer2.id));
    assert_eq!(
        (copies[1].kind, copies[1].group),
        (TrackKind::Group, Some(outer2.id))
    );
    assert_eq!(copies[2].group, Some(copies[1].id));
    // The originals are untouched.
    assert_eq!(&p.tracks[..4], &before.tracks[..4]);

    assert!(s.undo(&me, Source::Ui));
    assert_eq!(s.project(), &before);
}

#[test]
fn relink_audio_repoints_every_clip_of_a_file_in_one_undo_step() {
    let mut s = Session::new(Project::default());
    let h = Actor::human();
    let t = s
        .execute(
            &h,
            Source::Ui,
            Command::AddTrack {
                name: "Loops".into(),
                kind: TrackKind::Audio,
                color: None,
                index: None,
            },
        )
        .unwrap()
        .created[0];
    for (start, source) in [
        (0.0, "/old/break.wav"),
        (4.0, "/old/break.wav"),
        (8.0, "pad.wav"),
    ] {
        s.execute(
            &h,
            Source::Ui,
            Command::AddAudioClip {
                track: t,
                start,
                length: 4.0,
                source: source.into(),
                name: None,
            },
        )
        .unwrap();
    }
    let relink = |from: &str, to: &str| Command::RelinkAudio {
        from: from.into(),
        to: to.into(),
    };
    s.execute(
        &h,
        Source::Ui,
        relink("/old/break.wav", "samples/break.wav"),
    )
    .unwrap();
    let sources: Vec<String> = s
        .project()
        .clips
        .iter()
        .filter_map(|c| match &c.content {
            ClipContent::Audio { source, .. } => Some(source.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        sources,
        ["samples/break.wav", "samples/break.wav", "pad.wav"]
    );
    assert!(s
        .execute(&h, Source::Ui, relink("missing.wav", "x.wav"))
        .is_err());
    assert!(s.execute(&h, Source::Ui, relink("pad.wav", " ")).is_err());
    s.undo(&h, Source::Ui);
    assert!(s.project().clips.iter().take(2).all(|c| matches!(
        &c.content,
        ClipContent::Audio { source, .. } if source == "/old/break.wav"
    )));
}

#[test]
fn solo_safe_and_link_groups_set_and_undo() {
    let mut s = session();
    let me = Actor::human();
    let t = add_synth_track(&mut s);
    let before = s.project().clone();
    s.execute(
        &me,
        Source::Ui,
        Command::SetTrackSoloSafe {
            track: t,
            safe: true,
        },
    )
    .unwrap();
    s.execute(
        &me,
        Source::Ui,
        Command::SetTrackLink {
            track: t,
            link: Some(2),
        },
    )
    .unwrap();
    let tr = s.project().track(t).unwrap();
    assert!(tr.solo_safe);
    assert_eq!(tr.link, Some(2));
    assert!(s
        .execute(
            &me,
            Source::Ui,
            Command::SetTrackLink {
                track: t,
                link: Some(26)
            }
        )
        .is_err());
    assert!(s.undo(&me, Source::Ui) && s.undo(&me, Source::Ui));
    assert_eq!(s.project(), &before);
}

#[test]
fn removing_a_sliver_of_time_never_moves_a_clip_before_zero() {
    let mut s = session();
    let me = Actor::human();
    let t = add_synth_track(&mut s);
    s.execute(
        &me,
        Source::Ui,
        Command::AddMidiClip {
            track: t,
            start: 0.0,
            length: 4.0,
            name: None,
        },
    )
    .unwrap();
    s.execute(
        &me,
        Source::Ui,
        Command::RemoveTime {
            start: -0.0,
            end: 1e-120,
        },
    )
    .unwrap();
    assert!(s.project().clips.iter().all(|c| c.start >= 0.0));
}

#[test]
fn vcas_assign_level_mute_and_go_without_moving_faders() {
    let mut s = session();
    let me = Actor::human();
    let a = add_synth_track(&mut s);
    let b = add_synth_track(&mut s);
    let before = s.project().clone();
    let vca = s
        .execute(
            &me,
            Source::Ui,
            Command::AddVca {
                name: None,
                tracks: vec![a, b],
            },
        )
        .unwrap()
        .created[0];
    s.execute(
        &me,
        Source::Ui,
        Command::SetVcaVolume {
            vca,
            volume_db: -6.0,
        },
    )
    .unwrap();
    s.execute(&me, Source::Ui, Command::SetVcaMute { vca, mute: true })
        .unwrap();
    let p = s.project();
    assert_eq!(p.vca(vca).unwrap().name, "VCA 1");
    assert_eq!(p.vca_gain(p.track(a).unwrap()), (-6.0, true));
    assert_eq!(p.track(b).unwrap().bus.volume_db, 0.0);
    s.execute(
        &me,
        Source::Ui,
        Command::SetTrackVca {
            track: b,
            vca: None,
        },
    )
    .unwrap();
    assert!(s
        .execute(
            &me,
            Source::Ui,
            Command::SetTrackVca {
                track: b,
                vca: Some(9999)
            }
        )
        .is_err());
    s.execute(&me, Source::Ui, Command::RemoveVca { vca })
        .unwrap();
    assert!(s.project().tracks.iter().all(|t| t.vca.is_none()));
    for _ in 0..5 {
        assert!(s.undo(&me, Source::Ui));
    }
    assert_eq!(s.project(), &before);
}

#[test]
fn a_mixer_scene_recalls_the_console_in_one_undo_step() {
    let mut s = session();
    let me = Actor::human();
    let t = add_synth_track(&mut s);
    let ret = s
        .execute(
            &me,
            Source::Ui,
            Command::AddTrack {
                name: "Verb".into(),
                kind: TrackKind::Return,
                color: None,
                index: None,
            },
        )
        .unwrap()
        .created[0];
    let send = |level_db| Command::SetSend {
        track: t,
        target: ret,
        level_db,
        pre_fader: false,
    };
    s.execute(&me, Source::Ui, send(-10.0)).unwrap();
    s.execute(
        &me,
        Source::Ui,
        Command::SetTrackVolume {
            track: t,
            volume_db: -3.0,
        },
    )
    .unwrap();
    let scene = s
        .execute(
            &me,
            Source::Ui,
            Command::SaveMixerScene {
                name: None,
                scene: None,
            },
        )
        .unwrap()
        .created[0];
    let saved = s.project().clone();
    s.execute(
        &me,
        Source::Ui,
        Command::SetTrackVolume {
            track: t,
            volume_db: -20.0,
        },
    )
    .unwrap();
    s.execute(
        &me,
        Source::Ui,
        Command::SetTrackMute {
            track: t,
            mute: true,
        },
    )
    .unwrap();
    s.execute(
        &me,
        Source::Ui,
        Command::RemoveSend {
            track: t,
            target: ret,
        },
    )
    .unwrap();
    s.execute(
        &me,
        Source::Ui,
        Command::SetMasterVolume { volume_db: -6.0 },
    )
    .unwrap();
    let changed = s.project().clone();
    s.execute(&me, Source::Ui, Command::RecallMixerScene { scene })
        .unwrap();
    assert_eq!(s.project().tracks, saved.tracks);
    assert_eq!(s.project().master, saved.master);
    assert_eq!(s.project().scenes[0].name, "Scene 1");
    assert!(s.undo(&me, Source::Ui));
    assert_eq!(s.project(), &changed);
    assert!(s
        .execute(&me, Source::Ui, Command::RecallMixerScene { scene: 4242 })
        .is_err());
}

#[test]
fn track_icons_set_clear_and_stay_short() {
    let mut s = session();
    let me = Actor::human();
    let t = add_synth_track(&mut s);
    let icon = |icon: Option<&str>| Command::SetTrackIcon {
        track: t,
        icon: icon.map(str::to_string),
    };
    s.execute(&me, Source::Ui, icon(Some(" kick "))).unwrap();
    assert_eq!(s.project().track(t).unwrap().icon.as_deref(), Some("kick"));
    s.execute(&me, Source::Ui, icon(Some(""))).unwrap();
    assert_eq!(s.project().track(t).unwrap().icon, None);
    assert!(s
        .execute(&me, Source::Ui, icon(Some(&"x".repeat(33))))
        .is_err());
    assert!(s.undo(&me, Source::Ui));
    assert_eq!(s.project().track(t).unwrap().icon.as_deref(), Some("kick"));
}

fn automation_points_keep_their_shape_and_linear_is_left_out_of_the_json() {
    let mut s = session();
    let t = add_synth_track(&mut s);
    let mut a = pt(0.0, -6.0);
    a.shape = CurveShape::SCurve;
    a.curve = 0.4;
    let lane = s
        .execute(
            &Actor::human(),
            Source::Ui,
            Command::AddAutomationLane {
                target: AutomationTarget::TrackVolume { track: t },
                points: vec![a, pt(4.0, 0.0)],
            },
        )
        .unwrap()
        .created[0];
    let l = s.project().automation_lane(lane).unwrap();
    assert_eq!(l.points[0].shape, CurveShape::SCurve);
    let json = serde_json::to_value(&l.points).unwrap();
    assert_eq!(json[0]["shape"], "s_curve");
    assert!(json[1].get("shape").is_none());
    let back: Vec<AutomationPoint> = serde_json::from_value(json).unwrap();
    assert_eq!(back, l.points);
    // Halfway through an S-curve is halfway between the values; a step holds.
    assert!((automation_value(&l.points, 2.0) + 3.0).abs() < 1e-5);
    let step = [
        AutomationPoint {
            shape: CurveShape::Step,
            ..pt(0.0, 1.0)
        },
        pt(1.0, 5.0),
    ];
    assert_eq!(automation_value(&step, 0.99), 1.0);
    assert_eq!(automation_value(&step, 1.0), 5.0);
}

#[test]
fn automation_modes_set_undo_and_stay_out_of_old_json() {
    let mut s = session();
    let me = Actor::human();
    let t = add_synth_track(&mut s);
    let fx = s
        .execute(
            &me,
            Source::Ui,
            Command::AddEffect {
                track: None,
                kind: "fx.delay".into(),
                name: None,
                index: None,
            },
        )
        .unwrap()
        .created[0];
    let before = s.project().clone();
    // Read is the default and is left out of the JSON, so old projects are unchanged.
    let json = serde_json::to_value(&before).unwrap();
    assert!(json.get("master_automation_mode").is_none());
    assert!(json["tracks"][0].get("automation_mode").is_none());
    assert_eq!(before.tracks[0].automation_mode, AutomationMode::Read);

    let set = |track, mode| Command::SetAutomationMode { track, mode };
    s.execute(&me, Source::Ui, set(Some(t), AutomationMode::Trim))
        .unwrap();
    s.execute(&me, Source::Ui, set(None, AutomationMode::Off))
        .unwrap();
    let p = s.project();
    assert_eq!(p.tracks[0].automation_mode, AutomationMode::Trim);
    assert_eq!(p.master_automation_mode, AutomationMode::Off);
    let pan = AutomationTarget::TrackPan { track: t };
    assert_eq!(p.automation_mode_for(&pan), AutomationMode::Trim);
    let master_fx = AutomationTarget::DeviceParam {
        device: fx,
        param: "mix".into(),
    };
    assert_eq!(p.automation_mode_for(&master_fx), AutomationMode::Off);
    let json = serde_json::to_value(p).unwrap();
    assert_eq!(json["tracks"][0]["automation_mode"], "trim");
    assert_eq!(json["master_automation_mode"], "off");
    let back: Project = serde_json::from_value(json).unwrap();
    assert_eq!(&back, p);

    assert_eq!(
        s.execute(&me, Source::Ui, set(Some(999), AutomationMode::Write)),
        Err(CommandError::NoTrack(999))
    );
    assert!(s.undo(&me, Source::Ui));
    assert!(s.undo(&me, Source::Ui));
    assert_eq!(s.project(), &before);
    assert!(s.redo(&me, Source::Ui));
    assert_eq!(s.project().tracks[0].automation_mode, AutomationMode::Trim);
}

fn ramp(n: usize, from: f64, to: f64, a: f32, b: f32) -> Vec<AutomationPoint> {
    (0..n)
        .map(|i| {
            let t = i as f64 / (n - 1) as f64;
            pt(from + (to - from) * t, a + (b - a) * t as f32)
        })
        .collect()
}

#[test]
fn a_dense_recorded_ramp_thins_to_its_ends() {
    let mut s = session();
    let me = Actor::human();
    let t = add_synth_track(&mut s);
    let target = AutomationTarget::TrackVolume { track: t };
    // A recorded pass makes the lane: 200 points of one straight fade.
    let lane = s
        .execute(
            &me,
            Source::Ui,
            Command::WriteAutomation {
                target: target.clone(),
                from: 0.0,
                to: 4.0,
                points: ramp(200, 0.0, 4.0, 0.0, -24.0),
                thin: None,
            },
        )
        .unwrap()
        .created[0];
    assert_eq!(s.project().automation_lane(lane).unwrap().points.len(), 200);
    let before = s.project().clone();
    s.execute(
        &me,
        Source::Ui,
        Command::ThinAutomation {
            lane,
            from: None,
            to: None,
            tolerance: 0.001,
        },
    )
    .unwrap();
    assert_eq!(
        s.project().automation_lane(lane).unwrap().points,
        vec![pt(0.0, 0.0), pt(4.0, -24.0)]
    );
    assert!(s.undo(&me, Source::Ui));
    assert_eq!(s.project(), &before);

    // Thinning in the pass itself; a bend and a step survive, the dense lines do not.
    let pan = AutomationTarget::TrackPan { track: t };
    let mut points = ramp(50, 0.0, 1.0, -1.0, 0.0);
    points.extend(ramp(50, 1.0, 2.0, 0.0, 0.0).into_iter().skip(1));
    points.push(pt(2.0, 1.0));
    points.push(pt(3.0, 1.0));
    s.execute(
        &me,
        Source::Ui,
        Command::WriteAutomation {
            target: pan.clone(),
            from: 0.0,
            to: 3.0,
            points,
            thin: Some(0.01),
        },
    )
    .unwrap();
    assert_eq!(
        s.project().lane_for(&pan).unwrap().points,
        vec![
            pt(0.0, -1.0),
            pt(1.0, 0.0),
            pt(2.0, 0.0),
            pt(2.0, 1.0),
            pt(3.0, 1.0)
        ]
    );
    // A tolerance that is not a number changes nothing.
    assert!(s
        .execute(
            &me,
            Source::Ui,
            Command::ThinAutomation {
                lane,
                from: None,
                to: None,
                tolerance: f32::NAN,
            },
        )
        .is_err());
}

#[test]
fn a_pass_in_the_middle_leaves_the_outside_untouched_and_continuous() {
    let mut s = session();
    let me = Actor::human();
    let t = add_synth_track(&mut s);
    let target = AutomationTarget::TrackVolume { track: t };
    let lane = s
        .execute(
            &me,
            Source::Ui,
            Command::AddAutomationLane {
                target: target.clone(),
                points: vec![pt(0.0, 0.0), pt(8.0, -24.0)],
            },
        )
        .unwrap()
        .created[0];
    let old = s.project().automation_lane(lane).unwrap().points.clone();
    let before = s.project().clone();
    // A touch pass from beat 2 to 4 that pulls the fader down to -30 dB.
    let out = s
        .execute(
            &me,
            Source::Ui,
            Command::WriteAutomation {
                target: target.clone(),
                from: 2.0,
                to: 4.0,
                points: vec![pt(2.5, -30.0), pt(3.5, -30.0)],
                thin: None,
            },
        )
        .unwrap();
    assert!(out.created.is_empty(), "the lane was there");
    let new = s.project().automation_lane(lane).unwrap().points.clone();
    for i in 0..=32 {
        let b = i as f64 / 4.0;
        if (2.0..=4.0).contains(&b) && b != 2.0 && b != 4.0 {
            continue;
        }
        let (was, now) = (automation_value(&old, b), automation_value(&new, b));
        assert!((was - now).abs() < 1e-4, "beat {b}: {was} -> {now}");
    }
    assert_eq!(automation_value(&new, 3.0), -30.0);
    assert_eq!(new.len(), 6);

    // A pass that starts and ends on the lane's own values needs no hold points.
    s.execute(
        &me,
        Source::Ui,
        Command::WriteAutomation {
            target: target.clone(),
            from: 5.0,
            to: 6.0,
            points: vec![pt(5.0, -15.0), pt(5.5, -40.0), pt(6.0, -18.0)],
            thin: None,
        },
    )
    .unwrap();
    assert_eq!(s.project().automation_lane(lane).unwrap().points.len(), 9);
    // Points outside the pass are refused.
    assert!(s
        .execute(
            &me,
            Source::Ui,
            Command::WriteAutomation {
                target: target.clone(),
                from: 5.0,
                to: 6.0,
                points: vec![pt(7.0, 0.0)],
                thin: None,
            },
        )
        .is_err());
    assert!(s.undo(&me, Source::Ui));
    assert!(s.undo(&me, Source::Ui));
    assert_eq!(s.project(), &before);

    // A step lane goes on holding on both sides of a pass, from the value before its edge.
    let pan = AutomationTarget::TrackPan { track: t };
    let step = |beat, value| AutomationPoint {
        shape: CurveShape::Step,
        ..pt(beat, value)
    };
    s.execute(
        &me,
        Source::Ui,
        Command::AddAutomationLane {
            target: pan.clone(),
            points: vec![
                step(0.0, -1.0),
                step(2.0, -1.0),
                step(2.0, 0.5),
                pt(8.0, 1.0),
            ],
        },
    )
    .unwrap();
    s.execute(
        &me,
        Source::Ui,
        Command::WriteAutomation {
            target: pan.clone(),
            from: 2.0,
            to: 4.0,
            points: vec![pt(3.0, 0.0)],
            thin: None,
        },
    )
    .unwrap();
    let p = &s.project().lane_for(&pan).unwrap().points;
    assert_eq!(automation_value(p, 1.9), -1.0);
    assert_eq!(automation_value(p, 4.0), 0.5);
    assert_eq!(automation_value(p, 7.9), 0.5);
}

#[test]
fn removing_a_vanishing_span_at_the_start_leaves_no_clip_before_zero() {
    let mut s = session();
    let t = add_synth_track(&mut s);
    s.execute(
        &Actor::human(),
        Source::Ui,
        Command::AddMidiClip {
            track: t,
            start: 0.0,
            length: 4.0,
            name: None,
        },
    )
    .unwrap();
    s.execute(
        &Actor::human(),
        Source::Ui,
        Command::RemoveTime {
            start: -0.0,
            end: 1e-120,
        },
    )
    .unwrap();
    assert!(s.project().clips.iter().all(|c| c.start >= 0.0));
}

/// A track sending to a return: `(track, return)`.
fn track_with_send(s: &mut Session) -> (Id, Id) {
    let me = Actor::human();
    let t = add_synth_track(s);
    let r = s
        .execute(
            &me,
            Source::Ui,
            Command::AddTrack {
                name: "Verb".into(),
                kind: TrackKind::Return,
                color: None,
                index: None,
            },
        )
        .unwrap()
        .created[0];
    s.execute(
        &me,
        Source::Ui,
        Command::SetSend {
            track: t,
            target: r,
            level_db: -12.0,
            pre_fader: false,
        },
    )
    .unwrap();
    (t, r)
}

#[test]
fn send_lanes_need_the_send_clamp_and_undo() {
    let mut s = session();
    let me = Actor::human();
    let (t, r) = track_with_send(&mut s);
    let other = add_synth_track(&mut s);
    // No send from `other` to the return, and none from `t` to a track that is not one.
    for target in [
        AutomationTarget::SendLevel {
            track: other,
            target: r,
        },
        AutomationTarget::SendLevel {
            track: t,
            target: other,
        },
    ] {
        assert!(s
            .execute(
                &me,
                Source::Ui,
                Command::AddAutomationLane {
                    target: target.clone(),
                    points: vec![pt(0.0, 0.0)],
                },
            )
            .is_err());
        assert!(s
            .execute(
                &me,
                Source::Ui,
                Command::WriteAutomation {
                    target,
                    from: 0.0,
                    to: 4.0,
                    points: vec![pt(0.0, 0.0)],
                    thin: None,
                },
            )
            .is_err());
    }
    let target = AutomationTarget::SendLevel {
        track: t,
        target: r,
    };
    s.execute(
        &me,
        Source::Ui,
        Command::WriteAutomation {
            target: target.clone(),
            from: 0.0,
            to: 4.0,
            points: vec![pt(0.0, -200.0), pt(4.0, 50.0)],
            thin: None,
        },
    )
    .unwrap();
    let lane = s.project().lane_for(&target).unwrap();
    assert_eq!(lane.points, vec![pt(0.0, -144.0), pt(4.0, 24.0)]);
    assert_eq!(
        s.project().automation_mode_for(&target),
        AutomationMode::Read
    );
    s.execute(
        &me,
        Source::Ui,
        Command::SetAutomationMode {
            track: Some(t),
            mode: AutomationMode::Trim,
        },
    )
    .unwrap();
    assert_eq!(
        s.project().automation_mode_for(&target),
        AutomationMode::Trim
    );
    assert!(s.undo(&me, Source::Ui));
    assert!(s.undo(&me, Source::Ui));
    assert!(s.project().lane_for(&target).is_none());
    // The serde tag the UI mirrors.
    let json = serde_json::to_value(&target).unwrap();
    assert_eq!(json["type"], "send_level");
}

#[test]
fn removing_a_send_or_its_return_prunes_its_lane() {
    let mut s = session();
    let me = Actor::human();
    let (t, r) = track_with_send(&mut s);
    let target = AutomationTarget::SendLevel {
        track: t,
        target: r,
    };
    s.execute(
        &me,
        Source::Ui,
        Command::AddAutomationLane {
            target: target.clone(),
            points: vec![pt(0.0, -6.0)],
        },
    )
    .unwrap();
    s.execute(
        &me,
        Source::Ui,
        Command::RemoveSend {
            track: t,
            target: r,
        },
    )
    .unwrap();
    assert!(s.project().automation.is_empty());
    assert!(s.undo(&me, Source::Ui));
    assert!(s.project().lane_for(&target).is_some());

    s.execute(&me, Source::Ui, Command::RemoveTrack { track: r })
        .unwrap();
    assert!(s.project().automation.is_empty());
    assert!(s.undo(&me, Source::Ui));
    s.execute(&me, Source::Ui, Command::RemoveTrack { track: t })
        .unwrap();
    assert!(s.project().automation.is_empty());
}

#[test]
fn duplicating_and_time_edits_carry_send_lanes() {
    let mut s = session();
    let me = Actor::human();
    let (t, r) = track_with_send(&mut s);
    s.execute(
        &me,
        Source::Ui,
        Command::AddAutomationLane {
            target: AutomationTarget::SendLevel {
                track: t,
                target: r,
            },
            points: vec![pt(0.0, -30.0), pt(4.0, 0.0)],
        },
    )
    .unwrap();
    let copy = s
        .execute(
            &me,
            Source::Ui,
            Command::DuplicateTrack {
                track: t,
                name: None,
            },
        )
        .unwrap()
        .created[0];
    let copied = AutomationTarget::SendLevel {
        track: copy,
        target: r,
    };
    assert_eq!(
        s.project().lane_for(&copied).unwrap().points,
        vec![pt(0.0, -30.0), pt(4.0, 0.0)]
    );
    s.execute(
        &me,
        Source::Ui,
        Command::InsertTime {
            at: 0.0,
            length: 2.0,
        },
    )
    .unwrap();
    assert_eq!(
        s.project().lane_for(&copied).unwrap().points,
        vec![pt(2.0, -30.0), pt(6.0, 0.0)]
    );
}

#[test]
fn thinning_a_send_lane_measures_it_like_volume() {
    let target = AutomationTarget::SendLevel {
        track: 1,
        target: 2,
    };
    // 0.5 dB off the line is under 1% of the 84 dB range; 2 dB is over it.
    let pts = [pt(0.0, -12.0), pt(1.0, -11.5), pt(2.0, -12.0)];
    assert_eq!(automation::thin(&target, &pts, 0.01, &pts).len(), 2);
    let pts = [pt(0.0, -12.0), pt(1.0, -10.0), pt(2.0, -12.0)];
    assert_eq!(automation::thin(&target, &pts, 0.01, &pts).len(), 3);
}

fn bank_link(id: &str) -> SoundbankLink {
    SoundbankLink {
        id: id.into(),
        name: "Xylophone".into(),
        format: "sfz".into(),
        file: "xylophone.sfz".into(),
        source_url: "https://example.org/x.tar.gz".into(),
        sha256: String::new(),
        size_bytes: 0,
        licence_id: "CC0-1.0".into(),
        licence_name: String::new(),
        licence_url: String::new(),
        attribution: String::new(),
    }
}

#[test]
fn soundbank_links_add_replace_remove_and_undo() {
    let mut s = Session::new(Project::default());
    let h = Actor::human();
    let link = |l| Command::LinkSoundbank { link: l };
    s.execute(&h, Source::Ui, link(bank_link("xylo"))).unwrap();
    let mut changed = bank_link("xylo");
    changed.name = "Xylophone 2".into();
    s.execute(&h, Source::Ui, link(changed)).unwrap();
    assert_eq!(s.project().soundbanks.len(), 1);
    assert_eq!(s.project().soundbanks[0].name, "Xylophone 2");
    // Bad ids, escaping files and a missing licence are refused.
    for bad in [
        SoundbankLink {
            id: "../x".into(),
            ..bank_link("a")
        },
        SoundbankLink {
            file: "../x.sf2".into(),
            ..bank_link("a")
        },
        SoundbankLink {
            file: "/etc/x.sf2".into(),
            ..bank_link("a")
        },
        SoundbankLink {
            licence_id: " ".into(),
            ..bank_link("a")
        },
        SoundbankLink {
            format: "exe".into(),
            ..bank_link("a")
        },
    ] {
        assert!(s.execute(&h, Source::Ui, link(bad)).is_err());
    }
    assert_eq!(s.project().soundbanks.len(), 1);
    s.execute(
        &h,
        Source::Ui,
        Command::UnlinkSoundbank { id: "xylo".into() },
    )
    .unwrap();
    assert!(s.project().soundbanks.is_empty());
    assert!(s
        .execute(
            &h,
            Source::Ui,
            Command::UnlinkSoundbank { id: "xylo".into() }
        )
        .is_err());
    assert!(s.undo(&h, Source::Ui));
    assert_eq!(s.project().soundbanks.len(), 1);
    // The saved project leaves the field out when empty, and carries it when not.
    let v = serde_json::to_value(s.project()).unwrap();
    assert_eq!(v["soundbanks"][0]["id"], "xylo");
    assert!(s.undo(&h, Source::Ui));
    assert!(s.undo(&h, Source::Ui));
    assert!(serde_json::to_value(s.project())
        .unwrap()
        .get("soundbanks")
        .is_none());
}
