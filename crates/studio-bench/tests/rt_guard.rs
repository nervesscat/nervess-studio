//! The realtime engine's audio callback (`Processor::process`) for every built-in instrument and
//! effect with every preset, at several sample rates and buffer sizes, run under
//! [`studio_bench::rt::guarded`]: no allocation and no system call (no lock that waits, no
//! sleep, no I/O) may happen on the audio thread. Also checks the detector catches what it
//! should.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use studio_bench::rt::{guarded, CountingAlloc, Report};
use studio_core::{Actor, Command, Id, NoteSpec, Project, Session, Source, TrackKind};
use studio_device::DeviceInfo;
use studio_engine::realtime::channel;
use studio_engine::{Controller, Processor};

#[global_allocator]
static A: CountingAlloc = CountingAlloc;

// ---------------------------------------------------------------------------------------------
// The detector itself

#[test]
fn a_clean_closure_is_clean() {
    let (v, r) = guarded(vec![0f32; 64], |v| {
        for (i, x) in v.iter_mut().enumerate() {
            *x = (i as f32).sin();
        }
    });
    assert_eq!(v.len(), 64);
    assert!(r.is_clean(), "{r}");
}

#[test]
fn an_allocation_is_caught() {
    let (_, r) = guarded((), |_| drop(std::hint::black_box(vec![1u8; 16])));
    assert!(r.allocations >= 1, "{r}");
}

#[inline(never)]
fn allocates_here() -> Vec<u8> {
    std::hint::black_box(vec![7u8; 32])
}

