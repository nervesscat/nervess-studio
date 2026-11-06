//! Plugin editor windows (feature `editor`).
//!
//! A plugin draws its editor into a window the host gives it: the studio opens a top-level
//! window per editor ([`Window`]: X11 on Linux, a Win32 `HWND` on Windows) and the plugin embeds
//! its view as a child (CLAP `clap.gui` with `set_parent`, VST3 `IPlugView::attached`). Window
//! events, plugin resize requests and the plugin's run-loop needs ([`RunLoop`]: CLAP
//! `timer-support` / `posix-fd-support`, VST3 `Linux::IRunLoop`) are serviced from
//! [`crate::live::idle`], on the plugins' main thread. Open editors with
//! [`crate::live::open_editor`].
//!
//! Windows owns a window by the thread that made it: call [`crate::live::start_main_thread`]
//! once so editors are always opened and pumped on the same thread.

#[cfg(target_os = "linux")]
mod x11;
#[cfg(target_os = "linux")]
use x11 as platform;

#[cfg(windows)]
mod win32;
#[cfg(windows)]
use win32 as platform;

use std::time::{Duration, Instant};

/// The window system plugins are asked to embed into on this platform.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)] // one variant per platform
pub(crate) enum Api {
    X11,
    Win32,
}

#[cfg(target_os = "linux")]
pub(crate) const API: Option<Api> = Some(Api::X11);
#[cfg(windows)]
pub(crate) const API: Option<Api> = Some(Api::Win32);
#[cfg(not(any(target_os = "linux", windows)))]
pub(crate) const API: Option<Api> = None;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WindowEvent {
    /// The user closed the window.
    Closed,
    /// The user resized the window (client area, in pixels).
    Resized(u32, u32),
}

/// A top-level window an editor embeds into.
pub(crate) struct Window {
    #[cfg(any(target_os = "linux", windows))]
    inner: platform::Window,
    size: (u32, u32),
}

impl Window {
    pub fn new(title: &str, width: u32, height: u32, resizable: bool) -> Result<Window, String> {
        let (width, height) = (width.clamp(16, 8192), height.clamp(16, 8192));
        #[cfg(any(target_os = "linux", windows))]
        {
            Ok(Window {
                inner: platform::Window::new(title, width, height, resizable)?,
                size: (width, height),
            })
        }
        #[cfg(not(any(target_os = "linux", windows)))]
        {
            let _ = (title, resizable);
            Err("plugin editors are not supported on this platform yet".into())
        }
    }

    /// The native handle: an X11 window id, or an `HWND`.
    pub fn handle(&self) -> usize {
        #[cfg(any(target_os = "linux", windows))]
        return self.inner.handle();
        #[cfg(not(any(target_os = "linux", windows)))]
        0
    }

    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// Resizes the client area (a plugin asked to be this size).
    pub fn resize(&mut self, width: u32, height: u32) {
        let (width, height) = (width.clamp(16, 8192), height.clamp(16, 8192));
        if (width, height) == self.size {
            return;
        }
        self.size = (width, height);
        #[cfg(any(target_os = "linux", windows))]
        self.inner.resize(width, height);
    }

    /// Events since the last call. Sizes the user chose are remembered.
    pub fn poll(&mut self) -> Vec<WindowEvent> {
        #[cfg(any(target_os = "linux", windows))]
        {
            let mut events = self.inner.poll();
            events.retain(|e| match *e {
                WindowEvent::Resized(w, h) if (w, h) == self.size => false,
                WindowEvent::Resized(w, h) => {
                    self.size = (w, h);
                    true
                }
                WindowEvent::Closed => true,
            });
            events
        }
        #[cfg(not(any(target_os = "linux", windows)))]
        Vec::new()
    }
}

struct Timer<H> {
    id: u32,
    period: Duration,
    next: Instant,
    handler: H,
}

/// Timers and file descriptors a plugin registered with the host, for its editor's event
/// handling. `H` is what to call back (a CLAP id needs nothing; VST3 keeps the handler object).
pub(crate) struct RunLoop<T, F> {
    timers: Vec<Timer<T>>,
    next_id: u32,
    /// `(fd, CLAP_POSIX_FD_* flags, handler)`.
    fds: Vec<(i32, u32, F)>,
}

impl<T, F> Default for RunLoop<T, F> {
    fn default() -> Self {
        RunLoop {
            timers: Vec::new(),
            next_id: 1,
            fds: Vec::new(),
        }
    }
}

/// Fd flags, as CLAP's `posix-fd-support` numbers them.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) const FD_READ: u32 = 1;
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) const FD_WRITE: u32 = 2;
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) const FD_ERROR: u32 = 4;

