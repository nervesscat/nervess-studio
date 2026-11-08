//! The mono sum on a channel and on the master.

use crate::*;

fn run(s: &mut Session, c: Command) -> Result<Outcome, CommandError> {
    s.execute(&Actor::agent("test"), Source::Api, c)
}

#[test]
fn mono_sets_on_a_track_and_the_master_and_undoes() {
    let mut s = Session::new(Project::default());
    let t = run(
        &mut s,
        Command::AddTrack {
            name: "A".into(),
            kind: TrackKind::Instrument,
            color: None,
            index: None,
        },
    )
    .unwrap()
    .created[0];
    let before = s.project().clone();
    for track in [Some(t), None] {
        run(&mut s, Command::SetChannelMono { track, mono: true }).unwrap();
    }
    assert!(s.project().track(t).unwrap().bus.mono && s.project().master.mono);
    let missing = Command::SetChannelMono {
        track: Some(999),
        mono: true,
    };
    assert!(matches!(
        run(&mut s, missing),
        Err(CommandError::NoTrack(999))
    ));
    for _ in 0..2 {
        assert!(s.undo(&Actor::agent("test"), Source::Api));
    }
    assert_eq!(s.project(), &before);
    // A channel that is not in mono saves as before.
    assert!(serde_json::to_value(Bus::default())
        .unwrap()
        .get("mono")
        .is_none());
}
