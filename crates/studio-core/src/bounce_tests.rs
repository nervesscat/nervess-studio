//! [`Command::BounceToTrack`]: bounce in place.

use crate::*;

fn track(s: &mut Session, name: &str, kind: TrackKind) -> Id {
    s.execute(
        &Actor::human(),
        Source::Ui,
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

fn bounce(tracks: Vec<Id>, mute_sources: bool) -> Command {
    with(
        tracks,
        mute_sources,
        4.0,
        8.0,
        "/data/samples/bounces/lead.wav",
        None,
    )
}

fn with(
    tracks: Vec<Id>,
    mute_sources: bool,
    start: f64,
    length: f64,
    source: &str,
    name: Option<&str>,
) -> Command {
    Command::BounceToTrack {
        tracks,
        start,
        length,
        source: source.into(),
        name: name.map(String::from),
        mute_sources,
    }
}

#[test]
fn bouncing_adds_an_audio_track_after_the_sources_and_undoes() {
    let mut s = Session::new(Project::default());
    let me = Actor::human();
    let lead = track(&mut s, "Lead", TrackKind::Instrument);
    let pad = track(&mut s, "Pad", TrackKind::Instrument);
    let after = track(&mut s, "After", TrackKind::Instrument);
    let before = s.project().clone();

    let out = s
        .execute(&me, Source::Ui, bounce(vec![lead], true))
        .unwrap();
    let (t, c) = (out.created[0], out.created[1]);
    let p = s.project();
    let order: Vec<Id> = p.tracks.iter().map(|t| t.id).collect();
    assert_eq!(order, vec![lead, t, pad, after]);
    let new = p.track(t).unwrap();
    assert_eq!(
        (new.kind, new.name.as_str()),
        (TrackKind::Audio, "Lead bounce")
    );
    let clip = p.clip(c).unwrap();
    assert_eq!((clip.track, clip.start, clip.length), (t, 4.0, 8.0));
    assert!(matches!(&clip.content,
        ClipContent::Audio { source, .. } if source == "/data/samples/bounces/lead.wav"));
    assert!(p.track(lead).unwrap().mute);
    assert!(!p.track(pad).unwrap().mute);

    assert!(s.undo(&me, Source::Ui));
    assert_eq!(s.project(), &before);

    // Several tracks, sources left playing, a name: after the last of them.
    let out = s
        .execute(
            &me,
            Source::Ui,
            with(
                vec![pad, lead],
                false,
                4.0,
                8.0,
                "/data/samples/bounces/lead.wav",
                Some("Keys"),
            ),
        )
        .unwrap();
    let p = s.project();
    assert_eq!(p.tracks[2].id, out.created[0]);
    assert_eq!(p.tracks[2].name, "Keys");
    assert!(!p.track(lead).unwrap().mute && !p.track(pad).unwrap().mute);
}

#[test]
fn a_bounce_from_inside_a_group_lands_after_the_group() {
    let mut s = Session::new(Project::default());
    let me = Actor::human();
    let kick = track(&mut s, "Kick", TrackKind::Instrument);
    let snare = track(&mut s, "Snare", TrackKind::Instrument);
    let bass = track(&mut s, "Bass", TrackKind::Instrument);
    let g = s
        .execute(
            &me,
            Source::Ui,
            Command::GroupTracks {
                tracks: vec![kick, snare],
                name: None,
            },
        )
        .unwrap()
        .created[0];
    let t = s
        .execute(&me, Source::Ui, bounce(vec![kick], false))
        .unwrap()
        .created[0];
    let order: Vec<Id> = s.project().tracks.iter().map(|t| t.id).collect();
    assert_eq!(order, vec![g, kick, snare, t, bass]);
    assert_eq!(s.project().track(t).unwrap().group, None);
}

#[test]
fn bad_bounces_are_refused_and_change_nothing() {
    let mut s = Session::new(Project::default());
    let me = Actor::human();
    let lead = track(&mut s, "Lead", TrackKind::Instrument);
    let before = s.project().clone();
    let bad = [
        bounce(vec![], false),
        bounce(vec![lead, 9999], true),
        with(vec![lead], false, 4.0, 8.0, "  ", None),
        with(
            vec![lead],
            false,
            4.0,
            0.0,
            "/data/samples/bounces/lead.wav",
            None,
        ),
        with(
            vec![lead],
            false,
            -1.0,
            8.0,
            "/data/samples/bounces/lead.wav",
            None,
        ),
        with(
            vec![lead],
            false,
            4.0,
            f64::NAN,
            "/data/samples/bounces/lead.wav",
            None,
        ),
    ];
    for cmd in bad {
        assert!(s.execute(&me, Source::Ui, cmd.clone()).is_err(), "{cmd:?}");
    }
    assert_eq!(s.project(), &before);
}
