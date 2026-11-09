//! The routing a mix uses renders on the audio thread without allocating or making a system
//! call: tracks inside a group (and a group in a group), pre- and post-fader sends to a return,
//! a compressor keyed from another track (sidechain), and automation lanes on a track's volume
//! and pan, the master volume and a device parameter, all in the realtime engine's callback,
//! at a small and a large buffer size, with a loop wrapping and a seek.

use studio_bench::rt::{guarded, CountingAlloc};
use studio_core::{
    Actor, AutomationPoint, AutomationTarget, Command, Id, NoteSpec, Project, Session, Source,
    TrackKind,
};
use studio_engine::realtime::channel;

#[global_allocator]
static A: CountingAlloc = CountingAlloc;

fn run(s: &mut Session, c: Command) -> Vec<Id> {
    s.execute(&Actor::agent("rt"), Source::Api, c)
        .expect("command")
        .created
}

fn instrument_track(s: &mut Session, synth: &str, pitch: u8) -> Id {
    let t = run(
        s,
        Command::AddTrack {
            name: synth.into(),
            kind: TrackKind::Instrument,
            color: None,
            index: None,
        },
    )[0];
    run(
        s,
        Command::SetInstrument {
            track: t,
            kind: synth.into(),
            name: None,
        },
    );
    let c = run(
        s,
        Command::AddMidiClip {
            track: t,
            start: 0.0,
            length: 8.0,
            name: None,
        },
    )[0];
    run(
        s,
        Command::AddNotes {
            clip: c,
            notes: (0..16)
                .map(|i| NoteSpec {
                    pitch: pitch + (i % 4) as u8 * 3,
                    start: i as f64 * 0.5,
                    length: 0.4,
                    velocity: 0.8,
                })
                .collect(),
        },
    );
    t
}

fn ramp(beat_end: f64, from: f32, to: f32) -> Vec<AutomationPoint> {
    vec![
        AutomationPoint {
            beat: 0.0,
            value: from,
            curve: 0.0,
            shape: Default::default(),
        },
        AutomationPoint {
            beat: beat_end,
            value: to,
            curve: 0.3,
            shape: Default::default(),
        },
    ]
}

fn project() -> Project {
    let mut s = Session::new(Project::default());
    let kick = instrument_track(&mut s, "synth.drums", 36);
    let bass = instrument_track(&mut s, "synth.basic", 36);
    let pad = instrument_track(&mut s, "synth.poly", 60);
    let lead = instrument_track(&mut s, "synth.fm4", 72);
    // Bass and pad in a group, that group and the lead in another.
    let inner = run(
        &mut s,
        Command::GroupTracks {
            tracks: vec![bass, pad],
            name: None,
        },
    )[0];
    run(
        &mut s,
        Command::GroupTracks {
            tracks: vec![inner, lead],
            name: None,
        },
    );
    // The bass ducks under the kick.
    let comp = run(
        &mut s,
        Command::AddEffect {
            track: Some(bass),
            kind: "fx.compressor".into(),
            name: None,
            index: None,
        },
    )[0];
    run(
        &mut s,
        Command::SetSidechain {
            device: comp,
            source: Some(kick),
        },
    );
    // A reverb return fed before and after the faders.
    let ret = run(
        &mut s,
        Command::AddTrack {
            name: "Verb".into(),
            kind: TrackKind::Return,
            color: None,
            index: None,
        },
    )[0];
    run(
        &mut s,
        Command::AddEffect {
            track: Some(ret),
            kind: "fx.hall".into(),
            name: None,
            index: None,
        },
    );
    for (track, pre_fader) in [(pad, true), (lead, false)] {
        run(
            &mut s,
            Command::SetSend {
                track,
                target: ret,
                level_db: -6.0,
                pre_fader,
            },
        );
    }
    // Automation: volume, pan, master and a filter cutoff.
    let cutoff = s
        .project()
        .tracks
        .iter()
        .find(|t| t.id == bass)
        .and_then(|t| t.instrument.as_ref())
        .unwrap()
        .id;
    for (target, points) in [
        (
            AutomationTarget::TrackVolume { track: pad },
            ramp(8.0, -24.0, 0.0),
        ),
        (
            AutomationTarget::TrackPan { track: lead },
            ramp(4.0, -1.0, 1.0),
        ),
        (AutomationTarget::MasterVolume, ramp(8.0, 0.0, -6.0)),
        (
            AutomationTarget::DeviceParam {
                device: cutoff,
                param: "cutoff".into(),
            },
            ramp(8.0, 200.0, 8_000.0),
        ),
    ] {
        run(&mut s, Command::AddAutomationLane { target, points });
    }
    run(
        &mut s,
        Command::SetLoopRegion {
            region: Some((0.0, 6.0)),
        },
    );
    s.project().clone()
}

#[test]
fn groups_sends_sidechains_and_automation_render_without_allocating() {
    let project = project();
    for frames in [32usize, 1024] {
        let (mut c, p) = channel(48_000.0);
        c.set_project(&project);
        c.play();
        // Four seconds: past the loop's end (3 s at 120 bpm), so it wraps.
        let calls = 4 * 48_000 / frames;
        let ((p, buf, peak), report) = guarded((p, vec![0f32; frames * 2], 0f32), move |st| {
            for _ in 0..calls {
                st.0.process(&mut st.1, 2);
                st.2 = st.1.iter().fold(st.2, |m, x| m.max(x.abs()));
            }
        });
        assert!(report.is_clean(), "{frames} frames: {report}");
        assert!(peak > 0.01, "{frames} frames: silent");
        // A seek, then more: the chase of held notes and the lanes from the new place.
        c.seek(2.5);
        let ((_, _, _), report) = guarded((p, buf, peak), move |st| {
            for _ in 0..calls / 4 {
                st.0.process(&mut st.1, 2);
            }
        });
        c.poll();
        assert!(report.is_clean(), "{frames} frames, after a seek: {report}");
    }
}
