//! A real-time-safe worker pool: the audio thread hands out independent tasks (one per track)
//! and works on them too, without locks or allocation.
//!
//! Handing out work is one atomic word, `claim` = generation | task count | next task, so a
//! worker that wakes late can never take a task of a newer round. Idle workers spin briefly
//! and then park; the audio thread only ever unparks them (a non-blocking wake). It waits for
//! the round's last task by spinning, since it has just run out of tasks itself.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle, Thread};

/// Work split into tasks `0..count`, each run exactly once, on any thread of the pool.
pub(crate) trait Tasks: Sync {
    fn run(&self, task: usize);
}

/// Spins (tens of microseconds) before an idle worker parks, offline: back-to-back rounds find
/// it awake (5-10 % faster renders than parking at once).
const SPINS: u32 = 4_000;
/// Spins before parking for a realtime pool: its rounds are a whole block apart, so a long spin
/// only burns the laptop's battery (4000 spins cost 6-7 % of a core at 48 kHz / 256 frames).
const REALTIME_SPINS: u32 = 50;

const NEXT_BITS: u32 = 20;
const COUNT_BITS: u32 = 20;
const MASK: u64 = (1 << NEXT_BITS) - 1;
/// The most tasks one round can have.
pub(crate) const MAX_TASKS: usize = MASK as usize;

fn pack(generation: u64, count: usize, next: usize) -> u64 {
    (generation << (NEXT_BITS + COUNT_BITS)) | ((count as u64) << NEXT_BITS) | next as u64
}

fn generation(claim: u64) -> u64 {
    claim >> (NEXT_BITS + COUNT_BITS)
}

struct Shared {
    claim: AtomicU64,
    /// Tasks of the current round that have finished.
    done: AtomicUsize,
    /// The current round's `&dyn Tasks`, as a pointer to it on the caller's stack.
    job: AtomicPtr<()>,
    /// How long an idle worker spins before it parks.
    spins: u32,
    sleeping: Vec<AtomicBool>,
    quit: AtomicBool,
}

impl Shared {
    /// Claims and runs tasks of round `generation` until none are left.
    fn work(&self, generation_now: u64) {
        loop {
            let c = self.claim.load(Ordering::Acquire);
            if generation(c) != generation_now {
                return;
            }
            let next = (c & MASK) as usize;
            let count = ((c >> NEXT_BITS) & MASK) as usize;
            if next >= count {
                return;
            }
            if self
                .claim
                .compare_exchange_weak(c, c + 1, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
            {
                continue;
            }
            // SAFETY: the caller of `Pool::run` keeps the job alive until every task it handed
            // out is done, and this one is not done yet.
            let tasks: &dyn Tasks =
                unsafe { *(self.job.load(Ordering::Acquire) as *const &dyn Tasks) };
            // A panicking device must not leave the audio thread waiting forever.
            let _ = catch_unwind(AssertUnwindSafe(|| tasks.run(next)));
            self.done.fetch_add(1, Ordering::Release);
        }
    }
}

/// Worker threads that help [`Pool::run`]'s caller with its tasks.
pub(crate) struct Pool {
    shared: Arc<Shared>,
    threads: Vec<Thread>,
    handles: Vec<JoinHandle<()>>,
    generation: u64,
}

impl Pool {
    /// A pool with `workers` threads besides the caller's. With `realtime`, workers run at the
    /// priority the audio callback has (time-critical on Windows, as cpal sets it), so one that
    /// holds a task is not preempted while the callback waits for it. Spawns threads: not for
    /// the audio thread.
    pub(crate) fn new(workers: usize, realtime: bool) -> Self {
        let shared = Arc::new(Shared {
            claim: AtomicU64::new(0),
            done: AtomicUsize::new(0),
            job: AtomicPtr::new(std::ptr::null_mut()),
            spins: if realtime { REALTIME_SPINS } else { SPINS },
            sleeping: (0..workers).map(|_| AtomicBool::new(false)).collect(),
            quit: AtomicBool::new(false),
        });
        if realtime {
            crate::rt::start_worker_report(workers);
        }
        let handles: Vec<JoinHandle<()>> = (0..workers)
            .map(|w| {
                let shared = shared.clone();
                thread::Builder::new()
                    .name(format!("audio-worker-{w}"))
                    .spawn(move || {
                        if realtime {
                            crate::rt::record_worker(w, boost_priority());
                        }
                        worker(&shared, w)
                    })
                    .expect("spawn audio worker")
            })
            .collect();
        Self {
            shared,
            threads: handles.iter().map(|h| h.thread().clone()).collect(),
            handles,
            generation: 0,
        }
    }

    pub(crate) fn workers(&self) -> usize {
        self.threads.len()
    }

