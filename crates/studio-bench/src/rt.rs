//! A real-time-safety detector for tests: runs a closure on a fresh "audio" thread and reports
//! every heap allocation and every system call it made.
//!
//! - Allocations are counted by [`CountingAlloc`], which a test binary installs as its
//!   `#[global_allocator]`. It only counts on a thread that armed it, so other tests and the
//!   engine's own control side do not show up.
//! - System calls (Linux on x86_64) are trapped with a seccomp filter installed on the guarded
//!   thread only: anything but a non-blocking futex wake (what `Thread::unpark` does to wake a
//!   render worker) raises `SIGSYS`, whose handler records the call and makes it fail with
//!   `ENOSYS` instead of running. A contended lock (`futex` wait), a sleep, file or socket I/O,
//!   `mmap` from a large allocation, a `sched_yield` spin: all show up. An uncontended lock does
//!   not enter the kernel and cannot be seen this way; the allocation count and code review
//!   cover that. Elsewhere only allocations are checked.
//!
//! The filter cannot be removed from a thread, so each [`guarded`] call runs on a new thread
//! that ends right after.
//!
//! ```ignore
//! #[global_allocator]
//! static A: studio_bench::rt::CountingAlloc = studio_bench::rt::CountingAlloc;
//!
//! let mut processor = /* set up off the audio thread */;
//! let (processor, report) = studio_bench::rt::guarded(processor, |p| p.process(&mut out, 2));
//! assert!(report.is_clean(), "{report}");
//! ```

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::fmt;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed};

/// Counts allocations, reallocations and frees made by armed threads; otherwise the system
/// allocator. Install it with `#[global_allocator]` in the test binary that uses [`guarded`].
pub struct CountingAlloc;

thread_local! {
    static ARMED: Cell<bool> = const { Cell::new(false) };
    static ALLOCS: Cell<usize> = const { Cell::new(0) };
    /// Where the first counted allocation of a guarded run came from.
    static FIRST: std::cell::RefCell<Option<std::backtrace::Backtrace>> =
        const { std::cell::RefCell::new(None) };
}

/// Whether some test binary installed [`CountingAlloc`]: set by its first allocation.
static INSTALLED: AtomicUsize = AtomicUsize::new(0);

#[inline]
fn note_alloc() {
    INSTALLED.store(1, Relaxed);
    if ARMED.try_with(|a| a.get()).unwrap_or(false) {
        let _ = ALLOCS.try_with(|n| n.set(n.get() + 1));
        // The first one: note where it came from. Disarmed meanwhile, as capturing allocates
        // (frames only; they are resolved to names later, off this thread).
        let first = FIRST.try_with(|f| f.try_borrow().map_or(false, |f| f.is_none()));
        if first.unwrap_or(false) {
            ARMED.with(|a| a.set(false));
            let bt = std::backtrace::Backtrace::force_capture();
            let _ = FIRST.try_with(|f| {
                if let Ok(mut f) = f.try_borrow_mut() {
                    *f = Some(bt);
                }
            });
            ARMED.with(|a| a.set(true));
        }
    }
}

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        note_alloc();
        System.alloc(l)
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        note_alloc();
        System.alloc_zeroed(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        note_alloc();
        System.dealloc(p, l)
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        note_alloc();
        System.realloc(p, l, n)
    }
}

/// Distinct system-call numbers a report keeps.
const MAX_SYSCALLS: usize = 32;

/// What a guarded closure did that an audio thread must not.
#[derive(Debug, Clone, Default)]
pub struct Report {
    /// Allocations, reallocations and frees.
    pub allocations: usize,
    /// (system-call number, times), in the order first seen.
    pub syscalls: Vec<(u32, u32)>,
    /// Whether system calls were watched at all (Linux on x86_64, and seccomp available).
    pub syscalls_watched: bool,
    /// The closure panicked (its message may be lost: writing it out is a system call).
    pub panicked: bool,
    /// Where the first allocation came from, if there was one.
    pub first_allocation: Option<std::sync::Arc<std::backtrace::Backtrace>>,
}

