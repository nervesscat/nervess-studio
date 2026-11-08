//! Every parameter of every built-in instrument and effect can be automated: a lane per
//! parameter, all sweeping from the minimum to the maximum and back over one second while notes
//! play, renders through the engine finite and in range, and the lanes reach the sound.
//!
//! Points are built as JSON (the shape the UI and the MCP send), so the test also proves that
//! every `ParamInfo` id is a target the commands accept.

use serde_json::json;
use studio_core::{Actor, Command, Id, NoteSpec, Project, Session, Source, TrackKind};
use studio_device::DeviceInfo;

const SR: u32 = 48_000;
/// Peak allowed with every parameter moving at once. Every gain, drive and resonance at its
/// maximum together is stress, not taste: loudness per extreme is `devices_render`'s job; this
/// guards against runaway feedback.
const PEAK: f32 = 128.0;
/// Effects whose peak at every-parameter-at-once is designed, not runaway. `fx.linear_eq` is a
/// finite FIR, so nothing can feed back, and six bands at +24 dB stack to about +140 dB at their
/// overlap; the output is still checked for finite values and for the lanes reaching the sound.
const PEAK_BY_DESIGN: &[&str] = &["fx.linear_eq"];

/// Instruments that make no sound in an offline render, by design, so their lanes cannot change
/// the render. `synth.external` sends MIDI to a hardware port, and only the live engine sends it.
/// Its parameters are still checked for finite, in-range output.
const SILENT_BY_DESIGN: &[&str] = &["synth.external"];

struct Built {
    project: Project,
    /// The project without its lanes, to hear that they change something.
    plain: Project,
    lanes: usize,
}

/// The notes the test plays. A slicer's slices are numbered from its base note (36), and its
/// default loop has only a handful, so it plays the first slices rather than pitches 48 to 67.
fn pitches(instrument: &str) -> [u8; 3] {
    if instrument == "synth.slicer" {
        [36, 37, 38]
    } else {
        [48, 60, 67]
    }
}

fn build(instrument: &str, effect: Option<&'static DeviceInfo>) -> Built {
    let me = Actor::agent("automation_every_param");
    let mut s = Session::new(Project::default());
    let run = |s: &mut Session, c: Command| s.execute(&me, Source::Script, c).unwrap().created;
    let t = run(
        &mut s,
        Command::AddTrack {
            name: "T".into(),
            kind: TrackKind::Instrument,
            color: None,
            index: None,
        },
    )[0];
    let inst = run(
        &mut s,
        Command::SetInstrument {
            track: t,
            kind: instrument.into(),
            name: None,
        },
    )[0];
    let fx = effect.map(|e| {
        run(
            &mut s,
            Command::AddEffect {
                track: Some(t),
                kind: e.kind.into(),
                name: None,
                index: None,
            },
        )[0]
    });
    let clip = run(
        &mut s,
        Command::AddMidiClip {
            track: t,
            start: 0.0,
            length: 2.0,
            name: None,
        },
    )[0];
    let note = |pitch, start, length| NoteSpec {
        pitch,
        start,
        length,
        velocity: 0.8,
    };
    run(
        &mut s,
        Command::AddNotes {
            clip,
            notes: {
                let [a, b, c] = pitches(instrument);
                vec![note(a, 0.0, 2.0), note(b, 0.5, 1.0), note(c, 1.0, 0.5)]
            },
        },
    );
    let plain = s.project().clone();
    let (device, info): (Id, &DeviceInfo) = match (fx, effect) {
        (Some(id), Some(info)) => (id, info),
        _ => (
            inst,
            studio_synths::infos()
                .find(|i| i.kind == instrument)
                .unwrap(),
        ),
    };
    let mut lanes = 0;
    for p in info.params {
        let (lo, hi) = (p.min.min(p.max), p.max.max(p.min));
        let cmd: Command = serde_json::from_value(json!({
            "type": "add_automation_lane",
            "target": {"type": "device_param", "device": device, "param": p.id},
            "points": [
                {"beat": 0.0, "value": lo},
                {"beat": 1.0, "value": hi},
                {"beat": 2.0, "value": lo},
            ],
        }))
        .unwrap();
        run(&mut s, cmd);
        lanes += 1;
    }
    Built {
        project: s.project().clone(),
        plain,
        lanes,
    }
}

fn check(label: &str, b: &Built, problems: &mut Vec<String>) {
    check_with(label, b, true, problems);
}

fn check_with(label: &str, b: &Built, must_change: bool, problems: &mut Vec<String>) {
    assert_eq!(b.project.automation.len(), b.lanes, "{label}");
    let out = studio_engine::render(&b.project, SR, 0.0, Some(1.0));
    let mut peak = 0f32;
    for x in out.left.iter().chain(&out.right) {
        if !x.is_finite() {
            problems.push(format!("{label}: non-finite output"));
            return;
        }
        peak = peak.max(x.abs());
    }
    let ceiling = if PEAK_BY_DESIGN.contains(&label) {
        f32::INFINITY
    } else {
        PEAK
    };
    if peak > ceiling {
        problems.push(format!("{label}: peak {peak} over {ceiling}"));
    }
    if b.lanes > 0 && must_change {
        let plain = studio_engine::render(&b.plain, SR, 0.0, Some(1.0));
        let same = plain
            .left
            .iter()
            .zip(&out.left)
            .all(|(a, b)| (a - b).abs() < 1e-7);
        if same {
            problems.push(format!("{label}: {} lanes change nothing", b.lanes));
        }
    }
}

#[test]
fn every_instrument_param_automates() {
    let mut problems = Vec::new();
    for info in studio_synths::infos() {
        let must_change = !SILENT_BY_DESIGN.contains(&info.kind);
        check_with(
            info.kind,
            &build(info.kind, None),
            must_change,
            &mut problems,
        );
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn every_effect_param_automates() {
    let mut problems = Vec::new();
    for info in studio_fx::infos() {
        let b = build("synth.basic", Some(info));
        check(info.kind, &b, &mut problems);
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
