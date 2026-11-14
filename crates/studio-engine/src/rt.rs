//! Realtime priority for the audio thread, and what the system allows (`nervess doctor`).
//!
//! A DAW's audio callback has to run on time every few milliseconds, whatever else the laptop
//! is doing. On Linux that means the scheduler's `SCHED_FIFO` class. There are two ways in:
//!
//! - directly (`sched_setscheduler`), when the user may: root, `CAP_SYS_NICE`, or an
//!   `RLIMIT_RTPRIO` above 0 (Arch's `realtime-privileges` package and the `realtime` group,
//!   or `@audio - rtprio 95` in `/etc/security/limits.conf`);
//! - through RealtimeKit (rtkit, the D-Bus service PipeWire and PulseAudio use), which grants a
//!   modest priority to any desktop user's thread. Asked through `busctl`, so the studio links
//!   no D-Bus library.
//!
//! The promotion is never done on the audio thread itself (it may block on D-Bus): the callback
//! publishes its thread id once ([`ThreadSlot`]) and the thread that owns the stream promotes it
//! from outside. A thread that is already realtime (JACK's and PipeWire's are) is left alone.
//! `NERVESS_NO_REALTIME=1` turns the promotion off.

use serde::Serialize;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The priority asked for when the user may set it directly (JACK's default is 70-80; staying
/// a little below keeps the sound server's own threads ahead).
pub const DIRECT_PRIORITY: i32 = 70;
/// The priority asked of rtkit when it does not say its maximum (its default maximum is 20).
pub const RTKIT_PRIORITY: i32 = 10;
/// rtkit only serves threads whose process has a CPU time limit for realtime threads: a thread
/// that spins this long without sleeping is stopped (`SIGXCPU`) instead of freezing the machine.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
const RTTIME_USEC: u64 = 200_000;

/// How the audio thread is scheduled.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RealtimeStatus {
    /// It runs in a realtime class (FIFO or round-robin).
    pub realtime: bool,
    /// `fifo`, `rr`, `other`, `batch`, `idle`, or `unknown` (not measured, or not Linux).
    pub policy: &'static str,
    /// The realtime priority (1-99), 0 for the normal classes.
    pub priority: i32,
    /// How it got there: `already` (the sound server's thread), `direct`, `rtkit`, `off`
    /// (`NERVESS_NO_REALTIME`), `none` (it could not), `unknown` (no callback seen yet).
    pub via: &'static str,
    /// Why it is not realtime, when it tried.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The render workers' own results, by worker, when the engine has realtime workers (see
    /// [`worker_statuses`]); empty otherwise.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub workers: Vec<RealtimeStatus>,
}

impl RealtimeStatus {
    pub fn unknown() -> Self {
        Self {
            realtime: false,
            policy: "unknown",
            priority: 0,
            via: "unknown",
            error: None,
            workers: Vec::new(),
        }
    }

    /// One line for logs and `nervess doctor`.
    pub fn describe(&self) -> String {
        match (self.realtime, self.via) {
            (true, "already") => format!(
                "realtime ({} {}, set by the sound server)",
                self.policy, self.priority
            ),
            (true, via) => format!("realtime ({} {}, via {via})", self.policy, self.priority),
            (false, "off") => "normal priority (NERVESS_NO_REALTIME is set)".into(),
            (false, "unknown") => "not measured (the output has not called back yet)".into(),
            (false, _) => format!(
                "normal priority{}",
                self.error
                    .as_deref()
                    .map(|e| format!(": {e}"))
                    .unwrap_or_default()
            ),
        }
    }
}

/// Where the audio callback leaves its thread id (once) for [`promote_when_ready`].
#[derive(Debug, Default)]
pub struct ThreadSlot(AtomicI32);

impl ThreadSlot {
    pub fn new() -> Self {
        Self::default()
    }

    /// Called from the audio callback: records the calling thread the first time. One syscall
    /// on Linux and an atomic; no allocation, no lock.
    #[inline]
    pub fn publish(&self) {
        if self.0.load(Ordering::Relaxed) == 0 {
            self.0.store(current_tid(), Ordering::Release);
        }
    }

    /// The audio thread's id, once it has called back.
    pub fn get(&self) -> Option<i32> {
        match self.0.load(Ordering::Acquire) {
            0 => None,
            t => Some(t),
        }
    }
}