impl Report {
    pub fn is_clean(&self) -> bool {
        self.allocations == 0 && self.syscalls.is_empty() && !self.panicked
    }

    pub fn syscall_count(&self) -> u32 {
        self.syscalls.iter().map(|s| s.1).sum()
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} allocation(s)", self.allocations)?;
        if self.syscalls_watched {
            write!(f, ", {} system call(s)", self.syscall_count())?;
            for (nr, n) in &self.syscalls {
                write!(f, " {}x{n}", syscall_name(*nr))?;
            }
        } else {
            write!(f, " (system calls not watched here)")?;
        }
        if self.panicked {
            write!(f, ", panicked")?;
        }
        if let Some(bt) = &self.first_allocation {
            write!(f, "\nthe first allocation:\n{bt}")?;
        }
        Ok(())
    }
}

/// Runs `f(state)` on a new thread that counts its allocations and traps its system calls, and
/// gives `state` back with what was seen. Set everything up before (the closure is the audio
/// callback, nothing else); moving `state` in and out of the thread happens outside the guard.
pub fn guarded<S: Send + 'static>(
    state: S,
    f: impl FnOnce(&mut S) + Send + 'static,
) -> (S, Report) {
    assert!(
        INSTALLED.load(Relaxed) == 1 || {
            // The first allocation sets the flag: make one.
            drop(std::hint::black_box(Box::new(0u8)));
            INSTALLED.load(Relaxed) == 1
        },
        "install studio_bench::rt::CountingAlloc as the test binary's #[global_allocator]"
    );
    // Load the symbol tables here, where files can be read: a backtrace taken on the guarded
    // thread is resolved through the same cache, and must not be the one to fill it.
    static SYMBOLS: std::sync::Once = std::sync::Once::new();
    SYMBOLS.call_once(|| drop(std::backtrace::Backtrace::force_capture().to_string()));
    std::thread::Builder::new()
        .name("rt-guard".into())
        .spawn(move || {
            let mut state = state;
            // Before the filter: the first touch of a thread local may register its destructor.
            FIRST.with(|f| *f.borrow_mut() = None);
            let watched = sys::arm();
            let before = ALLOCS.with(|n| n.get());
            ARMED.with(|a| a.set(true));
            let panicked =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(&mut state))).is_err();
            ARMED.with(|a| a.set(false));
            let allocations = ALLOCS.with(|n| n.get()) - before;
            let syscalls = sys::disarm();
            let first_allocation = FIRST
                .with(|f| f.borrow_mut().take())
                .map(std::sync::Arc::new);
            (
                state,
                Report {
                    allocations,
                    syscalls,
                    syscalls_watched: watched,
                    panicked,
                    first_allocation,
                },
            )
        })
        .expect("spawn the guarded thread")
        .join()
        .expect("the guarded thread")
}

/// Per-thread trap records: the handler runs on the trapped thread and must not allocate, so it
/// writes into this fixed table (one guarded thread at a time keeps its own copy).
struct Seen {
    nr: [AtomicU32; MAX_SYSCALLS],
    n: [AtomicU32; MAX_SYSCALLS],
}

thread_local! {
    /// Whether this thread's traps count (cleared before it exits, whose calls are expected).
    static COUNTING: Cell<bool> = const { Cell::new(false) };
    static SEEN: Seen = const {
        Seen {
            nr: [const { AtomicU32::new(u32::MAX) }; MAX_SYSCALLS],
            n: [const { AtomicU32::new(0) }; MAX_SYSCALLS],
        }
    };
}

#[allow(dead_code)]
fn record(nr: u32) {
    let _ = SEEN.try_with(|s| {
        for i in 0..MAX_SYSCALLS {
            let cur = s.nr[i].load(Relaxed);
            if cur == nr || cur == u32::MAX {
                s.nr[i].store(nr, Relaxed);
                s.n[i].fetch_add(1, Relaxed);
                return;
            }
        }
    });
}

