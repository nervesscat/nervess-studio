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
};
use clap_sys::ext::state::{clap_host_state, CLAP_EXT_STATE};
use clap_sys::ext::thread_check::{clap_host_thread_check, CLAP_EXT_THREAD_CHECK};
use clap_sys::host::clap_host;
use clap_sys::id::clap_id;
use clap_sys::version::CLAP_VERSION;
use std::cell::Cell;
use std::ffi::{c_char, c_void, CStr};
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};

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

unsafe extern "C" fn params_rescan(_: *const clap_host, _: clap_param_rescan_flags) {}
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

unsafe extern "C" fn note_ports_rescan(_: *const clap_host, _: u32) {}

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
    } else {
        ptr::null()
    }
}
