//! The host side of a plugin instance: the `clap_host` it gets, the extensions offered to it,
//! and the requests it makes (recorded in flags the device reads).

use clap_sys::ext::audio_ports::{clap_host_audio_ports, CLAP_EXT_AUDIO_PORTS};
use clap_sys::ext::latency::{clap_host_latency, CLAP_EXT_LATENCY};
use clap_sys::ext::log::{clap_host_log, clap_log_severity, CLAP_EXT_LOG, CLAP_LOG_WARNING};
use clap_sys::ext::note_ports::{
    clap_host_note_ports, clap_note_dialect, CLAP_EXT_NOTE_PORTS, CLAP_NOTE_DIALECT_CLAP,
    CLAP_NOTE_DIALECT_MIDI,
};
use clap_sys::ext::params::{
    clap_host_params, clap_param_clear_flags, clap_param_rescan_flags, CLAP_EXT_PARAMS,
    CLAP_PARAM_RESCAN_ALL, CLAP_PARAM_RESCAN_VALUES,
};
use clap_sys::ext::state::{clap_host_state, CLAP_EXT_STATE};
use clap_sys::ext::tail::{clap_host_tail, CLAP_EXT_TAIL};
use clap_sys::ext::thread_check::{clap_host_thread_check, CLAP_EXT_THREAD_CHECK};
use clap_sys::ext::thread_pool::{clap_host_thread_pool, CLAP_EXT_THREAD_POOL};
use clap_sys::host::clap_host;
use clap_sys::id::clap_id;
use clap_sys::plugin::clap_plugin;
use clap_sys::version::CLAP_VERSION;
use std::cell::Cell;
use std::ffi::{c_char, c_void, CStr};
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicUsize, Ordering};
#[cfg(feature = "editor")]
use {
    crate::editor::RunLoop,
    clap_sys::ext::gui::{clap_host_gui, CLAP_EXT_GUI},
    clap_sys::ext::posix_fd_support::{
        clap_host_posix_fd_support, clap_posix_fd_flags, CLAP_EXT_POSIX_FD_SUPPORT,
    },
    clap_sys::ext::timer_support::{clap_host_timer_support, CLAP_EXT_TIMER_SUPPORT},
    std::sync::atomic::AtomicU64,
    std::sync::Mutex,
};

thread_local! {
    static AUDIO_THREAD: Cell<bool> = const { Cell::new(false) };
}

/// Runs `f` as the audio thread, for the plugin's thread checks.
pub(crate) fn on_audio_thread<R>(f: impl FnOnce() -> R) -> R {
    let was = AUDIO_THREAD.with(|a| a.replace(true));
    let r = f();
    AUDIO_THREAD.with(|a| a.set(was));
    r
}

/// Marks the calling thread as an audio thread for good (the thread pool's workers).
pub(crate) fn mark_audio_thread() {
    AUDIO_THREAD.with(|a| a.set(true));
}

fn is_audio_thread() -> bool {
    AUDIO_THREAD.with(|a| a.get())
}

/// One instance's host. Boxed so the `host_data` pointer back to it stays valid.
pub(crate) struct Host {
    raw: clap_host,
    /// The plugin's state changed (`clap.state` mark_dirty).
    pub state_dirty: AtomicBool,
    /// The plugin asked for `on_main_thread`.
    pub callback: AtomicBool,
    /// The plugin asked to be deactivated and activated again (ports or latency changed).
    pub restart: AtomicBool,
    /// The plugin's tail changed (`clap.tail`): read it again.
    pub tail_changed: AtomicBool,
    /// The plugin changed parameter values itself (`clap.params` rescan): read them again.
    pub params_rescan: AtomicBool,
    /// The plugin this host belongs to, once created (for `clap.thread-pool`).
    pub plugin: AtomicPtr<clap_plugin>,
    /// The plugin's thread-pool `exec`, as a `usize` (0: it has none).
    pub pool_exec: AtomicUsize,
    /// The plugin is inside `process` (thread-pool requests are only taken then).
    pub in_process: AtomicBool,
    /// Timers and file descriptors the plugin registered (its editor's event handling).
    #[cfg(feature = "editor")]
    pub run_loop: Mutex<RunLoop<(), ()>>,
    /// A size the editor asked for, `width << 32 | height`, or 0.
    #[cfg(feature = "editor")]
    pub gui_resize: AtomicU64,
    /// The plugin closed its editor itself.
    #[cfg(feature = "editor")]
    pub gui_closed: AtomicBool,
}