fn take_seen() -> Vec<(u32, u32)> {
    SEEN.with(|s| {
        (0..MAX_SYSCALLS)
            .filter(|&i| s.nr[i].load(Relaxed) != u32::MAX)
            .map(|i| (s.nr[i].load(Relaxed), s.n[i].load(Relaxed)))
            .collect()
    })
}

/// A readable name for the system calls an audio thread is most likely to make.
pub fn syscall_name(nr: u32) -> String {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        let name = match nr as libc::c_long {
            libc::SYS_read => "read",
            libc::SYS_write => "write",
            libc::SYS_openat => "openat",
            libc::SYS_close => "close",
            libc::SYS_mmap => "mmap",
            libc::SYS_munmap => "munmap",
            libc::SYS_mremap => "mremap",
            libc::SYS_madvise => "madvise",
            libc::SYS_brk => "brk",
            libc::SYS_futex => "futex(wait)",
            libc::SYS_nanosleep => "nanosleep",
            libc::SYS_clock_nanosleep => "clock_nanosleep",
            libc::SYS_sched_yield => "sched_yield",
            libc::SYS_clock_gettime => "clock_gettime",
            libc::SYS_getrandom => "getrandom",
            libc::SYS_ioctl => "ioctl",
            libc::SYS_poll => "poll",
            libc::SYS_ppoll => "ppoll",
            libc::SYS_epoll_wait => "epoll_wait",
            libc::SYS_sendto => "sendto",
            libc::SYS_recvfrom => "recvfrom",
            libc::SYS_rt_sigprocmask => "rt_sigprocmask",
            libc::SYS_clone => "clone",
            libc::SYS_clone3 => "clone3",
            libc::SYS_statx => "statx",
            libc::SYS_newfstatat => "newfstatat",
            _ => "",
        };
        if !name.is_empty() {
            return name.into();
        }
    }
    format!("syscall#{nr}")
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod sys {
    use super::*;
    use std::sync::Once;

    const SECCOMP_RET_ALLOW: u32 = 0x7fff_0000;
    const SECCOMP_RET_TRAP: u32 = 0x0003_0000;
    const AUDIT_ARCH_X86_64: u32 = 0xc000_003e;
    const FUTEX_CMD_MASK: u32 = !(128 | 256); // ~(FUTEX_PRIVATE_FLAG | FUTEX_CLOCK_REALTIME)
    const FUTEX_WAKE: u32 = 1;

    // seccomp_data: nr (u32) @0, arch (u32) @4, instruction_pointer (u64) @8, args[6] (u64) @16.
    const OFF_NR: u32 = 0;
    const OFF_ARCH: u32 = 4;
    const OFF_ARG1_LO: u32 = 16 + 8;

    fn stmt(code: u16, k: u32) -> libc::sock_filter {
        libc::sock_filter {
            code,
            jt: 0,
            jf: 0,
            k,
        }
    }
    fn jump(code: u16, k: u32, jt: u8, jf: u8) -> libc::sock_filter {
        libc::sock_filter { code, jt, jf, k }
    }

    const LD_W_ABS: u16 = (libc::BPF_LD | libc::BPF_W | libc::BPF_ABS) as u16;
    const JEQ_K: u16 = (libc::BPF_JMP | libc::BPF_JEQ | libc::BPF_K) as u16;
    const AND_K: u16 = (libc::BPF_ALU | libc::BPF_AND | libc::BPF_K) as u16;
    const RET_K: u16 = (libc::BPF_RET | libc::BPF_K) as u16;

    /// Calls the thread needs to unwind, exit and return from the trap handler; never counted.
    const ALWAYS: &[libc::c_long] = &[
        libc::SYS_rt_sigreturn,
        libc::SYS_exit,
        libc::SYS_exit_group,
        libc::SYS_munmap,
        libc::SYS_madvise,
        libc::SYS_rt_sigprocmask,
        libc::SYS_sigaltstack,
    ];

    fn filter() -> Vec<libc::sock_filter> {
        let mut f = vec![
            stmt(LD_W_ABS, OFF_ARCH),
            jump(JEQ_K, AUDIT_ARCH_X86_64, 1, 0),
            stmt(RET_K, SECCOMP_RET_ALLOW),
            stmt(LD_W_ABS, OFF_NR),
        ];
        // futex: allow a wake (unpark), trap waits.
        f.push(jump(JEQ_K, libc::SYS_futex as u32, 0, 5));
        f.push(stmt(LD_W_ABS, OFF_ARG1_LO));
        f.push(stmt(AND_K, FUTEX_CMD_MASK));
        f.push(jump(JEQ_K, FUTEX_WAKE, 0, 1));
        f.push(stmt(RET_K, SECCOMP_RET_ALLOW));
        // Any other futex op (a wait): straight to the trap.
        let trap_at = f.len() + 2 + 2 * ALWAYS.len();
        let skip = (trap_at - f.len() - 1) as u32;
        f.push(stmt((libc::BPF_JMP | libc::BPF_JA) as u16, skip));
        f.push(stmt(LD_W_ABS, OFF_NR));
        for &nr in ALWAYS {
            f.push(jump(JEQ_K, nr as u32, 0, 1));
            f.push(stmt(RET_K, SECCOMP_RET_ALLOW));
        }
        debug_assert_eq!(f.len(), trap_at);
        f.push(stmt(RET_K, SECCOMP_RET_TRAP));
        f
    }

    extern "C" fn on_sigsys(_sig: libc::c_int, info: *mut libc::siginfo_t, ctx: *mut libc::c_void) {
        // siginfo's _sigsys: _call_addr (pointer) at 16, _syscall (int) at 24 on x86_64.
        let nr = unsafe { *((info as *const u8).add(24) as *const i32) } as u32;
        if COUNTING.try_with(|c| c.get()).unwrap_or(false) {
            record(nr);
        }
        // The call does not run: it returns -ENOSYS. A futex wait instead returns -EAGAIN, a
        // spurious wake-up every lock retries on: glibc aborts on ENOSYS from a wait, and the
        // filter stays on the thread after `disarm`, so a contended lock in its exit (glibc's
        // arena teardown) would end in an abort whose own calls are trapped, a hang.
        let err = if nr as libc::c_long == libc::SYS_futex {
            libc::EAGAIN
        } else {
            libc::ENOSYS
        };
        let uc = ctx as *mut libc::ucontext_t;
        unsafe {
            (*uc).uc_mcontext.gregs[libc::REG_RAX as usize] = -(err as i64);
        }
    }

    static HANDLER: Once = Once::new();

    /// Installs the filter on this thread; whether it took.
    pub fn arm() -> bool {
        HANDLER.call_once(|| unsafe {
            let mut sa: libc::sigaction = std::mem::zeroed();
            sa.sa_sigaction = on_sigsys as *const () as usize;
            sa.sa_flags = libc::SA_SIGINFO;
            libc::sigemptyset(&mut sa.sa_mask);
            libc::sigaction(libc::SIGSYS, &sa, std::ptr::null_mut());
        });
        // Touch the thread locals first, so their lazy setup is not a trapped call.
        let _ = take_seen();
        let f = filter();
        let prog = libc::sock_fprog {
            len: f.len() as u16,
            filter: f.as_ptr() as *mut _,
        };
        unsafe {
            if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0 {
                return false;
            }
            if libc::prctl(
                libc::PR_SET_SECCOMP,
                libc::SECCOMP_MODE_FILTER,
                &prog as *const _ as libc::c_ulong,
            ) != 0
            {
                return false;
            }
        }
        COUNTING.with(|c| c.set(true));
        true
    }

    /// Stops counting (the filter stays until the thread ends) and returns what was seen.
    pub fn disarm() -> Vec<(u32, u32)> {
        COUNTING.with(|c| c.set(false));
        take_seen()
    }
}

#[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
mod sys {
    pub fn arm() -> bool {
        false
    }
    pub fn disarm() -> Vec<(u32, u32)> {
        Vec::new()
    }
}
