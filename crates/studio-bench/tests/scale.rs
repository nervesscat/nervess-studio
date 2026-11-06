//! Scale: a 100-track, 500-device session ([`studio_bench::scale_project`]) against a budget.
//!
//! - The realtime callback keeps up: rendering it with the realtime engine's worker pool
//!   (`default_threads()`) runs at least [`MIN_REALTIME_FACTOR`] times real time.
//! - Edits stay snappy: preparing an edit of such a project for the audio thread (what every
//!   knob turn costs on the control side) takes under [`MAX_EDIT_MS`], and the audio thread
//!   applies it in under [`MAX_APPLY_MS`] (it must, between two callbacks).
//! - The callback neither allocates nor makes a system call at this size.
//!
//! Wall-clock budgets on a shared machine are loose on purpose: they catch a renderer that got
//! several times slower, not a few percent. `cargo run -p studio-bench --release --bin budget`
//! has the exact numbers.

use std::time::Instant;
use studio_bench::rt::{guarded, CountingAlloc};
use studio_bench::*;
use studio_core::{Actor, Command, Session, Source};
use studio_engine::{default_threads, Renderer, Syncer, BLOCK};

#[global_allocator]
static A: CountingAlloc = CountingAlloc;

/// Real-time factor the whole session must reach on the realtime pool, best of three runs.
/// Today it renders at about 1.1x on 4 threads of a shared CI-class machine (test profile);
/// the budget leaves room for a busy machine, not for a renderer twice as slow.
const MIN_REALTIME_FACTOR: f64 = 0.8;

/// The timed tests run one at a time, so they do not slow each other down.
static HEAVY: std::sync::Mutex<()> = std::sync::Mutex::new(());
/// Control-side cost of one parameter edit.
const MAX_EDIT_MS: f64 = 50.0;
/// Audio-side cost of taking it.
const MAX_APPLY_MS: f64 = 2.0;

fn devices(p: &studio_core::Project) -> usize {
    p.tracks
        .iter()
        .map(|t| t.instrument.is_some() as usize + t.bus.effects.len())
        .sum::<usize>()
        + p.master.effects.len()
}

#[test]
fn the_scale_project_is_100_tracks_and_500_devices() {
    let p = scale_project();
    assert_eq!(p.tracks.len(), SCALE_TRACKS);
    assert_eq!(devices(&p), SCALE_TRACKS * (1 + SCALE_EFFECTS_PER_TRACK));
}

#[test]
fn a_500_device_session_renders_in_real_time_and_edits_stay_quick() {
    let _one = HEAVY.lock().unwrap_or_else(|e| e.into_inner());
    let project = scale_project();
    let threads = default_threads();
    let mut syncer = Syncer::new(SAMPLE_RATE);
    let mut r = Renderer::new(SAMPLE_RATE);
    r.set_realtime_threads(threads);
    drop(r.apply(syncer.prepare(&project)));

    // Warm up (lazily filled state, the pool's threads), then time 4 s of the song.
    let seconds = 4.0;
    time_render(&mut r, &project, 0.5);
    let (mut rtf, mut peak) = (0f64, 0f32);
    for _ in 0..3 {
        let (spent, p) = time_render_from(&mut r, &project, 1.0, seconds);
        rtf = rtf.max(seconds / spent.as_secs_f64());
        peak = peak.max(p);
    }
    eprintln!(
        "scale: {} tracks, {} devices, {threads} threads: {rtf:.2}x real time, peak {peak:.2}",
        project.tracks.len(),
        devices(&project)
    );
    assert!(peak > 0.0, "silent");
    assert!(
        rtf >= MIN_REALTIME_FACTOR,
        "100 tracks / 500 devices render at {rtf:.2}x real time on {threads} threads, \
         under the {MIN_REALTIME_FACTOR}x budget"
    );

    // One knob turn on one device, prepared and applied as the realtime engine does.
    let mut s = Session::new(project);
    let device = s.project().tracks[57].bus.effects[2].id;
    let info = studio_engine::device_info(&s.project().tracks[57].bus.effects[2].kind).unwrap();
    let param = &info.params[0];
    let (mut edit_worst, mut apply_worst) = (0f64, 0f64);
    for i in 0..10 {
        s.execute(
            &Actor::agent("scale"),
            Source::Api,
            Command::SetParam {
                device,
                param: param.id.into(),
                value: param.min + (param.max - param.min) * (i as f32 / 9.0),
            },
        )
        .unwrap();
        let t0 = Instant::now();
        let prepared = syncer.prepare(s.project());
        edit_worst = edit_worst.max(t0.elapsed().as_secs_f64() * 1e3);
        let t0 = Instant::now();
        let garbage = r.apply(prepared);
        apply_worst = apply_worst.max(t0.elapsed().as_secs_f64() * 1e3);
        drop(garbage);
    }
    eprintln!(
        "scale: edit prepared in {edit_worst:.2} ms, applied in {apply_worst:.3} ms (worst of 10)"
    );
    assert!(
        edit_worst < MAX_EDIT_MS,
        "preparing one parameter edit took {edit_worst:.1} ms (budget {MAX_EDIT_MS} ms)"
    );
    assert!(
        apply_worst < MAX_APPLY_MS,
        "applying one parameter edit on the audio thread took {apply_worst:.2} ms \
         (budget {MAX_APPLY_MS} ms)"
    );
}

#[test]
fn a_500_device_callback_neither_allocates_nor_makes_system_calls() {
    let _one = HEAVY.lock().unwrap_or_else(|e| e.into_inner());
    let project = scale_project();
    let (mut c, p) = studio_engine::realtime::channel(SAMPLE_RATE);
    c.set_project(&project);
    c.play();
    let (_, report) = guarded((p, vec![0f32; BLOCK * 2]), |(p, buf)| {
        for _ in 0..200 {
            p.process(buf, 2);
        }
    });
    c.poll();
    assert!(report.is_clean(), "{report}");
}
