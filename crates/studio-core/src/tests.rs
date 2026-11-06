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
        },
        Command::DuplicateClip {
            clip,
            start: Some(-4.0),
        },
        // Ends past the largest finite beat.
        Command::DuplicateClip { clip, start: None },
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

fn pt(beat: f64, value: f32) -> AutomationPoint {
    AutomationPoint {
        beat,
        value,
        curve: 0.0,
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
