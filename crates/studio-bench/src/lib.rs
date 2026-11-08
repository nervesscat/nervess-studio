//! Performance harness: a stress project that uses every built-in device, and helpers to time
//! devices and the renderer. Used by the `budget` binary (`cargo run -p studio-bench --release
//! --bin budget`) and the criterion benches; the numbers go in `docs/PERFORMANCE.md`.

pub mod rt;

use std::time::{Duration, Instant};
use studio_core::{Actor, Command, Id, NoteSpec, Project, Session, Source, TrackKind};
use studio_device::{Effect, Instrument};
use studio_engine::{Renderer, Syncer, BLOCK};

pub const SAMPLE_RATE: f32 = 48_000.0;
/// Tracks in the stress project.
pub const TRACKS: usize = 16;
/// Length of the stress project's clips, in bars of 4/4 (16 s at 120 bpm).
pub const BARS: usize = 8;
/// Seconds the budget renders: the whole stress project plus 4 s of release tails.
pub const STRESS_SECONDS: f64 = 20.0;

fn run(s: &mut Session, cmd: Command) -> Vec<Id> {
    s.execute(&Actor::agent("bench"), Source::Api, cmd)
        .expect("bench command")
        .created
}

/// Dense notes for track `t`: sixteenths with a 3-note chord on every beat, spread over the
/// keyboard, deterministic.
pub fn dense_notes(t: usize, beats: usize) -> Vec<NoteSpec> {
    let root = 36 + (t as u8 * 5) % 36;
    let mut notes = Vec::new();
    for step in 0..beats * 4 {
        let start = step as f64 * 0.25;
        let pitch = root + [0, 7, 12, 3, 10, 5, 15, 2][step % 8];
        notes.push(NoteSpec {
            pitch,
            start,
            length: 0.2,
            velocity: 0.6 + 0.4 * ((step * 7 + t) % 5) as f32 / 4.0,
        });
        if step % 4 == 0 {
            for iv in [4, 7, 11] {
                notes.push(NoteSpec {
                    pitch: root + 12 + iv,
                    start,
                    length: 0.9,
                    velocity: 0.7,
                });
            }
        }
    }
    notes
}

/// 16 instrument tracks cycling through every built-in synth, every built-in effect spread over
/// the track buses (the rest on the master), dense notes on every track for [`BARS`] bars.
pub fn stress_project() -> Project {
    let mut s = Session::new(Project::default());
    let synths: Vec<&str> = studio_synths::infos().map(|i| i.kind).collect();
    let effects: Vec<&str> = studio_fx::infos().map(|i| i.kind).collect();
    let beats = BARS * 4;
    let mut tracks = Vec::new();
    for t in 0..TRACKS {
        let kind = synths[t % synths.len()];
        let track = run(
            &mut s,
            Command::AddTrack {
                name: format!("{t} {kind}"),
                kind: TrackKind::Instrument,
                color: None,
                index: None,
            },
        )[0];
        run(
            &mut s,
            Command::SetInstrument {
                track,
                kind: kind.into(),
                name: None,
            },
        );
        let clip = run(
            &mut s,
            Command::AddMidiClip {
                track,
                start: 0.0,
                length: beats as f64,
                name: None,
            },
        )[0];
        run(
            &mut s,
            Command::AddNotes {
                clip,
                notes: dense_notes(t, beats),
            },
        );
        run(
            &mut s,
            Command::SetTrackVolume {
                track,
                volume_db: -12.0,
            },
        );
        tracks.push(track);
    }
    // One effect per track first, then the rest on the master.
    for (i, kind) in effects.iter().enumerate() {
        run(
            &mut s,
            Command::AddEffect {
                track: tracks.get(i).copied(),
                kind: (*kind).into(),
                name: None,
                index: None,
            },
        );
    }
    s.project().clone()
}

/// Bars in the arrangement project.
pub const ARRANGEMENT_BARS: usize = 128;