// The fd and handler-matching parts serve VST3's Linux run loop.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
impl<T: Clone, F: Clone> RunLoop<T, F> {
    /// Registers a timer; returns its id. Periods under 1 ms are taken as 1 ms.
    pub fn add_timer(&mut self, period_ms: u64, handler: T) -> u32 {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);
        let period = Duration::from_millis(period_ms.max(1));
        self.timers.push(Timer {
            id,
            period,
            next: Instant::now() + period,
            handler,
        });
        id
    }

    pub fn remove_timer(&mut self, id: u32) -> bool {
        let n = self.timers.len();
        self.timers.retain(|t| t.id != id);
        n != self.timers.len()
    }

    /// Removes every timer whose handler matches.
    pub fn remove_timers_where(&mut self, f: impl Fn(&T) -> bool) -> bool {
        let n = self.timers.len();
        self.timers.retain(|t| !f(&t.handler));
        n != self.timers.len()
    }

    /// Timers that are due at `now`, each once (rescheduled from `now` when it fell behind).
    pub fn due(&mut self, now: Instant) -> Vec<(u32, T)> {
        let mut out = Vec::new();
        for t in &mut self.timers {
            if t.next <= now {
                out.push((t.id, t.handler.clone()));
                t.next += t.period;
                if t.next <= now {
                    t.next = now + t.period;
                }
            }
        }
        out
    }

    /// Registers or changes a file descriptor to watch.
    pub fn set_fd(&mut self, fd: i32, flags: u32, handler: F) {
        match self.fds.iter_mut().find(|f| f.0 == fd) {
            Some(f) => {
                f.1 = flags;
                f.2 = handler;
            }
            None => self.fds.push((fd, flags, handler)),
        }
    }

    pub fn modify_fd(&mut self, fd: i32, flags: u32) -> bool {
        match self.fds.iter_mut().find(|f| f.0 == fd) {
            Some(f) => {
                f.1 = flags;
                true
            }
            None => false,
        }
    }

    pub fn remove_fd(&mut self, fd: i32) -> bool {
        let n = self.fds.len();
        self.fds.retain(|f| f.0 != fd);
        n != self.fds.len()
    }

    pub fn remove_fds_where(&mut self, f: impl Fn(&F) -> bool) -> bool {
        let n = self.fds.len();
        self.fds.retain(|x| !f(&x.2));
        n != self.fds.len()
    }

    /// File descriptors that are ready now, with the flags that are set (no waiting).
    pub fn ready_fds(&self) -> Vec<(i32, u32, F)> {
        #[cfg(target_os = "linux")]
        {
            if self.fds.is_empty() {
                return Vec::new();
            }
            let mut polls: Vec<libc::pollfd> = self
                .fds
                .iter()
                .map(|&(fd, flags, _)| libc::pollfd {
                    fd,
                    events: if flags & FD_READ != 0 {
                        libc::POLLIN
                    } else {
                        0
                    } | if flags & FD_WRITE != 0 {
                        libc::POLLOUT
                    } else {
                        0
                    },
                    revents: 0,
                })
                .collect();
            // SAFETY: `polls` is a valid array of `pollfd` of the given length.
            let n = unsafe { libc::poll(polls.as_mut_ptr(), polls.len() as libc::nfds_t, 0) };
            if n <= 0 {
                return Vec::new();
            }
            polls
                .iter()
                .zip(&self.fds)
                .filter_map(|(p, (fd, _, h))| {
                    let mut set = 0;
                    if p.revents & libc::POLLIN != 0 {
                        set |= FD_READ;
                    }
                    if p.revents & libc::POLLOUT != 0 {
                        set |= FD_WRITE;
                    }
                    if p.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0 {
                        set |= FD_ERROR;
                    }
                    (set != 0).then(|| (*fd, set, h.clone()))
                })
                .collect()
        }
        #[cfg(not(target_os = "linux"))]
        Vec::new()
    }

    pub fn is_empty(&self) -> bool {
        self.timers.is_empty() && self.fds.is_empty()
    }
}

/// Whether editor windows can be opened here: the platform has a window system the host
/// supports, and (on Linux) an X display is reachable.
pub fn available() -> bool {
    #[cfg(target_os = "linux")]
    return x11::display_available();
    #[cfg(windows)]
    return true;
    #[cfg(not(any(target_os = "linux", windows)))]
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timers_fire_when_due_and_can_be_removed() {
        let mut rl: RunLoop<u8, ()> = RunLoop::default();
        let a = rl.add_timer(10, 1);
        let b = rl.add_timer(0, 2);
        assert_ne!(a, b);
        let t0 = Instant::now();
        assert!(rl.due(t0).is_empty());
        let due = rl.due(t0 + Duration::from_millis(11));
        assert_eq!(due.len(), 2);
        // Far behind: fires once, not once per missed period.
        let late = rl.due(t0 + Duration::from_secs(5));
        assert_eq!(late.len(), 2);
        assert!(rl.remove_timer(a));
        assert!(!rl.remove_timer(a));
        assert!(rl.remove_timers_where(|h| *h == 2));
        assert!(rl.is_empty());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn ready_fds_reports_readable_pipes() {
        let mut fds = [0; 2];
        assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0);
        let mut rl: RunLoop<(), u8> = RunLoop::default();
        rl.set_fd(fds[0], FD_READ, 7);
        assert!(rl.ready_fds().is_empty());
        assert_eq!(unsafe { libc::write(fds[1], b"x".as_ptr().cast(), 1) }, 1);
        assert_eq!(rl.ready_fds(), [(fds[0], FD_READ, 7)]);
        assert!(rl.modify_fd(fds[0], 0));
        assert!(rl.ready_fds().is_empty());
        assert!(rl.remove_fd(fds[0]));
        unsafe {
            libc::close(fds[0]);
            libc::close(fds[1]);
        }
    }
}
