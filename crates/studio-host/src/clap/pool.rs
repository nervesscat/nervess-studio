//! The host side of `clap.thread-pool`: a plugin's `request_exec(n)` from inside `process` runs
//! its `exec(0..n)` tasks on a few shared worker threads, with the audio thread taking tasks
//! too, and returns once all are done.
//!
//! Real-time safe: no allocation and no locks after the workers start. One job runs at a time
//! over the whole process; a request made while another plugin's job runs (or with no workers)
//! is executed on the calling thread instead, which the spec allows and is never slower than
//! the plugin rendering serially. Workers sleep in `park` and are woken with `unpark`.
//!
//! Claims are made on one atomic word holding the job's generation, the next task and the task
//! count, so a worker that wakes late can never take a task of a job other than the one it read.

use super::host::mark_audio_thread;
use clap_sys::plugin::clap_plugin;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::OnceLock;
use std::thread::Thread;

/// Most worker threads (the audio thread works too).
const MAX_WORKERS: usize = 4;
/// Most tasks in one job (the claim word holds 16 bits each of next and count).
const MAX_TASKS: u32 = u16::MAX as u32;

pub(crate) type Exec = unsafe extern "C" fn(*const clap_plugin, u32);

struct Pool {
    workers: Vec<Thread>,
    /// A job is running.
    busy: AtomicBool,
    /// `generation << 32 | next << 16 | count`.
    claim: AtomicU64,
    done: AtomicU32,
    plugin: AtomicPtr<clap_plugin>,
    exec: AtomicUsize,
}

static POOL: OnceLock<Pool> = OnceLock::new();
/// Tasks run through the pool (on workers or the audio thread) since start, for diagnostics.
static TASKS: AtomicU64 = AtomicU64::new(0);
/// Tasks of those that a worker thread ran.
static ON_WORKERS: AtomicU64 = AtomicU64::new(0);

fn pack(generation: u64, next: u32, count: u32) -> u64 {
    generation << 32 | (next as u64) << 16 | count as u64
}

fn unpack(w: u64) -> (u64, u32, u32) {
    (w >> 32, (w >> 16) as u32 & 0xFFFF, w as u32 & 0xFFFF)
}

/// Starts the workers if they are not running. Main thread (allocates and spawns).
pub(crate) fn start() {
    POOL.get_or_init(|| {
        let n = std::thread::available_parallelism()
            .map_or(1, |n| n.get())
            .saturating_sub(1)
            .min(MAX_WORKERS);
        let workers = (0..n)
            .filter_map(|i| {
                std::thread::Builder::new()
                    .name(format!("clap-pool-{i}"))
                    .spawn(worker)
                    .ok()
                    .map(|h| h.thread().clone())
            })
            .collect();
        Pool {
            workers,
            busy: AtomicBool::new(false),
            claim: AtomicU64::new(0),
            done: AtomicU32::new(0),
            plugin: AtomicPtr::new(std::ptr::null_mut()),
            exec: AtomicUsize::new(0),
        }
    });
}

/// Worker threads running (0 before [`start`] or on a single core).
pub fn workers() -> usize {
    POOL.get().map_or(0, |p| p.workers.len())
}

/// Tasks run through the thread pool so far, and how many of those ran on a worker.
pub fn tasks_run() -> (u64, u64) {
    (
        TASKS.load(Ordering::Relaxed),
        ON_WORKERS.load(Ordering::Relaxed),
    )
}