    /// Runs tasks `0..count` on this thread and the workers; returns when all are done.
    /// Does not allocate, lock or block.
    pub(crate) fn run(&mut self, tasks: &dyn Tasks, count: usize) {
        assert!(count <= MAX_TASKS);
        let s = &*self.shared;
        let job: &dyn Tasks = tasks;
        s.job
            .store(&job as *const &dyn Tasks as *mut (), Ordering::Relaxed);
        s.done.store(0, Ordering::Relaxed);
        self.generation = (self.generation + 1) & ((1 << (64 - NEXT_BITS - COUNT_BITS)) - 1);
        s.claim
            .store(pack(self.generation, count, 0), Ordering::SeqCst);
        for (w, sleeping) in s.sleeping.iter().enumerate() {
            if sleeping.swap(false, Ordering::SeqCst) {
                self.threads[w].unpark();
            }
        }
        s.work(self.generation);
        while s.done.load(Ordering::Acquire) < count {
            std::hint::spin_loop();
        }
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        self.shared.quit.store(true, Ordering::SeqCst);
        for t in &self.threads {
            t.unpark();
        }
        for h in self.handles.drain(..) {
            let _ = h.join();
        }
    }
}

/// Raises the calling worker's priority, and says what it got. Windows does not report it here
/// (`unknown`).
#[cfg(windows)]
fn boost_priority() -> crate::rt::RealtimeStatus {
    type Handle = *mut std::ffi::c_void;
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentThread() -> Handle;
        fn SetThreadPriority(thread: Handle, priority: i32) -> i32;
    }
    const THREAD_PRIORITY_TIME_CRITICAL: i32 = 15;
    // SAFETY: plain Win32 calls on the current thread's pseudo-handle; failure is harmless.
    unsafe {
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
    }
    crate::rt::RealtimeStatus::unknown()
}

/// On Linux the audio thread is made realtime (`crate::rt`), so its workers are too, a step
/// below it: a worker holding a task must not be preempted by a desktop program while the
/// callback waits for it (priority inversion).
#[cfg(target_os = "linux")]
fn boost_priority() -> crate::rt::RealtimeStatus {
    crate::rt::promote_worker()
}

/// Elsewhere the audio thread's priority is up to the audio backend; workers keep the default.
#[cfg(not(any(windows, target_os = "linux")))]
fn boost_priority() -> crate::rt::RealtimeStatus {
    crate::rt::RealtimeStatus::unknown()
}

fn worker(s: &Shared, w: usize) {
    // Devices run here as on the audio thread.
    let _ftz = studio_dsp::FlushDenormals::new();
    let mut seen = 0;
    loop {
        let mut spins = 0;
        let now = loop {
            if s.quit.load(Ordering::Acquire) {
                return;
            }
            let g = generation(s.claim.load(Ordering::Acquire));
            if g != seen {
                break g;
            }
            if spins < s.spins {
                spins += 1;
                std::hint::spin_loop();
                continue;
            }
            s.sleeping[w].store(true, Ordering::SeqCst);
            if generation(s.claim.load(Ordering::SeqCst)) != seen || s.quit.load(Ordering::SeqCst) {
                s.sleeping[w].store(false, Ordering::Relaxed);
                continue;
            }
            thread::park();
            s.sleeping[w].store(false, Ordering::Relaxed);
            spins = 0;
        };
        seen = now;
        s.work(now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU32;

    struct Count(Vec<AtomicU32>);

    impl Tasks for Count {
        fn run(&self, task: usize) {
            self.0[task].fetch_add(1, Ordering::Relaxed);
        }
    }

    #[test]
    fn every_task_runs_exactly_once_per_round() {
        let mut pool = Pool::new(3, false);
        let tasks = Count((0..37).map(|_| AtomicU32::new(0)).collect());
        for round in 1..=2_000u32 {
            let n = 1 + (round as usize * 7) % 37;
            pool.run(&tasks, n);
            if round % 500 == 0 {
                // Let the workers fall asleep, so waking them is covered too.
                thread::sleep(std::time::Duration::from_millis(5));
            }
        }
        let total: u32 = tasks.0.iter().map(|c| c.load(Ordering::Relaxed)).sum();
        let want: u32 = (1..=2_000u32).map(|r| 1 + (r * 7) % 37).sum();
        assert_eq!(total, want);
    }

    struct Boom;

    impl Tasks for Boom {
        fn run(&self, task: usize) {
            if task == 1 {
                panic!("a device panicked");
            }
        }
    }

    #[test]
    fn a_panicking_task_does_not_hang_the_round() {
        let mut pool = Pool::new(2, false);
        pool.run(&Boom, 4);
        let after = Count(vec![AtomicU32::new(0)]);
        pool.run(&after, 1);
        assert_eq!(after.0[0].load(Ordering::Relaxed), 1);
    }
}