#[test]
fn the_first_allocation_says_where_it_came_from() {
    let (_, r) = guarded((), |_| drop(allocates_here()));
    let bt = r.first_allocation.expect("a backtrace").to_string();
    assert!(bt.contains("allocates_here"), "{bt}");
    let (_, clean) = guarded((), |_| {});
    assert!(clean.first_allocation.is_none());
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn a_sleep_is_caught() {
    let (_, r) = guarded((), |_| {
        std::thread::sleep(std::time::Duration::from_micros(1))
    });
    assert!(r.syscalls_watched, "seccomp is not available here");
    assert!(r.syscall_count() >= 1, "{r}");
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn a_lock_that_waits_is_caught() {
    // The first guard loads symbol tables, which takes a while: get it done first.
    drop(guarded((), |_| {}));
    let m = Arc::new(Mutex::new(0));
    let (held_tx, held_rx) = std::sync::mpsc::channel();
    let (contend_tx, contend_rx) = std::sync::mpsc::channel();
    let holder = m.clone();
    // Another thread holds the lock a while; the guarded thread's futex wait for it is trapped
    // (and wakes at once, so `lock` retries until the holder lets go).
    let releaser = std::thread::spawn(move || {
        let g = holder.lock().unwrap();
        held_tx.send(()).unwrap();
        // Hold it until the guarded thread is about to wait for it (a loaded machine can
        // otherwise let the guarded thread start only after the lock is free).
        contend_rx.recv().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(200));
        drop(g);
    });
    held_rx.recv().unwrap();
    let m2 = m.clone();
    let (_, r) = guarded((), move |_| {
        contend_tx.send(()).unwrap();
        *m2.lock().unwrap() += 1;
    });
    releaser.join().unwrap();
    assert!(r.syscalls_watched);
    assert!(r.syscall_count() >= 1, "{r}");
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn waking_a_parked_thread_is_allowed() {
    let t = std::thread::spawn(std::thread::park);
    let handle = t.thread().clone();
    let (handle, r) = guarded(handle, |h| h.unpark());
    handle.unpark();
    t.join().unwrap();
    assert!(r.is_clean(), "{r}");
}

// ---------------------------------------------------------------------------------------------
// Every device, every preset, through the audio callback

const SAMPLE_RATES: [f32; 3] = [44_100.0, 48_000.0, 96_000.0];
/// Frames per callback: from tiny to large, and odd sizes the output may ask for.
const BUFFERS: [usize; 7] = [16, 64, 128, 257, 512, 1024, 2048];

fn run(s: &mut Session, cmd: Command) -> Vec<Id> {
    s.execute(&Actor::agent("rt-guard"), Source::Api, cmd)
        .expect("command")
        .created
}

fn track(s: &mut Session, name: &str, synth: &str) -> Id {
    let t = run(
        s,
        Command::AddTrack {
            name: name.into(),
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
    let clip = run(
        s,
        Command::AddMidiClip {
            track: t,
            start: 0.0,
            length: 4.0,
            name: None,
        },
    )[0];
    // A chord, a bass note, a drum map's kick/snare/hat, a fast run: notes start and end.
    let mut notes = Vec::new();
    for (i, pitch) in [36u8, 38, 42, 48, 60, 64, 67, 72, 84, 96]
        .into_iter()
        .enumerate()
    {
        notes.push(NoteSpec {
            pitch,
            start: (i % 4) as f64 * 0.5,
            length: 0.4 + (i % 3) as f64 * 0.7,
            velocity: 0.5 + (i % 5) as f32 * 0.1,
        });
    }
    run(s, Command::AddNotes { clip, notes });
    run(
        s,
        Command::SetTrackVolume {
            track: t,
            volume_db: -18.0,
        },
    );
    t
}

fn instrument_of(p: &Project, t: Id) -> Id {
    p.tracks
        .iter()
        .find(|tr| tr.id == t)
        .and_then(|tr| tr.instrument.as_ref())
        .map(|d| d.id)
        .expect("instrument")
}

fn preset_values(params: &[(&str, f32)]) -> BTreeMap<String, f32> {
    params.iter().map(|(k, v)| (k.to_string(), *v)).collect()
}

/// A project with one track per preset of `info` (plus one with its defaults): the instrument
/// itself, or the effect on a track playing `synth.basic`.
fn device_project(info: &'static DeviceInfo, instrument: bool) -> Project {
    let presets = if instrument {
        studio_synths::create(info.kind, 48_000.0)
            .unwrap()
            .presets()
    } else {
        studio_fx::create(info.kind, 48_000.0).unwrap().presets()
    };
    let mut s = Session::new(Project::default());
    for i in 0..=presets.len() {
        let name = if i == 0 {
            "defaults"
        } else {
            presets[i - 1].name
        };
        let t = track(
            &mut s,
            name,
            if instrument { info.kind } else { "synth.basic" },
        );
        let device = if instrument {
            instrument_of(s.project(), t)
        } else {
            run(
                &mut s,
                Command::AddEffect {
                    track: Some(t),
                    kind: info.kind.into(),
                    name: None,
                    index: None,
                },
            )[0]
        };
        if i > 0 {
            run(
                &mut s,
                Command::SetParams {
                    device,
                    params: preset_values(presets[i - 1].params),
                },
            );
        }
    }
    s.project().clone()
}

/// Runs the callback `seconds` long in `frames`-sized calls, with transport changes between
/// calls (sent by the controller, received on the audio thread), all guarded.
/// Also returns the output's peak.
fn exercise(c: &mut Controller, p: Processor, frames: usize, seconds: f32) -> (Report, f32) {
    let sr = p.sample_rate();
    let calls = ((seconds * sr) as usize / frames).max(4);
    let mut buf = vec![0f32; frames * 2];
    let mut p = p;
    let mut worst = Report::default();
    let mut peak = 0f32;
    // Messages are queued here, on the control side, then the audio thread takes them.
    for phase in 0..4 {
        match phase {
            0 => c.play(),
            1 => c.seek(2.0),
            2 => c.stop(),
            _ => {
                c.seek(0.5);
                c.play();
            }
        }
        let (back, r) = guarded((p, buf, peak), move |(p, buf, peak)| {
            for _ in 0..calls / 4 {
                p.process(buf, 2);
                *peak = buf.iter().fold(*peak, |m, x| m.max(x.abs()));
            }
        });
        (p, buf, peak) = back;
        merge(&mut worst, r);
        c.poll();
    }
    c.stop();
    let (_, r) = guarded((p, buf), |(p, buf)| p.process(buf, 2));
    merge(&mut worst, r);
    c.poll();
    (worst, peak)
}

fn merge(into: &mut Report, r: Report) {
    into.allocations += r.allocations;
    into.panicked |= r.panicked;
    into.syscalls_watched |= r.syscalls_watched;
    if into.first_allocation.is_none() {
        into.first_allocation = r.first_allocation;
    }
    for (nr, n) in r.syscalls {
        match into.syscalls.iter_mut().find(|s| s.0 == nr) {
            Some(s) => s.1 += n,
            None => into.syscalls.push((nr, n)),
        }
    }
}

fn check_all(instrument: bool) {
    let infos: Vec<&'static DeviceInfo> = if instrument {
        studio_synths::infos().collect()
    } else {
        studio_fx::infos().collect()
    };
    let mut offenders = Vec::new();
    for (i, info) in infos.iter().enumerate() {
        // Hosted-plugin and sample devices need files; everything built in runs.
        let project = device_project(info, instrument);
        // Every device at every sample rate; the buffer sizes rotate so each size meets
        // every kind of device across the run, and every device sees three of them.
        for (j, &sr) in SAMPLE_RATES.iter().enumerate() {
            let frames = BUFFERS[(i + j * 3) % BUFFERS.len()];
            let (mut c, p) = channel(sr);
            c.set_project(&project);
            let (r, peak) = exercise(&mut c, p, frames, 0.4);
            // An external instrument plays hardware over MIDI and makes no sound itself.
            if peak == 0.0 && info.kind != "synth.external" {
                offenders.push(format!("{} at {sr} Hz, {frames} frames: silent", info.kind));
            }
            if !r.is_clean() {
                offenders.push(format!("{} at {sr} Hz, {frames} frames: {r}", info.kind));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "the audio callback did what it must not:\n{}",
        offenders.join("\n")
    );
}

#[test]
fn every_instrument_and_preset_is_realtime_safe() {
    check_all(true);
}

#[test]
fn every_effect_and_preset_is_realtime_safe() {
    check_all(false);
}

/// Every buffer size on one busy project: the renderer's block splitting at each.
#[test]
fn every_buffer_size_is_realtime_safe() {
    let project = studio_bench::stress_project();
    let mut offenders = Vec::new();
    for frames in BUFFERS {
        let (mut c, p) = channel(48_000.0);
        c.set_project(&project);
        let (r, peak) = exercise(&mut c, p, frames, 0.5);
        assert!(peak > 0.0, "{frames} frames: silent");
        if !r.is_clean() {
            offenders.push(format!("{frames} frames: {r}"));
        }
    }
    assert!(offenders.is_empty(), "{}", offenders.join("\n"));
}