// SAFETY: the raw struct only holds pointers to static strings and to this box.
unsafe impl Send for Host {}
unsafe impl Sync for Host {}

impl Host {
    pub fn new() -> Box<Host> {
        let mut h = Box::new(Host {
            raw: clap_host {
                clap_version: CLAP_VERSION,
                host_data: ptr::null_mut(),
                name: c"nervess-studio".as_ptr(),
                vendor: c"nervess".as_ptr(),
                url: c"https://github.com/nervesscat/nervess-studio".as_ptr(),
                version: c"0.1.0".as_ptr(),
                get_extension: Some(get_extension),
                request_restart: Some(request_restart),
                request_process: Some(request_process),
                request_callback: Some(request_callback),
            },
            state_dirty: AtomicBool::new(false),
            callback: AtomicBool::new(false),
            restart: AtomicBool::new(false),
            params_rescan: AtomicBool::new(false),
            tail_changed: AtomicBool::new(true),
            plugin: AtomicPtr::new(ptr::null_mut()),
            pool_exec: AtomicUsize::new(0),
            in_process: AtomicBool::new(false),
            #[cfg(feature = "editor")]
            run_loop: Mutex::new(RunLoop::default()),
            #[cfg(feature = "editor")]
            gui_resize: AtomicU64::new(0),
            #[cfg(feature = "editor")]
            gui_closed: AtomicBool::new(false),
        });
        let me: *mut Host = &mut *h;
        h.raw.host_data = me.cast();
        h
    }

    pub fn raw(&self) -> *const clap_host {
        &self.raw
    }
}

/// # Safety
/// `host` is null or a `clap_host` made by [`Host::new`] that is still alive.
unsafe fn host<'a>(host: *const clap_host) -> Option<&'a Host> {
    host.as_ref()
        .and_then(|h| (h.host_data as *const Host).as_ref())
}

unsafe extern "C" fn request_restart(h: *const clap_host) {
    if let Some(h) = host(h) {
        h.restart.store(true, Ordering::Relaxed);
    }
}

unsafe extern "C" fn request_process(_: *const clap_host) {}

unsafe extern "C" fn request_callback(h: *const clap_host) {
    if let Some(h) = host(h) {
        h.callback.store(true, Ordering::Relaxed);
    }
}

unsafe extern "C" fn log(_: *const clap_host, severity: clap_log_severity, msg: *const c_char) {
    // Printing allocates: never from the audio thread.
    if severity >= CLAP_LOG_WARNING && !msg.is_null() && !is_audio_thread() {
        eprintln!("clap plugin: {}", CStr::from_ptr(msg).to_string_lossy());
    }
}

unsafe extern "C" fn is_main(_: *const clap_host) -> bool {
    !is_audio_thread()
}

unsafe extern "C" fn is_audio(_: *const clap_host) -> bool {
    is_audio_thread()
}

unsafe extern "C" fn params_rescan(h: *const clap_host, flags: clap_param_rescan_flags) {
    if flags & (CLAP_PARAM_RESCAN_VALUES | CLAP_PARAM_RESCAN_ALL) != 0 {
        if let Some(h) = host(h) {
            h.params_rescan.store(true, Ordering::Release);
        }
    }
}
unsafe extern "C" fn params_clear(_: *const clap_host, _: clap_id, _: clap_param_clear_flags) {}
unsafe extern "C" fn params_request_flush(_: *const clap_host) {}

