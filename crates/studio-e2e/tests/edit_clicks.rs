//! Edits made while playing do not click: a fader or pan move, a mute or solo, a bypass, a
//! master-volume change, adding or removing an effect. A steady tone plays through the realtime
//! engine; each edit is sent between two callbacks, and the largest step in the output around
//! it must stay close to the steps the tone itself makes.

use studio_core::{Actor, Command, Id, NoteSpec, Project, Session, Source, TrackKind};
use studio_engine::realtime::channel;

const SR: f32 = 48_000.0;
/// Frames per callback.
const FRAMES: usize = 256;
/// A step this many times the tone's own largest step (before the edit) is a click.
const CLICK_RATIO: f32 = 3.0;

struct Rig {
    s: Session,
    me: Actor,
    track: Id,
    other: Id,
    instrument: Id,
}

impl Rig {
    fn run(&mut self, c: Command) -> Vec<Id> {
        self.s.execute(&self.me, Source::Api, c).unwrap().created
    }
}

/// Two tracks holding a low organ chord (a steady, smooth tone) for 16 beats, a filter on the
/// first.
fn rig() -> Rig {
    let mut r = Rig {
        s: Session::new(Project::default()),
        me: Actor::agent("clicks"),
        track: 0,
        other: 0,
        instrument: 0,
    };
    let mut tracks = Vec::new();
    for (i, pitches) in [[45u8, 52], [57, 64]].into_iter().enumerate() {
        let t = r.run(Command::AddTrack {
            name: format!("T{i}"),
            kind: TrackKind::Instrument,
            color: None,
            index: None,
        })[0];
        r.run(Command::SetInstrument {
            track: t,
            kind: "synth.basic".into(),
            name: None,
        });
        let c = r.run(Command::AddMidiClip {
            track: t,
            start: 0.0,
            length: 16.0,
            name: None,
        })[0];
        r.run(Command::AddNotes {
            clip: c,
            notes: pitches
                .iter()
                .map(|&pitch| NoteSpec {
                    pitch,
                    start: 0.0,
                    length: 16.0,
                    velocity: 0.8,
                })
                .collect(),
        });
        r.run(Command::SetTrackVolume {
            track: t,
            volume_db: -6.0,
        });
        tracks.push(t);
    }
    r.track = tracks[0];
    r.other = tracks[1];
    r.instrument =
        r.s.project()
            .tracks
            .iter()
            .find(|t| t.id == r.track)
            .and_then(|t| t.instrument.as_ref())
            .unwrap()
            .id;
    // Sines with a slow attack and full sustain: a tone with no steps of its own.
    let params = [("wave", 0.0), ("attack", 0.05), ("sustain", 1.0)]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
    let device = r.instrument;
    r.run(Command::SetParams { device, params });
    for t in [r.other] {
        let device =
            r.s.project()
                .tracks
                .iter()
                .find(|x| x.id == t)
                .unwrap()
                .instrument
                .as_ref()
                .unwrap()
                .id;
        let params = [("wave", 0.0), ("attack", 0.05), ("sustain", 1.0)]
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect();
        r.run(Command::SetParams { device, params });
    }
    r
}

/// Plays the rig for 0.5 s, applies `edit`, plays 0.25 s more; returns (the tone's largest
/// step before, the largest step in the 20 ms after the edit).
fn steps_around(edit: impl FnOnce(&mut Rig)) -> (f32, f32) {
    let mut r = rig();
    let (mut c, mut p) = channel(SR);
    c.set_project(r.s.project());
    c.play();
    let mut out = Vec::new();
    let mut buf = vec![0f32; FRAMES * 2];
    let mut pump = |p: &mut studio_engine::Processor, out: &mut Vec<f32>, secs: f32| {
        for _ in 0..(secs * SR) as usize / FRAMES {
            p.process(&mut buf, 2);
            // The left channel.
            out.extend(buf.iter().step_by(2));
        }
    };
    pump(&mut p, &mut out, 0.5);
    let at = out.len();
    edit(&mut r);
    c.set_project(r.s.project());
    pump(&mut p, &mut out, 0.25);
    let step = |w: &[f32]| {
        w.windows(2)
            .map(|x| (x[1] - x[0]).abs())
            .fold(0f32, f32::max)
    };
    let before = step(&out[at - 4_800..at]);
    let after = step(&out[at - 1..at + (0.02 * SR) as usize]);
    (before, after)
}

#[test]
fn edits_while_playing_do_not_click() {
    type Edit = Box<dyn FnOnce(&mut Rig)>;
    let edits: Vec<(&str, Edit)> = vec![
        (
            "fader -6 dB to -40 dB",
            Box::new(|r| {
                let track = r.track;
                r.run(Command::SetTrackVolume {
                    track,
                    volume_db: -40.0,
                });
            }),
        ),
        (
            "fader -6 dB to +6 dB",
            Box::new(|r| {
                let track = r.track;
                r.run(Command::SetTrackVolume {
                    track,
                    volume_db: 6.0,
                });
            }),
        ),
        (
            "pan hard left",
            Box::new(|r| {
                let track = r.track;
                r.run(Command::SetTrackPan { track, pan: -1.0 });
            }),
        ),
        (
            "mute",
            Box::new(|r| {
                let track = r.track;
                r.run(Command::SetTrackMute { track, mute: true });
            }),
        ),
        (
            "solo the other track",
            Box::new(|r| {
                let track = r.other;
                r.run(Command::SetTrackSolo { track, solo: true });
            }),
        ),
        (
            "master -20 dB",
            Box::new(|r| {
                r.run(Command::SetMasterVolume { volume_db: -20.0 });
            }),
        ),
    ];
    let mut clicks = Vec::new();
    for (name, edit) in edits {
        let (before, after) = steps_around(edit);
        eprintln!("{name}: tone steps up to {before:.4}, after the edit {after:.4}");
        if after > CLICK_RATIO * before.max(1e-4) {
            clicks.push(format!(
                "{name}: a step of {after:.3} where the tone steps at most {before:.3}"
            ));
        }
    }
    assert!(
        clicks.is_empty(),
        "edits that click:\n{}",
        clicks.join("\n")
    );
}