/// A long song: 16 tracks of `synth.gameboy` (the cheapest synth, so the renderer's own work
/// shows), each with one 1-bar clip per bar of dense notes, 128 bars: 2048 clips, 57k notes.
pub fn arrangement_project() -> Project {
    let mut s = Session::new(Project::default());
    for t in 0..TRACKS {
        let track = run(
            &mut s,
            Command::AddTrack {
                name: format!("{t}"),
                kind: TrackKind::Instrument,
                color: None,
                index: None,
            },
        )[0];
        run(
            &mut s,
            Command::SetInstrument {
                track,
                kind: "synth.gameboy".into(),
                name: None,
            },
        );
        for bar in 0..ARRANGEMENT_BARS {
            let clip = run(
                &mut s,
                Command::AddMidiClip {
                    track,
                    start: bar as f64 * 4.0,
                    length: 4.0,
                    name: None,
                },
            )[0];
            run(
                &mut s,
                Command::AddNotes {
                    clip,
                    notes: dense_notes(t + bar, 4),
                },
            );
        }
    }
    s.project().clone()
}

/// Renders `seconds` of `project` from `from_beats`; as [`time_render`].
pub fn time_render_from(
    r: &mut Renderer,
    project: &Project,
    from_beats: f64,
    seconds: f64,
) -> (Duration, f32) {
    let total = (seconds * SAMPLE_RATE as f64) as usize;
    let bpf = project.tempo_bpm / 60.0 / SAMPLE_RATE as f64;
    let (mut l, mut rr) = ([0f32; BLOCK], [0f32; BLOCK]);
    let mut peak = 0f32;
    let t0 = Instant::now();
    let mut pos = 0;
    while pos < total {
        l.fill(0.0);
        rr.fill(0.0);
        r.render_block(from_beats + pos as f64 * bpf, &mut l, &mut rr);
        peak = l.iter().fold(peak, |m, x| m.max(x.abs()));
        pos += BLOCK;
    }
    (t0.elapsed(), peak)
}

/// A renderer holding `project`, ready to play, rendering tracks in turn.
pub fn renderer_for(project: &Project) -> Renderer {
    renderer_with_threads(project, 1)
}

/// A renderer holding `project` that renders tracks on `threads` threads.
pub fn renderer_with_threads(project: &Project, threads: usize) -> Renderer {
    let mut r = Renderer::new(SAMPLE_RATE);
    r.set_threads(threads);
    drop(r.apply(Syncer::new(SAMPLE_RATE).prepare(project)));
    r
}

/// Renders `seconds` of `project` from beat 0 in [`BLOCK`]-frame blocks; returns the wall time
/// and the output peak (so the work cannot be optimised away).
pub fn time_render(r: &mut Renderer, project: &Project, seconds: f64) -> (Duration, f32) {
    time_render_from(r, project, 0.0, seconds)
}

/// The stress project with the transport stopped, once every tail has died away (what an open,
/// idle studio costs): plays it through, waits `settle` seconds, then times `seconds` of
/// `render_idle`.
pub fn time_idle(r: &mut Renderer, project: &Project, settle: f64, seconds: f64) -> Duration {
    let (mut l, mut rr) = ([0f32; BLOCK], [0f32; BLOCK]);
    let blocks = |s: f64| (s * SAMPLE_RATE as f64 / BLOCK as f64) as usize;
    time_render(r, project, (BARS * 2) as f64);
    r.release_notes();
    for _ in 0..blocks(settle) {
        r.render_idle(&mut l, &mut rr);
    }
    let t0 = Instant::now();
    for _ in 0..blocks(seconds) {
        l.fill(0.0);
        rr.fill(0.0);
        r.render_idle(&mut l, &mut rr);
    }
    std::hint::black_box((&l, &rr));
    t0.elapsed()
}

/// Drives one instrument with the dense pattern (note-ons/offs at block boundaries, at 120 bpm),
/// for `seconds`. Returns the time spent in the device.
pub fn time_instrument(inst: &mut dyn Instrument, seconds: f64) -> Duration {
    let notes = dense_notes(0, 64);
    let total = (seconds * SAMPLE_RATE as f64) as usize;
    let bpf = 2.0 / SAMPLE_RATE as f64;
    let (mut l, mut r) = ([0f32; BLOCK], [0f32; BLOCK]);
    let mut on: Vec<(u8, f64)> = Vec::with_capacity(64);
    let mut next = 0;
    let mut spent = Duration::ZERO;
    let mut pos = 0;
    while pos < total {
        let (b0, b1) = (pos as f64 * bpf, (pos + BLOCK) as f64 * bpf);
        let t0 = Instant::now();
        // As the renderer runs it.
        let _ftz = studio_dsp::FlushDenormals::new();
        on.retain(|&(p, off)| {
            let keep = off >= b1;
            if !keep {
                inst.note_off(p);
            }
            keep
        });
        while next < notes.len() && notes[next].start < b1 {
            let n = &notes[next];
            if n.start >= b0 {
                inst.note_on(n.pitch, n.velocity);
                on.push((n.pitch, n.start + n.length));
            }
            next += 1;
        }
        l.fill(0.0);
        r.fill(0.0);
        inst.render(&mut l, &mut r);
        spent += t0.elapsed();
        std::hint::black_box((&l, &r));
        pos += BLOCK;
    }
    spent
}

