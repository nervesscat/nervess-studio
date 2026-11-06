//! Rendering tracks on worker threads gives exactly the same audio and levels as in turn.

use studio_bench::*;
use studio_core::{Actor, Command, Session, Source, TrackKind};
use studio_engine::BLOCK;

/// The stress project plus a return track with a delay, fed by pre- and post-fader sends.
fn with_returns() -> studio_core::Project {
    let mut s = Session::new(stress_project());
    let me = Actor::agent("bench");
    let mut run = |cmd| s_exec(&mut s, &me, cmd);
    let ret = run(Command::AddTrack {
        name: "Return".into(),
        kind: TrackKind::Return,
        color: None,
        index: None,
    })[0];
    run(Command::AddEffect {
        track: Some(ret),
        kind: "fx.delay".into(),
        name: None,
        index: None,
    });
    let sources: Vec<_> = s
        .project()
        .tracks
        .iter()
        .filter(|t| t.kind != TrackKind::Return)
        .map(|t| t.id)
        .step_by(3)
        .collect();
    for (i, track) in sources.into_iter().enumerate() {
        s_exec(
            &mut s,
            &me,
            Command::SetSend {
                track,
                target: ret,
                level_db: -6.0,
                pre_fader: i % 2 == 0,
            },
        );
    }
    // Nested groups with their own effects: groups render after their tracks, on the audio
    // thread, whatever the workers did.
    let leaves: Vec<_> = s
        .project()
        .tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Instrument)
        .map(|t| t.id)
        .collect();
    let inner = s_exec(
        &mut s,
        &me,
        Command::GroupTracks {
            tracks: leaves[1..3].to_vec(),
            name: Some("Inner".into()),
        },
    )[0];
    let outer = s_exec(
        &mut s,
        &me,
        Command::GroupTracks {
            tracks: vec![inner, leaves[4], leaves[5]],
            name: Some("Outer".into()),
        },
    )[0];
    for (group, kind) in [(inner, "fx.chorus"), (outer, "fx.compressor")] {
        s_exec(
            &mut s,
            &me,
            Command::AddEffect {
                track: Some(group),
                kind: kind.into(),
                name: None,
                index: None,
            },
        );
    }
    // A compressor keyed by another track: that track renders in order, after its key.
    let ducker = s_exec(
        &mut s,
        &me,
        Command::AddEffect {
            track: Some(leaves[7]),
            kind: "fx.compressor".into(),
            name: None,
            index: None,
        },
    )[0];
    s_exec(
        &mut s,
        &me,
        Command::SetSidechain {
            device: ducker,
            source: Some(leaves[0]),
        },
    );
    s.project().clone()
}

fn s_exec(s: &mut Session, me: &Actor, cmd: Command) -> Vec<studio_core::Id> {
    s.execute(me, Source::Api, cmd).expect("command").created
}

#[test]
fn threads_render_the_same_samples() {
    let project = with_returns();
    assert!(project.tracks.iter().any(|t| !t.sends.is_empty()));
    assert_eq!(
        project
            .tracks
            .iter()
            .filter(|t| t.kind == TrackKind::Group)
            .count(),
        2
    );
    let mut serial = renderer_with_threads(&project, 1);
    let mut parallel = renderer_with_threads(&project, 4);
    assert_eq!(parallel.threads(), 4);
    let bpf = project.tempo_bpm / 60.0 / SAMPLE_RATE as f64;
    let blocks = (1.5 * SAMPLE_RATE as f64 / BLOCK as f64) as usize;
    let mut loud = 0;
    for b in 0..blocks {
        let frames = if b % 9 == 4 { 77 } else { BLOCK };
        let at = (b * BLOCK) as f64 * bpf;
        let (mut l1, mut r1) = ([0f32; BLOCK], [0f32; BLOCK]);
        let (mut l2, mut r2) = ([0f32; BLOCK], [0f32; BLOCK]);
        serial.render_block(at, &mut l1[..frames], &mut r1[..frames]);
        parallel.render_block(at, &mut l2[..frames], &mut r2[..frames]);
        assert_eq!(l1, l2, "left, block {b}");
        assert_eq!(r1, r2, "right, block {b}");
        assert!(serial.track_levels().eq(parallel.track_levels()));
        loud += l1.iter().any(|x| x.abs() > 0.001) as usize;
    }
    assert!(loud > blocks / 2, "the project makes sound");
}