unsafe extern "C" fn mark_dirty(h: *const clap_host) {
    if let Some(h) = host(h) {
        h.state_dirty.store(true, Ordering::Relaxed);
    }
}

unsafe extern "C" fn latency_changed(h: *const clap_host) {
    request_restart(h);
}

unsafe extern "C" fn ports_flag_supported(_: *const clap_host, _: u32) -> bool {
    false
}

unsafe extern "C" fn ports_rescan(h: *const clap_host, _: u32) {
    request_restart(h);
}

unsafe extern "C" fn note_dialects(_: *const clap_host) -> clap_note_dialect {
    CLAP_NOTE_DIALECT_CLAP | CLAP_NOTE_DIALECT_MIDI
}

/// Runs the plugin's thread-pool tasks (see [`super::pool`]); only from inside its `process`.
unsafe extern "C" fn request_exec(h: *const clap_host, num_tasks: u32) -> bool {
    let Some(h) = host(h) else {
        return false;
    };
    let exec = h.pool_exec.load(Ordering::Acquire);
    let plugin = h.plugin.load(Ordering::Acquire);
    if exec == 0 || plugin.is_null() || !h.in_process.load(Ordering::Acquire) {
        return false;
    }
    let exec: super::pool::Exec = std::mem::transmute::<usize, super::pool::Exec>(exec);
    super::pool::run(plugin, exec, num_tasks);
    true
}

unsafe extern "C" fn note_ports_rescan(_: *const clap_host, _: u32) {}

unsafe extern "C" fn tail_changed(h: *const clap_host) {
    if let Some(h) = host(h) {
        h.tail_changed.store(true, Ordering::Release);
    }
}

static TAIL: clap_host_tail = clap_host_tail {
    changed: Some(tail_changed),
};
static THREAD_POOL: clap_host_thread_pool = clap_host_thread_pool {
    request_exec: Some(request_exec),
};
static LOG: clap_host_log = clap_host_log { log: Some(log) };
static THREAD_CHECK: clap_host_thread_check = clap_host_thread_check {
    is_main_thread: Some(is_main),
    is_audio_thread: Some(is_audio),
};
static PARAMS: clap_host_params = clap_host_params {
    rescan: Some(params_rescan),
    clear: Some(params_clear),
    request_flush: Some(params_request_flush),
};
static STATE: clap_host_state = clap_host_state {
    mark_dirty: Some(mark_dirty),
};
static LATENCY: clap_host_latency = clap_host_latency {
    changed: Some(latency_changed),
};
static AUDIO_PORTS: clap_host_audio_ports = clap_host_audio_ports {
    is_rescan_flag_supported: Some(ports_flag_supported),
    rescan: Some(ports_rescan),
};
static NOTE_PORTS: clap_host_note_ports = clap_host_note_ports {
    supported_dialects: Some(note_dialects),
    rescan: Some(note_ports_rescan),
};

#[cfg(feature = "editor")]
mod gui_ext {
    use super::*;

    unsafe extern "C" fn resize_hints_changed(_: *const clap_host) {}
    unsafe extern "C" fn request_resize(h: *const clap_host, width: u32, height: u32) -> bool {
        match host(h) {
            Some(h) if width > 0 && height > 0 => {
                h.gui_resize
                    .store((width as u64) << 32 | height as u64, Ordering::Release);
                true
            }
            _ => false,
        }
    }
    unsafe extern "C" fn request_show(_: *const clap_host) -> bool {
        true
    }
    unsafe extern "C" fn request_hide(_: *const clap_host) -> bool {
        false
    }
    unsafe extern "C" fn closed(h: *const clap_host, _was_destroyed: bool) {
        if let Some(h) = host(h) {
            h.gui_closed.store(true, Ordering::Release);
        }
    }

