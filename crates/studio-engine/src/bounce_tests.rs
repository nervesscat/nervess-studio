//! [`render_bounce`]: what bounce in place renders.

use super::*;
use studio_core::{Actor, Command, Id, NoteSpec, Session, Source, TrackKind};

fn synth_track(s: &mut Session, at: f64) -> Id {
    let me = Actor::human();
    let mut run = |c: Command| s.execute(&me, Source::Ui, c).unwrap().created;
    let t = run(Command::AddTrack {
        name: "T".into(),
        kind: TrackKind::Instrument,
        color: None,
        index: None,
    })[0];
    run(Command::SetInstrument {
        track: t,
        kind: "synth.basic".into(),
        name: None,
    });
    let c = run(Command::AddMidiClip {
        track: t,
        start: at,
        length: 1.0,
        name: None,
    })[0];
    run(Command::AddNotes {
        clip: c,
        notes: vec![NoteSpec {
            pitch: 60,
            start: 0.0,
            length: 0.5,
            velocity: 0.9,
        }],
    });
    t
}

#[test]
fn a_bounce_plays_only_its_tracks_for_the_span_without_the_master() {
    let me = Actor::human();
    let mut s = Session::new(Project::default());
    let early = synth_track(&mut s, 0.0);
    let lead = synth_track(&mut s, 2.0);
    for c in [
        Command::SetTrackMute {
            track: lead,
            mute: true,
        },
        Command::SetMasterVolume { volume_db: -60.0 },
    ] {
        s.execute(&me, Source::Ui, c).unwrap();
    }
    let p = s.project();
    let mut sy = Syncer::new(8_000.0);
    // 120 bpm: two beats are a second, plus a quarter-second tail.
    let out = render_bounce(&mut sy, p, &[lead], 2.0, 2.0, 0.25).unwrap();
    assert_eq!(out.len(), 10_000);
    // Muted and under a quiet master, the bounced track still sounds at its own level.
    let a = analysis::analyze(&out);
    assert!(a.peak_db > -30.0, "peak {}", a.peak_db);
    // The early track ends before the span starts and stays out of it.
    let other = render_bounce(&mut sy, p, &[early], 2.0, 2.0, 0.0).unwrap();
    assert!(analysis::analyze(&other).peak_db < -90.0);
    // The note sits at the start of the span.
    assert!(out.left[..2_000].iter().any(|x| x.abs() > 0.01));

    assert!(render_bounce(&mut sy, p, &[], 0.0, 2.0, 0.0).is_none());
    assert!(render_bounce(&mut sy, p, &[9999], 0.0, 2.0, 0.0).is_none());
    assert!(render_bounce(&mut sy, p, &[lead], 0.0, 0.0, 0.0).is_none());
    assert!(render_bounce(&mut sy, p, &[lead], -1.0, 2.0, 0.0).is_none());
}