/// Waits (up to `wait`) for the callback to publish its thread, then makes it realtime if it
/// is not already. Call it from the thread that owns the stream, never the audio thread.
pub fn promote_when_ready(slot: &ThreadSlot, sample_rate: u32, wait: Duration) -> RealtimeStatus {
    let start = Instant::now();
    let tid = loop {
        if let Some(t) = slot.get() {
            break t;
        }
        if start.elapsed() >= wait {
            return RealtimeStatus::unknown();
        }
        std::thread::sleep(Duration::from_millis(2));
    };
    promote(tid, sample_rate)
}

/// Makes the calling thread, a worker the audio thread waits for, realtime one priority below
/// the audio thread. For the thread's own start, not the audio path (it may wait on rtkit).
pub fn promote_worker() -> RealtimeStatus {
    promote_at(current_tid(), -1)
}

/// What each render worker of the engine's realtime pool got, by worker number. Set on the
/// control side when the pool starts and by each worker as it promotes itself: a worker's
/// result is kept, not thrown away, so a worker that could not get realtime priority is shown.
static WORKERS: Mutex<Vec<RealtimeStatus>> = Mutex::new(Vec::new());

/// The results of the render workers of the latest realtime pool (empty when it has none). A
/// worker that has not promoted itself yet reads as [`RealtimeStatus::unknown`].
pub fn worker_statuses() -> Vec<RealtimeStatus> {
    WORKERS.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Starts a new report of `n` workers, all unknown until each records its result.
pub(crate) fn start_worker_report(n: usize) {
    *WORKERS.lock().unwrap_or_else(|e| e.into_inner()) = vec![RealtimeStatus::unknown(); n];
}

/// Records worker `w`'s result in the report started by [`start_worker_report`].
pub(crate) fn record_worker(w: usize, status: RealtimeStatus) {
    let mut v = WORKERS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(slot) = v.get_mut(w) {
        *slot = status;
    }
}

/// Makes thread `tid` (of this process) realtime: directly when allowed, else through rtkit.
pub fn promote(tid: i32, _sample_rate: u32) -> RealtimeStatus {
    promote_at(tid, 0)
}

/// [`promote`], `below` priorities lower than the audio thread's (0 or negative).
fn promote_at(tid: i32, below: i32) -> RealtimeStatus {
    let (policy, priority) = thread_policy(tid);
    if is_realtime(policy) {
        return status(policy, priority, "already", None);
    }
    if std::env::var_os("NERVESS_NO_REALTIME").is_some_and(|v| !v.is_empty() && v != "0") {
        return status(policy, priority, "off", None);
    }
    let direct = set_fifo(tid, (direct_priority(rtprio_limit()) + below).max(1));
    let direct_err = match direct {
        Ok(()) => {
            let (p, prio) = thread_policy(tid);
            return status(p, prio, "direct", None);
        }
        Err(e) => e,
    };
    match rtkit_promote(tid, below) {
        Ok(()) => {
            let (p, prio) = thread_policy(tid);
            if is_realtime(p) {
                return status(p, prio, "rtkit", None);
            }
            status(
                p,
                prio,
                "none",
                Some("rtkit answered but the thread is not realtime".into()),
            )
        }
        Err(rtkit_err) => status(
            policy,
            priority,
            "none",
            Some(format!("{direct_err}; rtkit: {rtkit_err}")),
        ),
    }
}

fn status(
    policy: &'static str,
    priority: i32,
    via: &'static str,
    error: Option<String>,
) -> RealtimeStatus {
    RealtimeStatus {
        realtime: is_realtime(policy),
        policy,
        priority,
        via,
        error,
        workers: Vec::new(),
    }
}

fn is_realtime(policy: &str) -> bool {
    matches!(policy, "fifo" | "rr" | "time_critical")
}

/// The priority to ask for directly under an `RLIMIT_RTPRIO` of `limit` (`None`: unlimited).
fn direct_priority(limit: Option<u64>) -> i32 {
    match limit {
        None => DIRECT_PRIORITY,
        Some(l) => (l.min(DIRECT_PRIORITY as u64) as i32).max(1),
    }
}

/// What this system allows a non-root user, for `nervess doctor`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SystemCheck {
    /// `RLIMIT_RTPRIO` (the highest realtime priority settable without help); `None` when
    /// unlimited. 0 means only rtkit can help.
    pub rtprio_limit: Option<u64>,
    /// `RLIMIT_MEMLOCK` in bytes (`None` when unlimited): JACK clients like it large.
    pub memlock_limit: Option<u64>,
    /// The process runs as root (anything goes; not how a studio should normally run).
    pub root: bool,
    /// RealtimeKit's D-Bus service is installed.
    pub rtkit: bool,
    /// `busctl`, which the studio asks rtkit through, is on the PATH.
    pub busctl: bool,
    /// The user's groups that usually carry realtime limits (`realtime`, `audio`, `pipewire`).
    pub groups: Vec<String>,
    /// Realtime is possible: by the limit, as root, or through rtkit.
    pub possible: bool,
    /// What to do when it is not, for this distribution's usual setup.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub advice: Option<String>,
}

