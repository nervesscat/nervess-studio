//! Every kind of track renders on the audio thread without allocating or making a system
//! call: audio tracks (no instrument), instrument tracks, an instrument track whose instrument
//! was removed, groups and returns, in the realtime engine's callback.

use studio_bench::rt::{guarded, CountingAlloc};
use studio_core::{Actor, Command, Id, NoteSpec, Project, Session, Source, TrackKind};
use studio_engine::realtime::channel;
use studio_engine::BLOCK;

#[global_allocator]
static A: CountingAlloc = CountingAlloc;

fn run(s: &mut Session, c: Command) -> Vec<Id> {
    s.execute(&Actor::agent("rt"), Source::Api, c)
        .expect("command")
        .created
}

fn add(s: &mut Session, kind: TrackKind) -> Id {
    run(
        s,
        Command::AddTrack {
            name: format!("{kind:?}"),
            kind,
            color: None,
            index: None,
        },
    )[0]
}

fn project() -> Project {
    let mut s = Session::new(Project::default());
    // An audio track, with a clip whose sample is not there (it plays silence).
    let audio = add(&mut s, TrackKind::Audio);
    run(
        &mut s,
        Command::AddAudioClip {
            track: audio,
            start: 0.0,
            length: 4.0,
            source: "missing.wav".into(),
            name: None,
        },
    );
    run(
        &mut s,
        Command::AddEffect {
            track: Some(audio),
            kind: "fx.delay".into(),
            name: None,
            index: None,
        },
    );
    // An instrument track playing, and one whose instrument was removed.
    for remove in [false, true] {
        let t = add(&mut s, TrackKind::Instrument);
        run(
            &mut s,
            Command::SetInstrument {
                track: t,
                kind: "synth.basic".into(),
                name: None,
            },
        );
        let c = run(
            &mut s,
            Command::AddMidiClip {
                track: t,
                start: 0.0,
                length: 4.0,
                name: None,
            },
        )[0];
        run(
            &mut s,
            Command::AddNotes {
                clip: c,
                notes: (0..16)
                    .map(|i| NoteSpec {
                        pitch: 48 + i as u8,
                        start: i as f64 * 0.25,
                        length: 0.2,
                        velocity: 0.8,
                    })
                    .collect(),
            },
        );
        if remove {
            let device = s
                .project()
                .tracks
                .iter()
                .find(|x| x.id == t)
                .and_then(|x| x.instrument.as_ref())
                .unwrap()
                .id;
            run(&mut s, Command::RemoveDevice { device });
        }
    }
    let ret = add(&mut s, TrackKind::Return);
    run(
        &mut s,
        Command::AddEffect {
            track: Some(ret),
            kind: "fx.hall".into(),
            name: None,
            index: None,
        },
    );
    s.project().clone()
}

#[test]
fn every_kind_of_track_renders_without_allocating() {
    let project = project();
    let (mut c, p) = channel(48_000.0);
    c.set_project(&project);
    c.play();
    // Two seconds: the song loops past its end, notes start and stop.
    let (_, report) = guarded((p, vec![0f32; BLOCK * 2]), |(p, buf)| {
        for _ in 0..(2 * 48_000 / BLOCK) {
            p.process(buf, 2);
        }
    });
    c.poll();
    assert!(report.is_clean(), "{report}");
}
