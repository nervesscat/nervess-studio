//! Changing the sample rate or the buffer size while running.
//!
//! The realtime engine follows a new output rate by being rebuilt at it (`channel(rate)`, the
//! project sent again, playback resumed where it was), so what must hold is that **every device
//! sounds the same at every rate**: an instrument plays the same pitch, and an effect's time
//! constants (delay times, decays, attack and release) are in seconds, not samples. A device
//! that assumes 48 kHz is out of tune or out of time at 44.1 or 96 kHz.
//!
//! - Instruments with a clear pitch at 48 kHz play A3 within [`PITCH_TOLERANCE`] of it at
//!   44.1 and 96 kHz too, and every instrument's loudness envelope (10 ms windows) matches.
//! - Every effect's response to the same input has the same envelope at every rate.
//! - The transport advances in seconds, not samples, and resumes where it was after a rebuild.
//! - The callback size may change on every call (some drivers do that).

use studio_core::{Actor, Command, NoteSpec, Project, Session, Source, TrackKind};
use studio_device::DeviceInfo;
use studio_engine::realtime::channel;

const RATES: [f32; 2] = [44_100.0, 96_000.0];
const REF: f32 = 48_000.0;
const SECONDS: f32 = 0.6;
/// Relative pitch error allowed: 1% is 17 cents.
const PITCH_TOLERANCE: f32 = 0.01;
/// Envelope difference allowed: the mean absolute difference of the 10 ms RMS envelopes, over
/// the mean envelope.
const ENVELOPE_TOLERANCE: f32 = 0.25;

/// RMS in 10 ms windows, of the mid channel.
fn envelope(l: &[f32], r: &[f32], sr: f32) -> Vec<f32> {
    let w = (0.01 * sr) as usize;
    l.chunks(w)
        .zip(r.chunks(w))
        .map(|(a, b)| {
            let s: f32 = a.iter().zip(b).map(|(x, y)| (0.5 * (x + y)).powi(2)).sum();
            (s / a.len() as f32).sqrt()
        })
        .collect()
}

/// How far apart two envelopes are, relative to the first's level.
fn envelope_distance(a: &[f32], b: &[f32]) -> f32 {
    let n = a.len().min(b.len());
    let level: f32 = a[..n].iter().sum::<f32>() / n as f32;
    if level < 1e-5 {
        return 0.0;
    }
    let diff: f32 = a[..n]
        .iter()
        .zip(&b[..n])
        .map(|(x, y)| (x - y).abs())
        .sum::<f32>()
        / n as f32;
    diff / level
}

/// (frequency, strength 0..1) from the autocorrelation of `x` between 50 Hz and 2 kHz.
fn pitch(x: &[f32], sr: f32) -> (f32, f32) {
    let (lo, hi) = ((sr / 2_000.0) as usize, (sr / 50.0) as usize);
    let n = x.len() - hi;
    let energy: f32 = x[..n].iter().map(|v| v * v).sum();
    if energy < 1e-6 {
        return (0.0, 0.0);
    }
    let ac = |lag: usize| {
        x[..n]
            .iter()
            .zip(&x[lag..lag + n])
            .map(|(a, b)| a * b)
            .sum::<f32>()
    };
    let vals: Vec<f32> = (lo..=hi).map(ac).collect();
    // The first peak above 90% of the best: the fundamental, not a multiple of its period.
    let best = vals.iter().cloned().fold(f32::MIN, f32::max);
    let mut i = 1;
    while i + 1 < vals.len() {
        if vals[i] >= 0.9 * best && vals[i] >= vals[i - 1] && vals[i] >= vals[i + 1] {
            break;
        }
        i += 1;
    }
    // Parabolic interpolation around the peak.
    let (a, b, c) = (
        vals[i - 1],
        vals[i],
        vals.get(i + 1).copied().unwrap_or(vals[i]),
    );
    let d = 0.5 * (a - c) / (a - 2.0 * b + c).min(-1e-12);
    let lag = (lo + i) as f32 + d;
    (sr / lag, (b / energy).clamp(0.0, 1.0))
}

