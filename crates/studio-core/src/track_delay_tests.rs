//! Track delay: nudging a channel earlier or later in time.

use crate::*;

#[test]
fn track_delay_sets_clamps_and_undoes() {
    let me = Actor::agent("test");
    let mut s = Session::new(Project::default());
    let t = s
        .execute(
            &me,
            Source::Api,
            Command::AddTrack {
                name: "Snare".into(),
                kind: TrackKind::Audio,
                color: None,
                index: None,
            },
        )
        .unwrap()
        .created[0];
    let set = |delay_ms| Command::SetTrackDelay { track: t, delay_ms };
    s.execute(&me, Source::Api, set(-3.5)).unwrap();
    assert_eq!(s.project().track(t).unwrap().bus.delay_ms, -3.5);
    s.execute(&me, Source::Api, set(1e6)).unwrap();
    assert_eq!(
        s.project().track(t).unwrap().bus.delay_ms,
        MAX_TRACK_DELAY_MS
    );
    assert!(s.execute(&me, Source::Api, set(f32::NAN)).is_err());
    assert!(s.undo(&me, Source::Api));
    assert_eq!(s.project().track(t).unwrap().bus.delay_ms, -3.5);
    // A channel without a delay saves as before.
    assert!(serde_json::to_value(Bus::default())
        .unwrap()
        .get("delay_ms")
        .is_none());
}
