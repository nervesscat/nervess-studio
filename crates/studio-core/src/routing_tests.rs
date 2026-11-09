//! Routing as a graph, and routing commands that would feed a signal back into itself.

use crate::routing::{edges, feedback, Edge, Route};
use crate::*;

fn run(s: &mut Session, c: Command) -> Result<Outcome, CommandError> {
    s.execute(&Actor::agent("test"), Source::Api, c)
}

fn track(s: &mut Session, name: &str, kind: TrackKind) -> Id {
    run(
        s,
        Command::AddTrack {
            name: name.into(),
            kind,
            color: None,
            index: None,
        },
    )
    .unwrap()
    .created[0]
}

fn effect(s: &mut Session, track: Id) -> Id {
    run(
        s,
        Command::AddEffect {
            track: Some(track),
            kind: "fx.compressor".into(),
            index: None,
            name: None,
        },
    )
    .unwrap()
    .created[0]
}

fn key(device: Id, source: Id) -> Command {
    Command::SetSidechain {
        device,
        source: Some(source),
    }
}

#[test]
fn two_tracks_cannot_key_each_other() {
    let mut s = Session::new(Project::default());
    let (kick, bass) = (
        track(&mut s, "Kick", TrackKind::Instrument),
        track(&mut s, "Bass", TrackKind::Instrument),
    );
    let (on_bass, on_kick) = (effect(&mut s, bass), effect(&mut s, kick));
    run(&mut s, key(on_bass, kick)).unwrap();
    let err = run(&mut s, key(on_kick, bass)).unwrap_err().to_string();
    assert!(err.contains("Kick → Bass → Kick"), "{err}");
    assert_eq!(s.project().device(on_kick).unwrap().sidechain, None);
}

#[test]
fn a_track_cannot_key_from_the_group_it_feeds() {
    let mut s = Session::new(Project::default());
    let pad = track(&mut s, "Pad", TrackKind::Instrument);
    let g = run(
        &mut s,
        Command::GroupTracks {
            tracks: vec![pad],
            name: Some("Synths".into()),
        },
    )
    .unwrap()
    .created[0];
    let comp = effect(&mut s, pad);
    assert!(run(&mut s, key(comp, g)).is_err());
    // The group's own effect may listen to a track inside it.
    let on_group = effect(&mut s, g);
    run(&mut s, key(on_group, pad)).unwrap();
}

#[test]
fn moving_a_keyed_effect_onto_its_key_source_downstream_is_rejected() {
    let mut s = Session::new(Project::default());
    let a = track(&mut s, "A", TrackKind::Instrument);
    let b = track(&mut s, "B", TrackKind::Instrument);
    let c = track(&mut s, "C", TrackKind::Instrument);
    // C keys B's compressor; A's compressor is keyed from B. Moving A's onto C closes B → C → B.
    let on_b = effect(&mut s, b);
    run(&mut s, key(on_b, c)).unwrap();
    let on_a = effect(&mut s, a);
    run(&mut s, key(on_a, b)).unwrap();
    let mv = Command::MoveEffectToTrack {
        device: on_a,
        track: Some(c),
        index: 0,
    };
    assert!(run(&mut s, mv).is_err());
}

#[test]
fn edges_list_outputs_sends_and_sidechains() {
    let mut s = Session::new(Project::default());
    let kick = track(&mut s, "Kick", TrackKind::Instrument);
    let bass = track(&mut s, "Bass", TrackKind::Instrument);
    let hall = track(&mut s, "Hall", TrackKind::Return);
    let g = run(
        &mut s,
        Command::GroupTracks {
            tracks: vec![bass],
            name: None,
        },
    )
    .unwrap()
    .created[0];
    run(
        &mut s,
        Command::SetSend {
            track: bass,
            target: hall,
            level_db: -6.0,
            pre_fader: true,
        },
    )
    .unwrap();
    let comp = effect(&mut s, bass);
    run(&mut s, key(comp, kick)).unwrap();
    let e = edges(s.project());
    let has = |from, to, route: Route| e.contains(&Edge { from, to, route });
    assert!(has(kick, None, Route::Output));
    assert!(has(bass, Some(g), Route::Output));
    assert!(has(g, None, Route::Output));
    assert!(has(hall, None, Route::Output));
    assert!(has(
        bass,
        Some(hall),
        Route::Send {
            level_db: -6.0,
            pre_fader: true
        }
    ));
    assert!(has(kick, Some(bass), Route::Sidechain { device: comp }));
    assert_eq!(feedback(s.project()), None);
}

#[test]
fn a_loop_already_in_a_project_does_not_block_other_routing() {
    let mut s = Session::new(Project::default());
    let a = track(&mut s, "A", TrackKind::Instrument);
    let b = track(&mut s, "B", TrackKind::Instrument);
    let (on_a, on_b) = (effect(&mut s, a), effect(&mut s, b));
    let mut p = s.project().clone();
    p.track_mut(a).unwrap().bus.effects[0].sidechain = Some(b);
    p.track_mut(b).unwrap().bus.effects[0].sidechain = Some(a);
    assert!(feedback(&p).is_some());
    let mut s = Session::new(p);
    let c = track(&mut s, "C", TrackKind::Instrument);
    let on_c = effect(&mut s, c);
    run(&mut s, key(on_c, a)).unwrap();
    // And breaking the loop is always fine.
    run(
        &mut s,
        Command::SetSidechain {
            device: on_b,
            source: None,
        },
    )
    .unwrap();
    assert_eq!(feedback(s.project()), None);
    let _ = on_a;
}

#[test]
fn sends_go_to_groups_but_not_back_up_into_themselves() {
    let mut s = Session::new(Project::default());
    let pad = track(&mut s, "Pad", TrackKind::Instrument);
    let vox = track(&mut s, "Vox", TrackKind::Instrument);
    let g = run(
        &mut s,
        Command::GroupTracks {
            tracks: vec![pad],
            name: Some("Bus".into()),
        },
    )
    .unwrap()
    .created[0];
    let send = |track, target| Command::SetSend {
        track,
        target,
        level_db: -6.0,
        pre_fader: false,
    };
    run(&mut s, send(vox, g)).unwrap();
    // A member may also send into its own group (two paths, no loop).
    run(&mut s, send(pad, g)).unwrap();
    // A send into a group from a group it sits in would loop.
    let outer = run(
        &mut s,
        Command::GroupTracks {
            tracks: vec![g],
            name: Some("Outer".into()),
        },
    )
    .unwrap()
    .created[0];
    let err = run(&mut s, send(outer, g)).unwrap_err().to_string();
    assert!(err.contains("feed a signal back"), "{err}");
    assert!(run(&mut s, send(g, g)).is_err());
    assert!(
        run(&mut s, send(vox, pad)).is_err(),
        "instrument tracks take no sends"
    );
}