fn render_instrument(kind: &str, sr: f32, pitch: u8) -> (Vec<f32>, Vec<f32>) {
    let mut inst = studio_synths::create(kind, sr).unwrap();
    inst.set_tempo(120.0);
    let frames = (SECONDS * sr) as usize;
    let (mut l, mut r) = (vec![0f32; frames], vec![0f32; frames]);
    let off = (0.4 * sr) as usize;
    inst.note_on(pitch, 0.8);
    for (i, (cl, cr)) in l.chunks_mut(128).zip(r.chunks_mut(128)).enumerate() {
        if i * 128 <= off && off < (i + 1) * 128 {
            inst.note_off(pitch);
        }
        inst.render(cl, cr);
    }
    (l, r)
}

fn render_effect(kind: &str, sr: f32) -> (Vec<f32>, Vec<f32>) {
    let mut fx = studio_fx::create(kind, sr).unwrap();
    fx.set_tempo(120.0);
    let frames = (SECONDS * sr) as usize;
    // A 50 ms tone burst, then 100 ms of quiet, then a 30 ms burst: attack, release and tails.
    let mut l: Vec<f32> = (0..frames)
        .map(|i| {
            let t = i as f32 / sr;
            let on = (0.0..0.05).contains(&t) || (0.15..0.18).contains(&t);
            if on {
                0.5 * (std::f32::consts::TAU * 220.0 * t).sin()
            } else {
                0.0
            }
        })
        .collect();
    let mut r = l.clone();
    let key = l.clone();
    for ((cl, cr), k) in l
        .chunks_mut(128)
        .zip(r.chunks_mut(128))
        .zip(key.chunks(128))
    {
        if fx.accepts_sidechain() {
            fx.process_sidechain(cl, cr, k, k);
        } else {
            fx.process(cl, cr);
        }
    }
    (l, r)
}

/// Devices whose sound depends on the rate by design (a fixed-rate chip's aliasing, noise that
/// is white per sample), with why: their envelopes are still compared, their pitch is not.
const RATE_COLOURED: &[(&str, &str)] = &[];

