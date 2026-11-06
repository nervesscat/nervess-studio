//! Real-time safety: the audio thread's entry points must not allocate or free. A counting global
//! allocator (this test binary only) records allocations made while a thread has armed it; the
//! stress project is rendered through `render_block`, `render_idle`, `release_notes` and
//! `panic`, and any allocation fails the test.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use studio_bench::*;
use studio_engine::BLOCK;

struct Counting;

thread_local! {
    static ARMED: Cell<bool> = const { Cell::new(false) };
    /// Per thread, so tests running in parallel do not count each other's allocations.
    static ALLOCS: Cell<usize> = const { Cell::new(0) };
}

fn note() {
    if ARMED.try_with(|a| a.get()).unwrap_or(false) {
        let _ = ALLOCS.try_with(|n| n.set(n.get() + 1));
    }
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        note();
        System.alloc(l)
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        note();
        System.alloc_zeroed(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        note();
        System.dealloc(p, l)
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        note();
        System.realloc(p, l, n)
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

/// Allocations `f` made on this thread.
fn allocations(f: impl FnOnce()) -> usize {
    let before = ALLOCS.with(|n| n.get());
    ARMED.with(|a| a.set(true));
    f();
    ARMED.with(|a| a.set(false));
    ALLOCS.with(|n| n.get()) - before
}

#[test]
fn the_counter_counts() {
    assert!(allocations(|| drop(std::hint::black_box(vec![1u8; 16]))) >= 1);
}

#[test]
fn rendering_the_stress_project_does_not_allocate() {
    check_render(1);
}

#[test]
fn rendering_on_worker_threads_does_not_allocate() {
    check_render(4);
}

fn check_render(threads: usize) {
    let project = stress_project();
    let mut r = renderer_with_threads(&project, threads);
    let bpf = project.tempo_bpm / 60.0 / SAMPLE_RATE as f64;
    let (mut l, mut rr) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
    // Two seconds: every track starts and ends notes, effects fill their buffers.
    let blocks = (2.0 * SAMPLE_RATE as f64 / BLOCK as f64) as usize;
    let n = allocations(|| {
        for b in 0..blocks {
            // Odd sizes too: the realtime output does not always ask for a whole block.
            let frames = if b % 7 == 3 { BLOCK - 61 } else { BLOCK };
            r.render_block(
                (b * BLOCK) as f64 * bpf,
                &mut l[..frames],
                &mut rr[..frames],
            );
        }
        r.release_notes();
        r.render_idle(&mut l, &mut rr);
        r.panic();
        r.render_idle(&mut l, &mut rr);
    });
    assert_eq!(n, 0, "the audio thread allocated {n} times");
}

/// The values a parameter sweep visits: both ends, the default and a few points between.
fn sweep(p: &studio_device::ParamInfo) -> [f32; 6] {
    let at = |t: f32| p.min + (p.max - p.min) * t;
    [p.max, p.min, at(0.37), p.default, at(0.81), p.default]
}

/// Parameter changes and tempo changes reach devices on the audio thread (`Renderer::apply`),
/// so every built-in device must take any value of any parameter, and keep rendering, without
/// allocating. Presets and voices are touched first so lazily built state is already there.
#[test]
fn every_device_takes_every_parameter_without_allocating() {
    let sr = SAMPLE_RATE;
    let (mut l, mut r) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
    let (kl, kr) = (vec![0.3f32; BLOCK], vec![-0.3f32; BLOCK]);
    let mut offenders = Vec::new();

    for info in studio_synths::infos() {
        let mut d = studio_synths::create(info.kind, sr).expect("registered synth");
        for pitch in [48, 60, 64, 67] {
            d.note_on(pitch, 0.8);
        }
        d.render(&mut l, &mut r);
        for p in info.params {
            let n = allocations(|| {
                for v in sweep(p) {
                    d.set_param(p.id, v);
                    d.render(&mut l, &mut r);
                }
            });
            if n > 0 {
                offenders.push(format!("{} {}: {n}", info.kind, p.id));
            }
        }
        let n = allocations(|| {
            d.note_on(72, 1.0);
            d.render(&mut l, &mut r);
            d.note_off(72);
            d.all_notes_off();
            d.render(&mut l, &mut r);
        });
        if n > 0 {
            offenders.push(format!("{} notes: {n}", info.kind));
        }
    }

    for info in studio_fx::infos() {
        let mut d = studio_fx::create(info.kind, sr).expect("registered effect");
        let side = d.accepts_sidechain();
        let mut run = |d: &mut Box<dyn studio_device::Effect>| {
            l.fill(0.25);
            r.fill(-0.25);
            if side {
                d.process_sidechain(&mut l, &mut r, &kl, &kr);
            } else {
                d.process(&mut l, &mut r);
            }
        };
        d.set_tempo(120.0);
        run(&mut d);
        for p in info.params {
            let n = allocations(|| {
                for v in sweep(p) {
                    d.set_param(p.id, v);
                    run(&mut d);
                }
            });
            if n > 0 {
                offenders.push(format!("{} {}: {n}", info.kind, p.id));
            }
        }
        let n = allocations(|| {
            d.set_tempo(87.0);
            run(&mut d);
            d.set_tempo(174.0);
            run(&mut d);
            d.reset();
            run(&mut d);
        });
        if n > 0 {
            offenders.push(format!("{} tempo/reset: {n}", info.kind));
        }
    }

    assert!(
        offenders.is_empty(),
        "allocated on the audio thread:\n{}",
        offenders.join("\n")
    );
}