/// Feeds one effect a bright, varying stereo signal for `seconds`; returns the time spent in it.
pub fn time_effect(fx: &mut dyn Effect, seconds: f64) -> Duration {
    let total = (seconds * SAMPLE_RATE as f64) as usize;
    let (mut l, mut r) = ([0f32; BLOCK], [0f32; BLOCK]);
    let mut phase = 0f32;
    let mut noise = 0x1234_5678u32;
    let mut spent = Duration::ZERO;
    let mut pos = 0;
    while pos < total {
        // Bursts and silence, so gates, compressors and tails all get exercised.
        let loud = (pos / 12_000) % 2 == 0;
        for i in 0..BLOCK {
            phase = (phase + 110.0 / SAMPLE_RATE).fract();
            noise ^= noise << 13;
            noise ^= noise >> 17;
            noise ^= noise << 5;
            let n = (noise as f32 / u32::MAX as f32) * 2.0 - 1.0;
            let v = if loud {
                (phase * 2.0 - 1.0) * 0.5 + n * 0.1
            } else {
                0.0
            };
            l[i] = v;
            r[i] = v * 0.9;
        }
        let t0 = Instant::now();
        let _ftz = studio_dsp::FlushDenormals::new();
        fx.process(&mut l, &mut r);
        spent += t0.elapsed();
        std::hint::black_box((&l, &r));
        pos += BLOCK;
    }
    spent
}

/// Tracks in the scale project.
pub const SCALE_TRACKS: usize = 100;
/// Effects on each of its tracks: with the instrument, 5 devices a track, 500 in all.
pub const SCALE_EFFECTS_PER_TRACK: usize = 4;

/// A big session: [`SCALE_TRACKS`] instrument tracks cycling through every built-in synth,
/// each with [`SCALE_EFFECTS_PER_TRACK`] effects cycling through every built-in effect, and a
/// part a real song has (a note on each beat, a chord every bar) for [`BARS`] bars.
pub fn scale_project() -> Project {
    let mut s = Session::new(Project::default());
    let synths: Vec<&str> = studio_synths::infos().map(|i| i.kind).collect();
    let effects: Vec<&str> = studio_fx::infos().map(|i| i.kind).collect();
    let beats = BARS * 4;
    let mut fx = 0;
    for t in 0..SCALE_TRACKS {
        let kind = synths[t % synths.len()];
        let track = run(
            &mut s,
            Command::AddTrack {
                name: format!("{t} {kind}"),
                kind: TrackKind::Instrument,
                color: None,
                index: None,
            },
        )[0];
        run(
            &mut s,
            Command::SetInstrument {
                track,
                kind: kind.into(),
                name: None,
            },
        );
        let clip = run(
            &mut s,
            Command::AddMidiClip {
                track,
                start: 0.0,
                length: beats as f64,
                name: None,
            },
        )[0];
        let root = 36 + (t * 7 % 36) as u8;
        let mut notes = Vec::new();
        for beat in 0..beats {
            notes.push(NoteSpec {
                pitch: root + [0, 7, 12, 3][beat % 4],
                start: beat as f64,
                length: 0.8,
                velocity: 0.7,
            });
            if beat % 4 == 0 {
                for iv in [4, 7] {
                    notes.push(NoteSpec {
                        pitch: root + 12 + iv,
                        start: beat as f64,
                        length: 3.5,
                        velocity: 0.6,
                    });
                }
            }
        }
        run(&mut s, Command::AddNotes { clip, notes });
        run(
            &mut s,
            Command::SetTrackVolume {
                track,
                volume_db: -24.0,
            },
        );
        for _ in 0..SCALE_EFFECTS_PER_TRACK {
            run(
                &mut s,
                Command::AddEffect {
                    track: Some(track),
                    kind: effects[fx % effects.len()].into(),
                    name: None,
                    index: None,
                },
            );
            fx += 1;
        }
    }
    s.project().clone()
}