#[test]
fn every_instrument_sounds_the_same_at_every_rate() {
    let _ftz = studio_dsp::FlushDenormals::new();
    let mut problems = Vec::new();
    let infos: Vec<&'static DeviceInfo> = studio_synths::infos().collect();
    for info in infos {
        let (rl, rr) = render_instrument(info.kind, REF, 57);
        let renv = envelope(&rl, &rr, REF);
        let held = &rl[(0.1 * REF) as usize..(0.35 * REF) as usize];
        let (f0, strength) = pitch(held, REF);
        for sr in RATES {
            let (l, r) = render_instrument(info.kind, sr, 57);
            let d = envelope_distance(&renv, &envelope(&l, &r, sr));
            if d > ENVELOPE_TOLERANCE {
                problems.push(format!(
                    "{} at {sr} Hz: envelope differs from 48 kHz by {:.0}%",
                    info.kind,
                    d * 100.0
                ));
            }
            if strength > 0.8 && !RATE_COLOURED.iter().any(|(k, _)| *k == info.kind) {
                let held = &l[(0.1 * sr) as usize..(0.35 * sr) as usize];
                let (f, s) = pitch(held, sr);
                if s < 0.5 || (f / f0 - 1.0).abs() > PITCH_TOLERANCE {
                    problems.push(format!(
                        "{} at {sr} Hz: plays {f:.1} Hz (strength {s:.2}) where 48 kHz plays {f0:.1} Hz",
                        info.kind
                    ));
                }
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn every_effect_sounds_the_same_at_every_rate() {
    let _ftz = studio_dsp::FlushDenormals::new();
    let mut problems = Vec::new();
    for info in studio_fx::infos() {
        let (rl, rr) = render_effect(info.kind, REF);
        let renv = envelope(&rl, &rr, REF);
        for sr in RATES {
            let (l, r) = render_effect(info.kind, sr);
            let d = envelope_distance(&renv, &envelope(&l, &r, sr));
            if d > ENVELOPE_TOLERANCE {
                problems.push(format!(
                    "{} at {sr} Hz: envelope differs from 48 kHz by {:.0}%",
                    info.kind,
                    d * 100.0
                ));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

fn song() -> Project {
    let me = Actor::agent("rate");
    let mut s = Session::new(Project::default());
    let mut run = |c: Command| s.execute(&me, Source::Script, c).unwrap().created;
    let t = run(Command::AddTrack {
        name: "T".into(),
        kind: TrackKind::Instrument,
        color: None,
        index: None,
    })[0];
    run(Command::SetInstrument {
        track: t,
        kind: "synth.basic".into(),
        name: None,
    });
    let c = run(Command::AddMidiClip {
        track: t,
        start: 0.0,
        length: 64.0,
        name: None,
    })[0];
    run(Command::AddNotes {
        clip: c,
        notes: (0..64)
            .map(|b| NoteSpec {
                pitch: 48 + (b % 12) as u8,
                start: b as f64,
                length: 0.5,
                velocity: 0.8,
            })
            .collect(),
    });
    s.project().clone()
}

#[test]
fn the_transport_runs_in_seconds_at_every_rate_and_resumes_after_a_rebuild() {
    let project = song();
    let mut position = 0.0;
    // Play a second at each rate in turn, rebuilding the engine at each, as a device change
    // does: the song moves on by 2 beats (120 bpm) each time, from where it was.
    for (i, sr) in [48_000.0f32, 44_100.0, 96_000.0, 22_050.0, 192_000.0]
        .into_iter()
        .enumerate()
    {
        let (mut c, mut p) = channel(sr);
        c.set_project(&project);
        c.seek(position);
        c.play();
        let frames = sr as usize;
        let mut buf = vec![0f32; 512 * 2];
        let mut peak = 0f32;
        let mut done = 0;
        while done < frames {
            let n = 512.min(frames - done);
            p.process(&mut buf[..n * 2], 2);
            peak = buf[..n * 2].iter().fold(peak, |m, x| m.max(x.abs()));
            done += n;
        }
        let now = c.transport().position_beats;
        assert!(
            (now - position - 2.0).abs() < 1e-3,
            "at {sr} Hz a second moved the song {} beats, not 2",
            now - position
        );
        assert!(peak > 0.01, "run {i} at {sr} Hz is silent");
        position = now;
    }
}

#[test]
fn a_callback_size_that_changes_every_call_keeps_time_and_sound() {
    let project = song();
    let (mut c, mut p) = channel(48_000.0);
    c.set_project(&project);
    c.play();
    let sizes = [1usize, 7, 64, 333, 2048, 16, 4096, 513, 2, 1024];
    let mut buf = vec![0f32; 4096 * 2];
    let (mut frames, mut i, mut peak) = (0usize, 0, 0f32);
    while frames < 96_000 {
        let n = sizes[i % sizes.len()];
        i += 1;
        p.process(&mut buf[..n * 2], 2);
        assert!(buf[..n * 2].iter().all(|x| x.is_finite()));
        peak = buf[..n * 2].iter().fold(peak, |m, x| m.max(x.abs()));
        frames += n;
    }
    let beats = c.transport().position_beats;
    let expect = frames as f64 / 48_000.0 * 2.0;
    assert!(
        (beats - expect).abs() < 1e-6,
        "{beats} beats after {frames} frames, not {expect}"
    );
    assert!(peak > 0.01);
    assert_eq!(c.monitor().non_finite_blocks(), 0);
}
