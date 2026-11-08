//! MIDI files carry the arrangement's markers: they go out as marker meta events in the
//! conductor track and come back as markers, with the tempo, into an empty project.

use studio_core::{apply, Command, NoteSpec, Project, TrackKind};
use studio_files::midi::{export, import, ImportOptions};

fn song() -> Project {
    let mut p = Project::default();
    let run = |p: &mut Project, c: Command| apply(p, &c).unwrap().created.first().copied();
    let track = run(
        &mut p,
        Command::AddTrack {
            name: "Piano".into(),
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
            start: 0.0,
            length: 32.0,
            name: None,
        },
    )
    .unwrap();
    run(
        &mut p,
        Command::AddNotes {
            clip,
            notes: vec![NoteSpec {
                pitch: 60,
                start: 0.0,
                length: 1.0,
                velocity: 0.8,
            }],
        },
    );
    for (beat, name) in [(0.0, "Intro"), (16.0, "Verse"), (24.5, "Drop")] {
        run(
            &mut p,
            Command::AddMarker {
                beat,
                name: Some(name.into()),
                color: None,
            },
        );
    }
    p
}

fn markers(p: &Project) -> Vec<(f64, String)> {
    p.markers.iter().map(|m| (m.beat, m.name.clone())).collect()
}

#[test]
fn markers_go_out_and_come_back() {
    let src = song();
    let bytes = export(&src, None);
    let im = import(&Project::default(), &bytes, &ImportOptions::default()).unwrap();
    assert_eq!(im.markers, 3);
    let mut p = Project::default();
    for c in &im.commands {
        apply(&mut p, c).unwrap();
    }
    assert_eq!(markers(&p), markers(&src));
}

#[test]
fn into_a_song_with_content_markers_stay_out() {
    let bytes = export(&song(), None);
    let mut p = song();
    let opts = ImportOptions {
        at: 32.0,
        ..Default::default()
    };
    let im = import(&p, &bytes, &opts).unwrap();
    assert_eq!(im.markers, 0);
    for c in &im.commands {
        apply(&mut p, c).unwrap();
    }
    assert_eq!(p.markers.len(), 3, "the project's own, untouched");
    // Asked for, they come along at the import's place.
    let opts = ImportOptions {
        at: 32.0,
        set_tempo: Some(true),
        ..Default::default()
    };
    let im = import(&p, &bytes, &opts).unwrap();
    for c in &im.commands {
        apply(&mut p, c).unwrap();
    }
    assert!(p
        .markers
        .iter()
        .any(|m| m.beat == 48.0 && m.name == "Verse"));
}