pub fn system_check() -> SystemCheck {
    let rtprio_limit = rtprio_limit();
    let root = is_root();
    let rtkit = rtkit_installed();
    let busctl = on_path("busctl");
    let groups = realtime_groups();
    // Off Linux the platform's audio API or the promotion above does it: no Linux advice.
    let possible =
        !cfg!(target_os = "linux") || root || rtprio_limit != Some(0) || (rtkit && busctl);
    let advice = (!possible).then(|| {
        if !rtkit {
            "install rtkit (Arch: pacman -S rtkit), or install realtime-privileges and add \
             yourself to the realtime group (usermod -aG realtime $USER), then log in again"
                .to_string()
        } else {
            "busctl (systemd) is needed to ask rtkit; or install realtime-privileges and add \
             yourself to the realtime group, then log in again"
                .to_string()
        }
    });
    SystemCheck {
        rtprio_limit,
        memlock_limit: memlock_limit(),
        root,
        rtkit,
        busctl,
        groups,
        possible,
        advice,
    }
}

fn on_path(name: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(name).is_file()))
}

fn rtkit_installed() -> bool {
    [
        "/usr/share/dbus-1/system-services/org.freedesktop.RealtimeKit1.service",
        "/usr/local/share/dbus-1/system-services/org.freedesktop.RealtimeKit1.service",
    ]
    .iter()
    .any(|p| std::path::Path::new(p).exists())
}

/// rtkit's `MaxRealtimePriority`, from `busctl get-property` output such as `i 20`.
fn parse_busctl_int(out: &str) -> Option<i64> {
    let mut parts = out.split_whitespace();
    match parts.next()? {
        "i" | "x" | "u" | "t" => parts.next()?.parse().ok(),
        _ => None,
    }
}

const RTKIT: [&str; 3] = [
    "org.freedesktop.RealtimeKit1",
    "/org/freedesktop/RealtimeKit1",
    "org.freedesktop.RealtimeKit1",
];

