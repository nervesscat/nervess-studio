//! Real-time safety: the audio thread's entry points must not allocate or free. A counting global
//! allocator (this test binary only) records allocations made while a thread has armed it; the
//! stress project is rendered through `render_block`, `render_idle`, `release_notes` and
//! `panic`, and any allocation fails the test.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};
use studio_bench::*;
use studio_engine::BLOCK;

struct Counting;

static ALLOCS: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    static ARMED: Cell<bool> = const { Cell::new(false) };
}

fn note() {
    if ARMED.try_with(|a| a.get()).unwrap_or(false) {
        ALLOCS.fetch_add(1, Ordering::Relaxed);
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
    let before = ALLOCS.load(Ordering::Relaxed);
    ARMED.with(|a| a.set(true));
    f();
    ARMED.with(|a| a.set(false));
    ALLOCS.load(Ordering::Relaxed) - before
}

#[test]
fn the_counter_counts() {
    assert!(allocations(|| drop(std::hint::black_box(vec![1u8; 16]))) >= 1);
}

#[test]
fn rendering_the_stress_project_does_not_allocate() {
    let project = stress_project();
    let mut r = renderer_for(&project);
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