    unsafe extern "C" fn register_timer(
        h: *const clap_host,
        period: u32,
        id: *mut clap_id,
    ) -> bool {
        let (Some(h), false) = (host(h), id.is_null()) else {
            return false;
        };
        *id = h.run_loop.lock().unwrap().add_timer(period as u64, ());
        true
    }
    unsafe extern "C" fn unregister_timer(h: *const clap_host, id: clap_id) -> bool {
        host(h).is_some_and(|h| h.run_loop.lock().unwrap().remove_timer(id))
    }

    unsafe extern "C" fn register_fd(
        h: *const clap_host,
        fd: i32,
        flags: clap_posix_fd_flags,
    ) -> bool {
        let Some(h) = host(h) else {
            return false;
        };
        h.run_loop.lock().unwrap().set_fd(fd, flags, ());
        true
    }
    unsafe extern "C" fn modify_fd(
        h: *const clap_host,
        fd: i32,
        flags: clap_posix_fd_flags,
    ) -> bool {
        host(h).is_some_and(|h| h.run_loop.lock().unwrap().modify_fd(fd, flags))
    }
    unsafe extern "C" fn unregister_fd(h: *const clap_host, fd: i32) -> bool {
        host(h).is_some_and(|h| h.run_loop.lock().unwrap().remove_fd(fd))
    }

    pub(super) static GUI: clap_host_gui = clap_host_gui {
        resize_hints_changed: Some(resize_hints_changed),
        request_resize: Some(request_resize),
        request_show: Some(request_show),
        request_hide: Some(request_hide),
        closed: Some(closed),
    };
    pub(super) static TIMER: clap_host_timer_support = clap_host_timer_support {
        register_timer: Some(register_timer),
        unregister_timer: Some(unregister_timer),
    };
    pub(super) static POSIX_FD: clap_host_posix_fd_support = clap_host_posix_fd_support {
        register_fd: Some(register_fd),
        modify_fd: Some(modify_fd),
        unregister_fd: Some(unregister_fd),
    };
}

/// The editor-related host extensions, when built with them.
#[cfg(feature = "editor")]
fn editor_ext(id: &CStr) -> *const c_void {
    if id == CLAP_EXT_GUI {
        ext(&gui_ext::GUI)
    } else if id == CLAP_EXT_TIMER_SUPPORT {
        ext(&gui_ext::TIMER)
    } else if id == CLAP_EXT_POSIX_FD_SUPPORT && cfg!(unix) {
        ext(&gui_ext::POSIX_FD)
    } else {
        ptr::null()
    }
}

#[cfg(not(feature = "editor"))]
fn editor_ext(_: &CStr) -> *const c_void {
    ptr::null()
}

fn ext<T>(e: &'static T) -> *const c_void {
    (e as *const T).cast()
}

unsafe extern "C" fn get_extension(_: *const clap_host, id: *const c_char) -> *const c_void {
    if id.is_null() {
        return ptr::null();
    }
    let id = CStr::from_ptr(id);
    if id == CLAP_EXT_LOG {
        ext(&LOG)
    } else if id == CLAP_EXT_THREAD_CHECK {
        ext(&THREAD_CHECK)
    } else if id == CLAP_EXT_PARAMS {
        ext(&PARAMS)
    } else if id == CLAP_EXT_STATE {
        ext(&STATE)
    } else if id == CLAP_EXT_LATENCY {
        ext(&LATENCY)
    } else if id == CLAP_EXT_AUDIO_PORTS {
        ext(&AUDIO_PORTS)
    } else if id == CLAP_EXT_NOTE_PORTS {
        ext(&NOTE_PORTS)
    } else if id == CLAP_EXT_TAIL {
        ext(&TAIL)
    } else if id == CLAP_EXT_THREAD_POOL {
        ext(&THREAD_POOL)
    } else {
        editor_ext(id)
    }
}
