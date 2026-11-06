//! One plugin instance: creation from a factory, the extensions the host reads, the lifecycle
//! (init → activate → start/stop processing → deactivate → destroy).

use super::host::{on_audio_thread, Host};
use super::library::{factory, Entry};
use crate::ParamDesc;
use clap_sys::ext::audio_ports::{
    clap_audio_port_info, clap_plugin_audio_ports, CLAP_AUDIO_PORT_IS_MAIN, CLAP_EXT_AUDIO_PORTS,
};
use clap_sys::ext::latency::{clap_plugin_latency, CLAP_EXT_LATENCY};
use clap_sys::ext::note_ports::{clap_note_port_info, clap_plugin_note_ports, CLAP_EXT_NOTE_PORTS};
use clap_sys::ext::params::{
    clap_param_info, clap_plugin_params, CLAP_EXT_PARAMS, CLAP_PARAM_IS_BYPASS, CLAP_PARAM_IS_ENUM,
    CLAP_PARAM_IS_HIDDEN, CLAP_PARAM_IS_READONLY, CLAP_PARAM_IS_STEPPED,
};
use clap_sys::ext::state::{clap_plugin_state, CLAP_EXT_STATE};
use clap_sys::ext::tail::{clap_plugin_tail, CLAP_EXT_TAIL};
use clap_sys::ext::thread_pool::{clap_plugin_thread_pool, CLAP_EXT_THREAD_POOL};
use clap_sys::id::clap_id;
use clap_sys::plugin::clap_plugin;
use clap_sys::process::{clap_process, clap_process_status, CLAP_PROCESS_ERROR};
use clap_sys::stream::{clap_istream, clap_ostream};
use std::ffi::{c_char, CStr, CString};
use std::mem::MaybeUninit;
use std::sync::atomic::{AtomicBool, Ordering};
use studio_device::Unit;

/// Enum parameters with more values than this are shown as plain stepped knobs.
const MAX_CHOICES: f64 = 64.0;

/// An audio port: its channel count and whether it is the main one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Port {
    pub channels: u32,
    pub main: bool,
}

pub(crate) struct Plugin {
    raw: *const clap_plugin,
    /// What the plugin holds as its host: dropped after the plugin is destroyed (see `Drop`).
    host: Box<Host>,
    active: AtomicBool,
    processing: AtomicBool,
}

// SAFETY: a CLAP plugin may be driven from any thread as long as the main-thread / audio-thread
// rules are kept: the device calls the audio-thread functions from its one audio thread, and
// main-thread functions all run under `live::main_thread`.
unsafe impl Send for Plugin {}
unsafe impl Sync for Plugin {}

/// A C string field of a CLAP struct, or "" when null.
pub(crate) fn text(p: *const c_char) -> String {
    if p.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
    }
}