/// Takes and runs tasks of generation `generation` until none are left. Returns how many ran.
fn work(pool: &Pool, generation: u64) -> u64 {
    let mut ran = 0;
    let mut w = pool.claim.load(Ordering::Acquire);
    loop {
        let (g, next, count) = unpack(w);
        if g != generation || next >= count {
            return ran;
        }
        match pool.claim.compare_exchange_weak(
            w,
            pack(g, next + 1, count),
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            Ok(_) => {
                // The job cannot change before this task is counted done.
                let plugin = pool.plugin.load(Ordering::Acquire);
                let exec = pool.exec.load(Ordering::Acquire);
                // SAFETY: `exec` was stored from a non-null `Exec` for this generation, and the
                // plugin is inside its `process` call until every task is done.
                unsafe {
                    let exec: Exec = std::mem::transmute::<usize, Exec>(exec);
                    exec(plugin, next);
                }
                pool.done.fetch_add(1, Ordering::AcqRel);
                ran += 1;
                w = pool.claim.load(Ordering::Acquire);
            }
            Err(now) => w = now,
        }
    }
}

fn worker() {
    mark_audio_thread();
    let pool = loop {
        // The pool is set right after the workers spawn.
        if let Some(p) = POOL.get() {
            break p;
        }
        std::thread::park_timeout(std::time::Duration::from_millis(1));
    };
    let mut seen = 0;
    loop {
        std::thread::park();
        let (g, _, _) = unpack(pool.claim.load(Ordering::Acquire));
        if g != seen {
            seen = g;
            let n = work(pool, g);
            ON_WORKERS.fetch_add(n, Ordering::Relaxed);
        }
    }
}

/// Runs `exec(plugin, 0..count)` and returns when all tasks are done. Audio thread, from
/// inside the plugin's `process`.
///
/// # Safety
/// `plugin` is the plugin calling, inside its `process`, and `exec` its thread-pool `exec`.
pub(crate) unsafe fn run(plugin: *const clap_plugin, exec: Exec, count: u32) {
    let serial = || {
        for t in 0..count {
            exec(plugin, t);
        }
        TASKS.fetch_add(count as u64, Ordering::Relaxed);
    };
    let Some(pool) = POOL.get() else {
        return serial();
    };
    if pool.workers.is_empty()
        || count < 2
        || count > MAX_TASKS
        || pool
            .busy
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
    {
        return serial();
    }
    pool.plugin.store(plugin.cast_mut(), Ordering::Release);
    pool.exec.store(exec as usize, Ordering::Release);
    pool.done.store(0, Ordering::Release);
    let (g, _, _) = unpack(pool.claim.load(Ordering::Acquire));
    // Generations wrap within 32 bits; 0 is never used so a fresh worker always differs.
    let generation = (g + 1) & 0xFFFF_FFFF;
    let generation = generation.max(1);
    pool.claim
        .store(pack(generation, 0, count), Ordering::Release);
    for t in pool.workers.iter().take(count as usize - 1) {
        t.unpark();
    }
    work(pool, generation);
    while pool.done.load(Ordering::Acquire) < count {
        std::hint::spin_loop();
    }
    TASKS.fetch_add(count as u64, Ordering::Relaxed);
    pool.busy.store(false, Ordering::Release);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU32;

    static HITS: [AtomicU32; 64] = [const { AtomicU32::new(0) }; 64];

    unsafe extern "C" fn count_task(_: *const clap_plugin, t: u32) {
        HITS[t as usize].fetch_add(1, Ordering::Relaxed);
        // Long enough that workers get a share.
        let mut x = 0u64;
        for i in 0..20_000u64 {
            x = x.wrapping_add(std::hint::black_box(i));
        }
        std::hint::black_box(x);
    }

    #[test]
    fn every_task_runs_exactly_once_per_request() {
        start();
        for _ in 0..200 {
            unsafe { run(std::ptr::null(), count_task, 64) };
        }
        unsafe { run(std::ptr::null(), count_task, 1) };
        for (i, h) in HITS.iter().enumerate() {
            let want = if i == 0 { 201 } else { 200 };
            assert_eq!(h.load(Ordering::Relaxed), want, "task {i}");
        }
        assert!(tasks_run().0 >= 200 * 64 + 1);
        if workers() > 0 {
            assert!(tasks_run().1 > 0, "workers took some tasks");
        }
    }
}