fn busctl(args: &[&str]) -> Result<String, String> {
    let out = std::process::Command::new("busctl")
        .arg("--system")
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("busctl: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

fn rtkit_promote(tid: i32, below: i32) -> Result<(), String> {
    if !rtkit_installed() {
        return Err("not installed".into());
    }
    let max = busctl(&[
        "get-property",
        RTKIT[0],
        RTKIT[1],
        RTKIT[2],
        "MaxRealtimePriority",
    ])
    .ok()
    .and_then(|o| parse_busctl_int(&o))
    .unwrap_or(RTKIT_PRIORITY as i64);
    let prio = (max as i32 + below).clamp(1, DIRECT_PRIORITY);
    limit_rttime()?;
    let pid = std::process::id().to_string();
    busctl(&[
        "call",
        RTKIT[0],
        RTKIT[1],
        RTKIT[2],
        "MakeThreadRealtimeWithPID",
        "ttu",
        &pid,
        &tid.to_string(),
        &prio.to_string(),
    ])
    .map(|_| ())
}

#[cfg(target_os = "linux")]
mod sys {
    pub fn current_tid() -> i32 {
        // SAFETY: gettid has no preconditions.
        unsafe { libc::gettid() }
    }

    pub fn thread_policy(tid: i32) -> (&'static str, i32) {
        // SAFETY: plain syscalls on a thread id; failures are reported as -1.
        let policy = unsafe { libc::sched_getscheduler(tid) };
        let mut param = libc::sched_param { sched_priority: 0 };
        let prio = if unsafe { libc::sched_getparam(tid, &mut param) } == 0 {
            param.sched_priority
        } else {
            0
        };
        let name = match policy & !libc::SCHED_RESET_ON_FORK {
            libc::SCHED_FIFO => "fifo",
            libc::SCHED_RR => "rr",
            libc::SCHED_OTHER => "other",
            libc::SCHED_BATCH => "batch",
            libc::SCHED_IDLE => "idle",
            _ => "unknown",
        };
        (name, prio)
    }

    pub fn set_fifo(tid: i32, priority: i32) -> Result<(), String> {
        let param = libc::sched_param {
            sched_priority: priority,
        };
        // SCHED_RESET_ON_FORK: anything the audio thread spawns (it should not) is not realtime.
        // SAFETY: a syscall on a thread id of this process with a valid param.
        let r = unsafe {
            libc::sched_setscheduler(tid, libc::SCHED_FIFO | libc::SCHED_RESET_ON_FORK, &param)
        };
        if r == 0 {
            Ok(())
        } else {
            Err(format!(
                "SCHED_FIFO {priority} not allowed ({})",
                std::io::Error::last_os_error()
            ))
        }
    }

    fn limit(resource: libc::__rlimit_resource_t) -> Option<u64> {
        let mut l = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        // SAFETY: getrlimit writes into the struct it is given.
        if unsafe { libc::getrlimit(resource, &mut l) } != 0 || l.rlim_cur == libc::RLIM_INFINITY {
            return None;
        }
        Some(l.rlim_cur)
    }

    pub fn rtprio_limit() -> Option<u64> {
        limit(libc::RLIMIT_RTPRIO)
    }

    pub fn memlock_limit() -> Option<u64> {
        limit(libc::RLIMIT_MEMLOCK)
    }

    /// rtkit refuses a process without an `RLIMIT_RTTIME`; sets one when there is none.
    pub fn limit_rttime() -> Result<(), String> {
        let mut l = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        // SAFETY: get/setrlimit on structs we own.
        unsafe {
            if libc::getrlimit(libc::RLIMIT_RTTIME, &mut l) != 0 {
                return Err("cannot read RLIMIT_RTTIME".into());
            }
            if l.rlim_max != libc::RLIM_INFINITY && l.rlim_max <= super::RTTIME_USEC {
                return Ok(());
            }
            let want = libc::rlimit {
                rlim_cur: super::RTTIME_USEC,
                rlim_max: super::RTTIME_USEC,
            };
            if libc::setrlimit(libc::RLIMIT_RTTIME, &want) != 0 {
                return Err(format!(
                    "cannot set RLIMIT_RTTIME ({})",
                    std::io::Error::last_os_error()
                ));
            }
        }
        Ok(())
    }

    pub fn is_root() -> bool {
        // SAFETY: geteuid has no preconditions.
        unsafe { libc::geteuid() == 0 }
    }

    pub fn realtime_groups() -> Vec<String> {
        // The names of this process's groups, from /etc/group (no NSS lookups needed for the
        // local groups that carry realtime limits).
        let mut ids = vec![0 as libc::gid_t; 256];
        // SAFETY: getgroups fills at most `ids.len()` entries.
        let n = unsafe { libc::getgroups(ids.len() as i32, ids.as_mut_ptr()) };
        let ids: Vec<u32> = if n > 0 {
            ids[..n as usize].to_vec()
        } else {
            Vec::new()
        };
        let groups = std::fs::read_to_string("/etc/group").unwrap_or_default();
        super::groups_named(&groups, &ids)
    }
}

/// Windows: the audio thread is raised to `THREAD_PRIORITY_TIME_CRITICAL` in its own process.
/// WASAPI's callback thread is not registered with MMCSS, so nothing else does it.
#[cfg(windows)]
mod sys {
    type Handle = *mut std::ffi::c_void;
    const THREAD_SET_INFORMATION: u32 = 0x0020;
    const THREAD_QUERY_INFORMATION: u32 = 0x0040;
    const THREAD_PRIORITY_HIGHEST: i32 = 2;
    const THREAD_PRIORITY_TIME_CRITICAL: i32 = 15;
    const THREAD_PRIORITY_ERROR_RETURN: i32 = 0x7FFF_FFFF;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentThreadId() -> u32;
        fn OpenThread(access: u32, inherit: i32, tid: u32) -> Handle;
        fn GetThreadPriority(thread: Handle) -> i32;
        fn SetThreadPriority(thread: Handle, priority: i32) -> i32;
        fn CloseHandle(handle: Handle) -> i32;
    }

    /// Runs `f` on an open handle to thread `tid`, closed afterwards.
    fn with_thread<T>(tid: i32, access: u32, f: impl FnOnce(Handle) -> T) -> Option<T> {
        // SAFETY: plain Win32 calls; the handle is checked for null and closed here.
        unsafe {
            let h = OpenThread(access, 0, tid as u32);
            if h.is_null() {
                return None;
            }
            let out = f(h);
            CloseHandle(h);
            Some(out)
        }
    }

    pub fn current_tid() -> i32 {
        // SAFETY: GetCurrentThreadId has no preconditions.
        unsafe { GetCurrentThreadId() as i32 }
    }

    /// `time_critical` at 15, else `other` with its Win32 level.
    pub fn thread_policy(tid: i32) -> (&'static str, i32) {
        // SAFETY: GetThreadPriority on a handle opened by `with_thread`.
        match with_thread(tid, THREAD_QUERY_INFORMATION, |h| unsafe {
            GetThreadPriority(h)
        }) {
            Some(THREAD_PRIORITY_ERROR_RETURN) | None => ("unknown", 0),
            Some(p) if p == THREAD_PRIORITY_TIME_CRITICAL => ("time_critical", p),
            Some(p) => ("other", p),
        }
    }

    /// The audio thread (`priority` at or above [`super::DIRECT_PRIORITY`]) goes time-critical;
    /// anything asked below that goes to highest.
    pub fn set_fifo(tid: i32, priority: i32) -> Result<(), String> {
        let level = if priority >= super::DIRECT_PRIORITY {
            THREAD_PRIORITY_TIME_CRITICAL
        } else {
            THREAD_PRIORITY_HIGHEST
        };
        let ok = with_thread(tid, THREAD_SET_INFORMATION, |h| {
            // SAFETY: a valid handle from OpenThread with THREAD_SET_INFORMATION.
            unsafe { SetThreadPriority(h, level) != 0 }
        });
        match ok {
            Some(true) => Ok(()),
            Some(false) => Err("SetThreadPriority refused".into()),
            None => Err("OpenThread refused".into()),
        }
    }

    pub fn rtprio_limit() -> Option<u64> {
        None
    }
    pub fn memlock_limit() -> Option<u64> {
        None
    }
    pub fn limit_rttime() -> Result<(), String> {
        Err("not Linux".into())
    }
    pub fn is_root() -> bool {
        false
    }
    pub fn realtime_groups() -> Vec<String> {
        Vec::new()
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
mod sys {
    pub fn current_tid() -> i32 {
        1
    }
    pub fn thread_policy(_: i32) -> (&'static str, i32) {
        ("unknown", 0)
    }
    pub fn set_fifo(_: i32, _: i32) -> Result<(), String> {
        Err("realtime promotion is only done on Linux (the platform's audio API sets it)".into())
    }
    pub fn rtprio_limit() -> Option<u64> {
        None
    }
    pub fn memlock_limit() -> Option<u64> {
        None
    }
    pub fn limit_rttime() -> Result<(), String> {
        Err("not Linux".into())
    }
    pub fn is_root() -> bool {
        false
    }
    pub fn realtime_groups() -> Vec<String> {
        Vec::new()
    }
}

use sys::*;

/// The groups among `ids` that usually carry realtime limits, by name from `/etc/group` text.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn groups_named(etc_group: &str, ids: &[u32]) -> Vec<String> {
    etc_group
        .lines()
        .filter_map(|l| {
            let mut f = l.split(':');
            let name = f.next()?;
            let gid: u32 = f.nth(1)?.parse().ok()?;
            (ids.contains(&gid) && matches!(name, "realtime" | "audio" | "pipewire" | "jackuser"))
                .then(|| name.to_string())
        })
        .collect()
}

/// The calling thread's scheduling, for tests and the doctor.
pub fn current_thread() -> RealtimeStatus {
    let (policy, priority) = thread_policy(current_tid());
    status(
        policy,
        priority,
        if is_realtime(policy) {
            "already"
        } else {
            "none"
        },
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn a_normal_thread_reads_as_normal() {
        let s = std::thread::spawn(current_thread).join().unwrap();
        if cfg!(target_os = "linux") {
            assert_eq!(s.policy, "other");
            assert!(!s.realtime);
            assert_eq!(s.priority, 0);
        }
    }

    #[test]
    fn a_worker_runs_just_below_the_audio_thread() {
        let worker = std::thread::spawn(|| (promote_worker(), current_thread()))
            .join()
            .unwrap();
        let (status, seen) = worker;
        if cfg!(target_os = "linux") && status.realtime {
            assert_eq!(seen.policy, "fifo");
            assert!(seen.priority >= 1 && seen.priority < DIRECT_PRIORITY.max(2));
        } else {
            assert!(!seen.realtime || status.via == "already");
        }
    }

    #[cfg(windows)]
    #[test]
    fn the_audio_thread_goes_time_critical_once() {
        let (first, second) = std::thread::spawn(|| {
            let first = promote(current_tid(), 48_000);
            (first, promote(current_tid(), 48_000))
        })
        .join()
        .unwrap();
        assert!(first.realtime, "{first:?}");
        assert_eq!((first.policy, first.via), ("time_critical", "direct"));
        assert_eq!((second.policy, second.via), ("time_critical", "already"));
    }

    #[test]
    fn the_slot_keeps_the_first_thread() {
        let slot = Arc::new(ThreadSlot::new());
        assert_eq!(slot.get(), None);
        let s = slot.clone();
        let first = std::thread::spawn(move || {
            s.publish();
            current_tid()
        })
        .join()
        .unwrap();
        slot.publish(); // a later callback on another thread does not move it
        assert_eq!(slot.get(), Some(first));
    }

    #[test]
    fn no_callback_means_unknown_not_a_hang() {
        let slot = ThreadSlot::new();
        let t = Instant::now();
        let s = promote_when_ready(&slot, 48_000, Duration::from_millis(20));
        assert_eq!(s, RealtimeStatus::unknown());
        assert!(t.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn promoting_a_thread_says_what_happened() {
        // Like an audio callback: a thread that publishes itself and keeps running.
        let slot = Arc::new(ThreadSlot::new());
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let (seen_tx, seen_rx) = std::sync::mpsc::channel();
        let s = slot.clone();
        let worker = std::thread::spawn(move || {
            s.publish();
            let _ = done_rx.recv();
            seen_tx.send(current_thread()).unwrap();
        });
        let status = promote_when_ready(&slot, 48_000, Duration::from_secs(2));
        drop(done_tx);
        let seen = seen_rx.recv().unwrap();
        worker.join().unwrap();
        if cfg!(target_os = "linux") {
            // Root or a realtime limit (CI containers) promotes; elsewhere it explains why not.
            assert_eq!(seen.realtime, status.realtime, "{status:?}");
            if status.realtime {
                assert!(matches!(status.via, "direct" | "rtkit"));
                assert!(status.priority >= 1);
            } else {
                assert_eq!(status.via, "none");
                assert!(status.error.is_some());
            }
        }
        assert!(!status.describe().is_empty());
    }

    #[test]
    fn direct_priority_respects_the_limit() {
        assert_eq!(direct_priority(None), DIRECT_PRIORITY);
        assert_eq!(direct_priority(Some(95)), DIRECT_PRIORITY);
        assert_eq!(direct_priority(Some(40)), 40);
        assert_eq!(direct_priority(Some(0)), 1);
    }

    #[test]
    fn busctl_integers_parse() {
        assert_eq!(parse_busctl_int("i 20\n"), Some(20));
        assert_eq!(parse_busctl_int("x 200000"), Some(200000));
        assert_eq!(parse_busctl_int("s \"x\""), None);
        assert_eq!(parse_busctl_int(""), None);
    }

    #[test]
    fn realtime_groups_by_name() {
        let etc = "root:x:0:\naudio:x:995:me\nrealtime:x:964:me\nwheel:x:998:me\nbad line\n";
        assert_eq!(
            groups_named(etc, &[995, 998, 964]),
            vec!["audio", "realtime"]
        );
        assert!(groups_named(etc, &[0]).is_empty());
    }

    #[test]
    fn the_system_check_explains_itself() {
        let c = system_check();
        assert_eq!(c.possible, c.advice.is_none());
        let v = serde_json::to_value(&c).unwrap();
        assert!(v.get("rtprio_limit").is_some());
    }

    #[test]
    fn statuses_describe_themselves() {
        let s = status("fifo", 70, "direct", None);
        assert!(s.realtime);
        assert_eq!(s.describe(), "realtime (fifo 70, via direct)");
        let s = status("other", 0, "none", Some("no".into()));
        assert_eq!(s.describe(), "normal priority: no");
        assert!(status("fifo", 88, "already", None)
            .describe()
            .contains("sound server"));
    }
}