fn fixed_text(buf: &[c_char]) -> String {
    let bytes: Vec<u8> = buf
        .iter()
        .take_while(|c| **c != 0)
        .map(|c| *c as u8)
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

impl Plugin {
    /// Creates and initialises the plugin `id` of an entry.
    pub fn create(entry: Entry, id: &str) -> Result<Plugin, String> {
        let factory = factory(entry)?;
        let create = factory
            .create_plugin
            .ok_or("factory has no create_plugin")?;
        let c_id = CString::new(id).map_err(|e| e.to_string())?;
        let host = Host::new();
        let raw = unsafe { create(factory, host.raw(), c_id.as_ptr()) };
        if raw.is_null() {
            return Err(format!("the factory could not create {id}"));
        }
        host.plugin.store(raw.cast_mut(), Ordering::Release);
        let p = Plugin {
            raw,
            host,
            active: AtomicBool::new(false),
            processing: AtomicBool::new(false),
        };
        let init = p.vtable().init.ok_or("plugin has no init")?;
        if !unsafe { init(p.raw) } {
            // Dropping `p` destroys it (never activated).
            return Err(format!("{id}: init failed"));
        }
        if let Some(exec) = p
            .ext::<clap_plugin_thread_pool>(CLAP_EXT_THREAD_POOL)
            .and_then(|t| t.exec)
        {
            p.host.pool_exec.store(exec as usize, Ordering::Release);
        }
        Ok(p)
    }

    fn vtable(&self) -> &clap_plugin {
        // SAFETY: valid from create until destroy in Drop.
        unsafe { &*self.raw }
    }

    #[cfg(feature = "editor")]
    pub fn raw(&self) -> *const clap_plugin {
        self.raw
    }

    pub fn ext<T>(&self, id: &CStr) -> Option<&T> {
        let get = self.vtable().get_extension?;
        let p = unsafe { get(self.raw, id.as_ptr()) } as *const T;
        // SAFETY: the plugin hands out a static struct of the extension's type for that id.
        unsafe { p.as_ref() }
    }

    /// The plugin's parameters as the studio shows them: hidden and read-only ones left out.
    pub fn params(&self) -> Vec<ParamDesc> {
        let Some(ext) = self.ext::<clap_plugin_params>(CLAP_EXT_PARAMS) else {
            return Vec::new();
        };
        let (Some(count), Some(get_info)) = (ext.count, ext.get_info) else {
            return Vec::new();
        };
        let n = unsafe { count(self.raw) };
        let mut out = Vec::with_capacity(n as usize);
        for i in 0..n {
            let mut info = MaybeUninit::<clap_param_info>::zeroed();
            if !unsafe { get_info(self.raw, i, info.as_mut_ptr()) } {
                continue;
            }
            let info = unsafe { info.assume_init() };
            if info.flags & (CLAP_PARAM_IS_HIDDEN | CLAP_PARAM_IS_READONLY) != 0 {
                continue;
            }
            let stepped = info.flags & CLAP_PARAM_IS_STEPPED != 0;
            let (min, max) = (info.min_value, info.max_value);
            let mut unit = Unit::Generic;
            let mut choices = Vec::new();
            if info.flags & CLAP_PARAM_IS_BYPASS != 0 || (stepped && min == 0.0 && max == 1.0) {
                unit = Unit::Toggle;
            } else if stepped
                && info.flags & CLAP_PARAM_IS_ENUM != 0
                && min == 0.0
                && max >= 1.0
                && max <= MAX_CHOICES
            {
                unit = Unit::Choice;
                choices = (0..=max as u32)
                    .map(|v| {
                        self.value_text(ext, info.id, v as f64)
                            .unwrap_or_else(|| v.to_string())
                    })
                    .collect();
            }
            out.push(ParamDesc {
                id: info.id.to_string(),
                name: fixed_text(&info.name),
                min: min as f32,
                max: max as f32,
                default: info.default_value as f32,
                unit,
                choices,
                group: fixed_text(&info.module),
            });
        }
        out
    }

    fn value_text(&self, ext: &clap_plugin_params, id: clap_id, value: f64) -> Option<String> {
        let to_text = ext.value_to_text?;
        let mut buf = [0 as c_char; 256];
        unsafe { to_text(self.raw, id, value, buf.as_mut_ptr(), buf.len() as u32) }
            .then(|| fixed_text(&buf))
            .filter(|t| !t.is_empty())
    }

    /// The audio ports, inputs or outputs. Without the extension: stereo main ports, an input
    /// only for effects.
    pub fn audio_ports(&self, input: bool, effect: bool) -> Vec<Port> {
        let Some(ext) = self.ext::<clap_plugin_audio_ports>(CLAP_EXT_AUDIO_PORTS) else {
            return if input && !effect {
                Vec::new()
            } else {
                vec![Port {
                    channels: 2,
                    main: true,
                }]
            };
        };
        let (Some(count), Some(get)) = (ext.count, ext.get) else {
            return Vec::new();
        };
        let n = unsafe { count(self.raw, input) };
        (0..n)
            .filter_map(|i| {
                let mut info = MaybeUninit::<clap_audio_port_info>::zeroed();
                unsafe { get(self.raw, i, input, info.as_mut_ptr()) }.then(|| {
                    let info = unsafe { info.assume_init() };
                    Port {
                        channels: info.channel_count,
                        main: info.flags & CLAP_AUDIO_PORT_IS_MAIN != 0,
                    }
                })
            })
            .collect()
    }

    /// Note dialects of the first note input, or 0 when the plugin takes no notes.
    pub fn note_dialects(&self) -> u32 {
        let Some(ext) = self.ext::<clap_plugin_note_ports>(CLAP_EXT_NOTE_PORTS) else {
            return 0;
        };
        let (Some(count), Some(get)) = (ext.count, ext.get) else {
            return 0;
        };
        if unsafe { count(self.raw, true) } == 0 {
            return 0;
        }
        let mut info = MaybeUninit::<clap_note_port_info>::zeroed();
        if unsafe { get(self.raw, 0, true, info.as_mut_ptr()) } {
            unsafe { info.assume_init() }.supported_dialects
        } else {
            0
        }
    }

    /// The plugin's state (`clap.state`), or `None` when it has none to give. Main thread.
    pub fn save_state(&self) -> Option<Vec<u8>> {
        let save = self.ext::<clap_plugin_state>(CLAP_EXT_STATE)?.save?;
        let mut out: Vec<u8> = Vec::new();
        let stream = clap_ostream {
            ctx: (&mut out as *mut Vec<u8>).cast(),
            write: Some(ostream_write),
        };
        unsafe { save(self.raw, &stream) }.then_some(out)
    }

    /// Restores a state from [`Plugin::save_state`]. Main thread.
    pub fn load_state(&self, bytes: &[u8]) -> bool {
        let Some(load) = self
            .ext::<clap_plugin_state>(CLAP_EXT_STATE)
            .and_then(|e| e.load)
        else {
            return false;
        };
        let mut reader: &[u8] = bytes;
        let stream = clap_istream {
            ctx: (&mut reader as *mut &[u8]).cast(),
            read: Some(istream_read),
        };
        unsafe { load(self.raw, &stream) }
    }

    pub fn latency(&self) -> u32 {
        self.ext::<clap_plugin_latency>(CLAP_EXT_LATENCY)
            .and_then(|l| l.get)
            .map_or(0, |get| unsafe { get(self.raw) })
    }

    pub fn host(&self) -> &Host {
        &self.host
    }

    /// How many samples the plugin rings on after silence (`clap.tail`): `None` without the
    /// extension, `u32::MAX` for ever. Main or audio thread.
    pub fn tail(&self) -> Option<u32> {
        let get = self.ext::<clap_plugin_tail>(CLAP_EXT_TAIL)?.get?;
        Some(unsafe { get(self.raw) })
    }

    /// A parameter's current value (`clap.params` get_value). Main thread.
    pub fn param_value(&self, id: clap_id) -> Option<f64> {
        let get = self.ext::<clap_plugin_params>(CLAP_EXT_PARAMS)?.get_value?;
        let mut v = 0.0;
        unsafe { get(self.raw, id, &mut v) }.then_some(v)
    }

    /// Main thread.
    pub fn activate(&self, sample_rate: f64, max_frames: u32) -> Result<(), String> {
        let activate = self.vtable().activate.ok_or("plugin has no activate")?;
        if !unsafe { activate(self.raw, sample_rate, 1, max_frames) } {
            return Err("activate failed".into());
        }
        self.active.store(true, Ordering::Release);
        Ok(())
    }

    /// Main thread, never while processing.
    pub fn deactivate(&self) {
        if self.active.swap(false, Ordering::AcqRel) {
            if let Some(deactivate) = self.vtable().deactivate {
                unsafe { deactivate(self.raw) };
            }
        }
    }

    /// The callback the plugin asked for with `request_callback`. Main thread.
    pub fn on_main_thread(&self) {
        if let Some(f) = self.vtable().on_main_thread {
            unsafe { f(self.raw) };
        }
    }

    pub fn is_processing(&self) -> bool {
        self.processing.load(Ordering::Acquire)
    }

    /// Starts processing (audio thread, once before the first `process`).
    pub fn start_processing(&self) -> bool {
        let ok = match self.vtable().start_processing {
            None => true,
            Some(start) => on_audio_thread(|| unsafe { start(self.raw) }),
        };
        self.processing.store(ok, Ordering::Release);
        ok
    }

    /// Stops processing (audio thread), e.g. before a restart.
    pub fn stop_processing(&self) {
        if self.processing.swap(false, Ordering::AcqRel) {
            if let Some(stop) = self.vtable().stop_processing {
                on_audio_thread(|| unsafe { stop(self.raw) });
            }
        }
    }

    pub fn process(&self, p: &clap_process) -> clap_process_status {
        let Some(process) = self.vtable().process else {
            return CLAP_PROCESS_ERROR;
        };
        self.host.in_process.store(true, Ordering::Release);
        let status = on_audio_thread(|| unsafe { process(self.raw, p) });
        self.host.in_process.store(false, Ordering::Release);
        status
    }

    /// Clears the plugin's buffers and voices (audio thread).
    pub fn reset(&self) {
        if let Some(reset) = self.vtable().reset {
            on_audio_thread(|| unsafe { reset(self.raw) });
        }
    }
}

unsafe extern "C" fn ostream_write(
    s: *const clap_ostream,
    buf: *const std::ffi::c_void,
    n: u64,
) -> i64 {
    let out = &mut *((*s).ctx as *mut Vec<u8>);
    if n > 0 && !buf.is_null() {
        out.extend_from_slice(std::slice::from_raw_parts(buf as *const u8, n as usize));
    }
    n as i64
}

unsafe extern "C" fn istream_read(
    s: *const clap_istream,
    buf: *mut std::ffi::c_void,
    n: u64,
) -> i64 {
    let reader = &mut *((*s).ctx as *mut &[u8]);
    let k = (n as usize).min(reader.len());
    if k > 0 && !buf.is_null() {
        std::ptr::copy_nonoverlapping(reader.as_ptr(), buf as *mut u8, k);
    }
    *reader = &reader[k..];
    k as i64
}

impl Drop for Plugin {
    fn drop(&mut self) {
        crate::live::main_thread(|| {
            self.stop_processing();
            self.deactivate();
            if let Some(destroy) = self.vtable().destroy {
                unsafe { destroy(self.raw) };
            }
        });
    }
}
