//! Changes to an effect chain and transport moves made while playing, measured for clicks: a
//! bypass (on a track, a return or the master), adding and removing an effect, a seek, a loop
//! wrap. A steady tone plays through
//! the realtime engine; the largest sample-to-sample step after the change must stay near the
//! steps the tone itself makes (see `edit_clicks.rs` for the mixer's edits).

use studio_core::{Actor, Command, Id, NoteSpec, Project, Session, Source, TrackKind};
use studio_engine::realtime::channel;
use studio_engine::{Controller, Processor};

const SR: f32 = 48_000.0;
const FRAMES: usize = 256;
/// A step this many times the tone's own largest step is a click (with the bridge, none of these
/// goes past 1x).
const CLICK_RATIO: f32 = 2.0;

struct Rig {
    s: Session,
    me: Actor,
    track: Id,
    drive: Id,
    master_drive: Id,
    return_drive: Id,
}

impl Rig {
    fn run(&mut self, c: Command) -> Vec<Id> {
        self.s.execute(&self.me, Source::Api, c).unwrap().created
    }
}

/// A sine chord held for 64 beats through a gentle drive (6 dB, so bypassing it changes the
/// level and the tone).
fn rig() -> Rig {
    let mut r = Rig {
        s: Session::new(Project::default()),
        me: Actor::agent("chain-clicks"),
        track: 0,
        drive: 0,
        master_drive: 0,
        return_drive: 0,
    };
    let t = r.run(Command::AddTrack {
        name: "T".into(),
        kind: TrackKind::Instrument,
        color: None,
        index: None,
    })[0];
    r.run(Command::SetInstrument {
        track: t,
        kind: "synth.basic".into(),
        name: None,
    });
    let inst =
        r.s.project()
            .tracks
            .iter()
            .find(|x| x.id == t)
            .and_then(|x| x.instrument.as_ref())
            .unwrap()
            .id;
    r.run(Command::SetParams {
        device: inst,
        params: [("wave", 0.0), ("attack", 0.05), ("sustain", 1.0)]
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect(),
    });
    let c = r.run(Command::AddMidiClip {
        track: t,
        start: 0.0,
        length: 64.0,
        name: None,
    })[0];
    r.run(Command::AddNotes {
        clip: c,
        notes: [45u8, 52, 57]
            .iter()
            .map(|&pitch| NoteSpec {
                pitch,
                start: 0.0,
                length: 64.0,
                velocity: 0.8,
            })
            .collect(),
    });
    r.run(Command::SetTrackVolume {
        track: t,
        volume_db: -9.0,
    });
    let drive = r.run(Command::AddEffect {
        track: Some(t),
        kind: "fx.drive".into(),
        name: None,
        index: None,
    })[0];
    r.run(Command::SetParam {
        device: drive,
        param: "drive".into(),
        value: 6.0,
    });
    // The same drive on the master, and on a return the track sends to.
    let master_drive = r.run(Command::AddEffect {
        track: None,
        kind: "fx.drive".into(),
        name: None,
        index: None,
    })[0];
    let ret = r.run(Command::AddTrack {
        name: "Return".into(),
        kind: TrackKind::Return,
        color: None,
        index: None,
    })[0];
    let return_drive = r.run(Command::AddEffect {
        track: Some(ret),
        kind: "fx.drive".into(),
        name: None,
        index: None,
    })[0];
    r.run(Command::SetSend {
        track: t,
        target: ret,
        level_db: -3.0,
        pre_fader: false,
    });
    for d in [master_drive, return_drive] {
        r.run(Command::SetParam {
            device: d,
            param: "drive".into(),
            value: 6.0,
        });
    }
    r.track = t;
    r.drive = drive;
    r.master_drive = master_drive;
    r.return_drive = return_drive;
    r
}

fn pump(p: &mut Processor, out: &mut Vec<f32>, secs: f32) {
    let mut buf = vec![0f32; FRAMES * 2];
    for _ in 0..(secs * SR) as usize / FRAMES {
        p.process(&mut buf, 2);
        out.extend(buf.iter().step_by(2));
    }
}

fn max_step(w: &[f32]) -> f32 {
    w.windows(2)
        .map(|x| (x[1] - x[0]).abs())
        .fold(0f32, f32::max)
}

/// Plays 1 s, does `change`, plays 0.25 s; (largest step before, largest in the 20 ms after).
fn steps_around(change: impl FnOnce(&mut Rig, &mut Controller)) -> (f32, f32) {
    let mut r = rig();
    let (mut c, mut p) = channel(SR);
    c.set_project(r.s.project());
    c.play();
    let mut out = Vec::new();
    pump(&mut p, &mut out, 1.0);
    let at = out.len();
    change(&mut r, &mut c);
    pump(&mut p, &mut out, 0.25);
    (
        max_step(&out[at - 9_600..at]),
        max_step(&out[at - 1..at + (0.02 * SR) as usize]),
    )
}

type Change = Box<dyn FnOnce(&mut Rig, &mut Controller)>;

fn changes() -> Vec<(&'static str, Change)> {
    vec![
        (
            "bypass the drive",
            Box::new(|r, c| {
                let device = r.drive;
                r.run(Command::SetBypass {
                    device,
                    bypass: true,
                });
                c.set_project(r.s.project());
            }),
        ),
        (
            "bypass the master's drive",
            Box::new(|r, c| {
                let device = r.master_drive;
                r.run(Command::SetBypass {
                    device,
                    bypass: true,
                });
                c.set_project(r.s.project());
            }),
        ),
        (
            "bypass the return's drive",
            Box::new(|r, c| {
                let device = r.return_drive;
                r.run(Command::SetBypass {
                    device,
                    bypass: true,
                });
                c.set_project(r.s.project());
            }),
        ),
        (
            "add an EQ",
            Box::new(|r, c| {
                let track = r.track;
                r.run(Command::AddEffect {
                    track: Some(track),
                    kind: "fx.eq".into(),
                    name: None,
                    index: None,
                });
                c.set_project(r.s.project());
            }),
        ),
        (
            "remove the drive",
            Box::new(|r, c| {
                let device = r.drive;
                r.run(Command::RemoveDevice { device });
                c.set_project(r.s.project());
            }),
        ),
        ("seek while playing", Box::new(|_, c| c.seek(8.0))),
        (
            "loop wraps",
            Box::new(|r, c| {
                // The playhead is at beat 2 (1 s at 120 bpm): a loop ending just ahead wraps it.
                r.run(Command::SetLoopRegion {
                    region: Some((0.5, 2.05)),
                });
                c.set_project(r.s.project());
            }),
        ),
    ]
}

#[test]
fn chain_changes_and_transport_moves_while_playing_do_not_click() {
    let mut clicks = Vec::new();
    for (name, change) in changes() {
        let (before, after) = steps_around(change);
        eprintln!("{name}: tone steps up to {before:.4}, after {after:.4}");
        if after > CLICK_RATIO * before.max(1e-4) {
            clicks.push(format!(
                "{name}: a step of {after:.3} where the tone steps at most {before:.3}"
            ));
        }
    }
    assert!(
        clicks.is_empty(),
        "changes that click:\n{}",
        clicks.join("\n")
    );
}
