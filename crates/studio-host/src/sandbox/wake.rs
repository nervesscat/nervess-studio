//! Waiting for a shared counter to change, across processes: a futex on Linux (no
//! `FUTEX_PRIVATE_FLAG`, so it works on a shared mapping), short sleeps elsewhere.
//!
//! The studio's audio thread waits here for the plugin to finish a block: that is the one wait
//! out-of-process hosting cannot avoid, and it is bounded by a deadline (see `remote`). Waking
//! is a single syscall that never blocks.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

/// Waits until `word` is no longer `old`, `deadline` passes or `stop` is set (whoever sets it
/// then calls [`wake`] on `word`). Returns the value it saw last.
pub fn wait_while(word: &AtomicU32, old: u32, deadline: Instant, stop: &AtomicBool) -> u32 {
    // A short spin catches plugins that finish within microseconds without a syscall.
    for _ in 0..64 {
        let v = word.load(Ordering::Acquire);
        if v != old {
            return v;
        }
        std::hint::spin_loop();
    }
    loop {
        let v = word.load(Ordering::Acquire);
        if v != old {
            return v;
        }
        let now = Instant::now();
        if now >= deadline || stop.load(Ordering::Acquire) {
            return v;
        }
        sleep_while(word, old, deadline - now);
    }
}

/// Wakes every waiter on `word` (call it after changing it).
pub fn wake(word: &AtomicU32) {
    #[cfg(target_os = "linux")]
    unsafe {
        libc::syscall(
            libc::SYS_futex,
            word as *const AtomicU32,
            libc::FUTEX_WAKE,
            i32::MAX,
        );
    }
    #[cfg(not(target_os = "linux"))]
    let _ = word;
}

#[cfg(target_os = "linux")]
fn sleep_while(word: &AtomicU32, old: u32, timeout: Duration) {
    let ts = libc::timespec {
        tv_sec: timeout.as_secs() as libc::time_t,
        tv_nsec: timeout.subsec_nanos() as libc::c_long,
    };
    unsafe {
        libc::syscall(
            libc::SYS_futex,
            word as *const AtomicU32,
            libc::FUTEX_WAIT,
            old,
            &ts as *const libc::timespec,
        );
    }
}

#[cfg(not(target_os = "linux"))]
fn sleep_while(_word: &AtomicU32, _old: u32, timeout: Duration) {
    std::thread::sleep(timeout.min(Duration::from_micros(50)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn wakes_on_change_and_times_out() {
        let w = Arc::new(AtomicU32::new(0));
        let no = AtomicBool::new(false);
        let t0 = Instant::now();
        assert_eq!(wait_while(&w, 0, t0 + Duration::from_millis(20), &no), 0);
        assert!(t0.elapsed() >= Duration::from_millis(20));

        let w2 = w.clone();
        let h = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(10));
            w2.store(5, Ordering::Release);
            wake(&w2);
        });
        let t0 = Instant::now();
        assert_eq!(wait_while(&w, 0, t0 + Duration::from_secs(5), &no), 5);
        let yes = AtomicBool::new(true);
        let t0 = Instant::now();
        wait_while(&w, 5, t0 + Duration::from_secs(5), &yes);
        assert!(t0.elapsed() < Duration::from_secs(2), "stop ends the wait");
        assert!(t0.elapsed() < Duration::from_secs(2));
        h.join().unwrap();
    }
}
