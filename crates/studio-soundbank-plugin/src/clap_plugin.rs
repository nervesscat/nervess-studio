//! The CLAP entry point: `nervess.soundbank`, an instrument with a stereo output.
//!
//! Notes arrive as CLAP or MIDI events and are applied at their sample position; parameter
//! changes arrive as events too (and through `flush` outside processing). Nothing on the
//! audio thread allocates, locks or blocks: see [`crate::core::Engine`].

#![allow(clippy::missing_safety_doc)]

use crate::core::{spec_index, specs, Core, Engine, PARAM_BANK, PARAM_FETCH, PARAM_PROGRAM};
use clap_sys::audio_buffer::clap_audio_buffer;
use clap_sys::entry::clap_plugin_entry;
use clap_sys::events::{
    clap_event_header, clap_event_midi, clap_event_note, clap_event_param_value, clap_input_events,
    CLAP_CORE_EVENT_SPACE_ID, CLAP_EVENT_MIDI, CLAP_EVENT_NOTE_OFF, CLAP_EVENT_NOTE_ON,
    CLAP_EVENT_PARAM_VALUE,
};
use clap_sys::ext::audio_ports::{
    clap_audio_port_info, clap_plugin_audio_ports, CLAP_AUDIO_PORT_IS_MAIN, CLAP_EXT_AUDIO_PORTS,
    CLAP_PORT_STEREO,
};
use clap_sys::ext::note_ports::{
    clap_note_port_info, clap_plugin_note_ports, CLAP_EXT_NOTE_PORTS, CLAP_NOTE_DIALECT_CLAP,
    CLAP_NOTE_DIALECT_MIDI,
};
use clap_sys::ext::params::{
    clap_host_params, clap_param_info, clap_plugin_params, CLAP_EXT_PARAMS,
    CLAP_PARAM_IS_AUTOMATABLE, CLAP_PARAM_IS_STEPPED, CLAP_PARAM_RESCAN_VALUES,
};
use clap_sys::ext::state::{clap_plugin_state, CLAP_EXT_STATE};
use clap_sys::factory::plugin_factory::{clap_plugin_factory, CLAP_PLUGIN_FACTORY_ID};
use clap_sys::host::clap_host;
use clap_sys::id::{clap_id, CLAP_INVALID_ID};
use clap_sys::plugin::{clap_plugin, clap_plugin_descriptor};
use clap_sys::process::{
    clap_process, clap_process_status, CLAP_PROCESS_CONTINUE, CLAP_PROCESS_ERROR,
};
use clap_sys::stream::{clap_istream, clap_ostream};
use clap_sys::version::CLAP_VERSION;
use std::ffi::{c_char, c_void, CStr};
use std::ptr::{null, null_mut};

/// The plugin's CLAP id.
pub const CLAP_ID: &str = "nervess.soundbank";

struct Features([*const c_char; 5]);
// SAFETY: pointers to static strings.
unsafe impl Sync for Features {}

static FEATURES: Features = Features([
    c"instrument".as_ptr(),
    c"sampler".as_ptr(),
    c"synthesizer".as_ptr(),
    c"stereo".as_ptr(),
    null(),
]);

struct Descriptor(clap_plugin_descriptor);
// SAFETY: pointers to static strings and arrays.
unsafe impl Sync for Descriptor {}

static DESCRIPTOR: Descriptor = Descriptor(clap_plugin_descriptor {
    clap_version: CLAP_VERSION,
    id: c"nervess.soundbank".as_ptr(),
    name: c"Nervess Soundbank".as_ptr(),
    vendor: c"nervess".as_ptr(),
    url: c"https://github.com/nervesscat/nervess-studio".as_ptr(),
    manual_url: null(),
    support_url: null(),
    version: c"1.0.0".as_ptr(),
    description: c"Browses the soundbank library, downloads a bank on request and plays it: SF2 presets, SFZ with velocity layers, round robins and loops, WAV folders.".as_ptr(),
    features: &FEATURES.0 as *const [*const c_char; 5] as *const *const c_char,
});

/// The entry point the host looks up.
#[allow(non_upper_case_globals)]
#[no_mangle]
pub static clap_entry: clap_plugin_entry = clap_plugin_entry {
    clap_version: CLAP_VERSION,
    init: Some(entry_init),
    deinit: Some(entry_deinit),
    get_factory: Some(get_factory),
};

static FACTORY: clap_plugin_factory = clap_plugin_factory {
    get_plugin_count: Some(plugin_count),
    get_plugin_descriptor: Some(plugin_descriptor),
    create_plugin: Some(create_plugin),
};

unsafe extern "C" fn entry_init(_: *const c_char) -> bool {
    true
}
unsafe extern "C" fn entry_deinit() {}

unsafe extern "C" fn get_factory(id: *const c_char) -> *const c_void {
    if !id.is_null() && CStr::from_ptr(id) == CLAP_PLUGIN_FACTORY_ID {
        (&FACTORY as *const clap_plugin_factory).cast()
    } else {
        null()
    }
}

unsafe extern "C" fn plugin_count(_: *const clap_plugin_factory) -> u32 {
    1
}

unsafe extern "C" fn plugin_descriptor(
    _: *const clap_plugin_factory,
    i: u32,
) -> *const clap_plugin_descriptor {
    if i == 0 {
        &DESCRIPTOR.0
    } else {
        null()
    }
}

struct Plug {
    plugin: clap_plugin,
    host: *const clap_host,
    core: Core,
    engine: Option<Engine>,
    max_frames: usize,
    processing: bool,
}

unsafe fn plug<'a>(p: *const clap_plugin) -> &'a mut Plug {
    &mut *((*p).plugin_data as *mut Plug)
}

unsafe extern "C" fn create_plugin(
    _: *const clap_plugin_factory,
    host: *const clap_host,
    id: *const c_char,
) -> *const clap_plugin {
    if host.is_null() || id.is_null() || CStr::from_ptr(id).to_bytes() != CLAP_ID.as_bytes() {
        return null();
    }
    let p = Box::leak(Box::new(Plug {
        plugin: clap_plugin {
            desc: &DESCRIPTOR.0,
            plugin_data: null_mut(),
            init: Some(init),
            destroy: Some(destroy),
            activate: Some(activate),
            deactivate: Some(deactivate),
            start_processing: Some(start_processing),
            stop_processing: Some(stop_processing),
            reset: Some(reset),
            process: Some(process),
            get_extension: Some(get_extension),
            on_main_thread: Some(on_main_thread),
        },
        host,
        core: Core::new(None),
        engine: None,
        max_frames: 0,
        processing: false,
    }));
    p.plugin.plugin_data = (p as *mut Plug).cast();
    &p.plugin
}

unsafe extern "C" fn init(_: *const clap_plugin) -> bool {
    true
}

unsafe extern "C" fn destroy(p: *const clap_plugin) {
    drop(Box::from_raw(plug(p) as *mut Plug));
}

unsafe extern "C" fn activate(p: *const clap_plugin, sr: f64, _min: u32, max: u32) -> bool {
    let p = plug(p);
    if sr <= 0.0 || max == 0 || p.engine.is_some() {
        return false;
    }
    p.max_frames = max as usize;
    p.engine = Some(p.core.engine(sr));
    true
}

unsafe extern "C" fn deactivate(p: *const clap_plugin) {
    let p = plug(p);
    p.processing = false;
    p.engine = None;
}

unsafe extern "C" fn start_processing(p: *const clap_plugin) -> bool {
    let p = plug(p);
    if p.engine.is_some() {
        p.processing = true;
    }
    p.processing
}

unsafe extern "C" fn stop_processing(p: *const clap_plugin) {
    plug(p).processing = false;
}

unsafe extern "C" fn reset(p: *const clap_plugin) {
    if let Some(e) = plug(p).engine.as_mut() {
        e.all_notes_off();
    }
}

unsafe extern "C" fn on_main_thread(_: *const clap_plugin) {}

/// Applies one event to the engine.
unsafe fn event(e: &mut Engine, h: *const clap_event_header) {
    let h = &*h;
    if h.space_id != CLAP_CORE_EVENT_SPACE_ID {
        return;
    }
    match h.type_ {
        CLAP_EVENT_NOTE_ON => {
            let n = &*(h as *const clap_event_header as *const clap_event_note);
            if (0..128).contains(&n.key) {
                e.note_on(n.key as u8, n.velocity as f32);
            }
        }
        CLAP_EVENT_NOTE_OFF => {
            let n = &*(h as *const clap_event_header as *const clap_event_note);
            if (0..128).contains(&n.key) {
                e.note_off(n.key as u8);
            }
        }
        CLAP_EVENT_MIDI => {
            let m = &*(h as *const clap_event_header as *const clap_event_midi);
            let (status, a, b) = (m.data[0] & 0xf0, m.data[1], m.data[2]);
            match status {
                0x90 if b > 0 => e.note_on(a, b as f32 / 127.0),
                0x90 | 0x80 => e.note_off(a),
                0xb0 => e.control_change(a, b as f32 / 127.0),
                0xe0 => {
                    let v = ((b as i32) << 7 | a as i32) - 8192;
                    e.pitch_bend(v as f32 / 8192.0);
                }
                _ => {}
            }
        }
        CLAP_EVENT_PARAM_VALUE => {
            let v = &*(h as *const clap_event_header as *const clap_event_param_value);
            e.set_param(v.param_id, v.value);
        }
        _ => {}
    }
}

unsafe extern "C" fn process(
    p: *const clap_plugin,
    pr: *const clap_process,
) -> clap_process_status {
    let p = plug(p);
    let pr = &*pr;
    let max = p.max_frames;
    let Some(engine) = p.engine.as_mut().filter(|_| p.processing) else {
        return CLAP_PROCESS_ERROR;
    };
    if pr.audio_outputs_count == 0 || pr.frames_count as usize > max {
        return CLAP_PROCESS_ERROR;
    }
    let out_buf: &clap_audio_buffer = &*pr.audio_outputs;
    if out_buf.channel_count < 2 || out_buf.data32.is_null() {
        return CLAP_PROCESS_ERROR;
    }
    let frames = pr.frames_count as usize;
    let l = std::slice::from_raw_parts_mut(*out_buf.data32, frames);
    let r = std::slice::from_raw_parts_mut(*out_buf.data32.add(1), frames);
    l.fill(0.0);
    r.fill(0.0);
    engine.poll();
    let events: &clap_input_events = &*pr.in_events;
    let count = events.size.map_or(0, |s| s(events));
    let get = |i| events.get.map(|g| g(events, i));
    let (mut next, mut at) = (0, 0);
    // Sample-accurate: run up to each event's time, then apply it.
    while at < frames {
        while next < count {
            let Some(h) = get(next) else { break };
            if (*h).time as usize > at {
                break;
            }
            event(engine, h);
            next += 1;
        }
        let until = match (next < count).then(|| get(next)).flatten() {
            Some(h) => ((*h).time as usize).clamp(at + 1, frames),
            None => frames,
        };
        engine.render(&mut l[at..until], &mut r[at..until]);
        at = until;
    }
    while next < count {
        if let Some(h) = get(next) {
            event(engine, h);
        }
        next += 1;
    }
    CLAP_PROCESS_CONTINUE
}

fn write(buf: &mut [c_char], s: &str) {
    let n = buf.len().saturating_sub(1);
    for (d, b) in buf.iter_mut().zip(s.bytes().take(n).chain([0])) {
        *d = b as c_char;
    }
}

unsafe extern "C" fn params_count(_: *const clap_plugin) -> u32 {
    specs().len() as u32
}

unsafe extern "C" fn params_info(
    _: *const clap_plugin,
    i: u32,
    info: *mut clap_param_info,
) -> bool {
    let Some(s) = specs().get(i as usize) else {
        return false;
    };
    let info = &mut *info;
    info.id = s.id;
    info.flags = CLAP_PARAM_IS_AUTOMATABLE | if s.stepped { CLAP_PARAM_IS_STEPPED } else { 0 };
    info.cookie = null_mut();
    write(&mut info.name, s.name);
    write(&mut info.module, s.group);
    info.min_value = s.min;
    info.max_value = s.max;
    info.default_value = s.default;
    true
}

unsafe extern "C" fn params_value(p: *const clap_plugin, id: clap_id, v: *mut f64) -> bool {
    match plug(p).core.shared.value(id) {
        Some(x) => {
            *v = x;
            true
        }
        None => false,
    }
}

unsafe extern "C" fn params_to_text(
    p: *const clap_plugin,
    id: clap_id,
    value: f64,
    out: *mut c_char,
    cap: u32,
) -> bool {
    if spec_index(id).is_none() {
        return false;
    }
    let text = plug(p).core.shared.text(id, value);
    write(std::slice::from_raw_parts_mut(out, cap as usize), &text);
    true
}

/// Values arriving with no audio to run (the host's parameter UI, a project loading).
unsafe extern "C" fn params_flush(
    p: *const clap_plugin,
    events: *const clap_input_events,
    _: *const clap_sys::events::clap_output_events,
) {
    let Some(events) = events.as_ref() else {
        return;
    };
    let p = plug(p);
    for i in 0..events.size.map_or(0, |s| s(events)) {
        let Some(h) = events.get.map(|g| g(events, i)) else {
            continue;
        };
        if (*h).space_id == CLAP_CORE_EVENT_SPACE_ID && (*h).type_ == CLAP_EVENT_PARAM_VALUE {
            let v = &*(h as *const clap_event_param_value);
            match p.engine.as_mut() {
                Some(e) => e.set_param(v.param_id, v.value),
                None => p.core.shared.set_value(v.param_id, v.value),
            }
        }
    }
}

static PARAMS: clap_plugin_params = clap_plugin_params {
    count: Some(params_count),
    get_info: Some(params_info),
    get_value: Some(params_value),
    value_to_text: Some(params_to_text),
    text_to_value: None,
    flush: Some(params_flush),
};

unsafe extern "C" fn ports_count(_: *const clap_plugin, input: bool) -> u32 {
    (!input) as u32
}

unsafe extern "C" fn ports_get(
    _: *const clap_plugin,
    i: u32,
    input: bool,
    info: *mut clap_audio_port_info,
) -> bool {
    if i != 0 || input {
        return false;
    }
    let info = &mut *info;
    info.id = 0;
    write(&mut info.name, "Out");
    info.flags = CLAP_AUDIO_PORT_IS_MAIN;
    info.channel_count = 2;
    info.port_type = CLAP_PORT_STEREO.as_ptr();
    info.in_place_pair = CLAP_INVALID_ID;
    true
}

static AUDIO_PORTS: clap_plugin_audio_ports = clap_plugin_audio_ports {
    count: Some(ports_count),
    get: Some(ports_get),
};

unsafe extern "C" fn note_ports_count(_: *const clap_plugin, input: bool) -> u32 {
    input as u32
}

unsafe extern "C" fn note_ports_get(
    _: *const clap_plugin,
    i: u32,
    input: bool,
    info: *mut clap_note_port_info,
) -> bool {
    if i != 0 || !input {
        return false;
    }
    let info = &mut *info;
    info.id = 0;
    info.supported_dialects = CLAP_NOTE_DIALECT_CLAP | CLAP_NOTE_DIALECT_MIDI;
    info.preferred_dialect = CLAP_NOTE_DIALECT_CLAP;
    write(&mut info.name, "Notes");
    true
}

static NOTE_PORTS: clap_plugin_note_ports = clap_plugin_note_ports {
    count: Some(note_ports_count),
    get: Some(note_ports_get),
};

unsafe extern "C" fn state_save(p: *const clap_plugin, s: *const clap_ostream) -> bool {
    let bytes = plug(p).core.save_state();
    let Some(write) = (*s).write else {
        return false;
    };
    let mut at = 0;
    while at < bytes.len() {
        let n = write(s, bytes[at..].as_ptr().cast(), (bytes.len() - at) as u64);
        if n <= 0 {
            return false;
        }
        at += n as usize;
    }
    true
}

unsafe extern "C" fn state_load(p: *const clap_plugin, s: *const clap_istream) -> bool {
    let p = plug(p);
    let Some(read) = (*s).read else { return false };
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let n = read(s, chunk.as_mut_ptr().cast(), chunk.len() as u64);
        if n < 0 || bytes.len() > 1 << 20 {
            return false;
        }
        if n == 0 {
            break;
        }
        bytes.extend_from_slice(&chunk[..n as usize]);
    }
    if p.core.load_state(&bytes).is_err() {
        return false;
    }
    // Loading changes values the host shows: it should read them again.
    if !p.host.is_null() {
        if let Some(get) = (*p.host).get_extension {
            let ext = get(p.host, clap_sys::ext::params::CLAP_EXT_PARAMS.as_ptr())
                as *const clap_host_params;
            if let Some(rescan) = ext.as_ref().and_then(|h| h.rescan) {
                rescan(p.host, CLAP_PARAM_RESCAN_VALUES);
            }
        }
    }
    true
}

static STATE: clap_plugin_state = clap_plugin_state {
    save: Some(state_save),
    load: Some(state_load),
};

unsafe extern "C" fn get_extension(_: *const clap_plugin, id: *const c_char) -> *const c_void {
    if id.is_null() {
        return null();
    }
    let id = CStr::from_ptr(id);
    fn ext<T>(e: &'static T) -> *const c_void {
        (e as *const T).cast()
    }
    if id == CLAP_EXT_PARAMS {
        ext(&PARAMS)
    } else if id == CLAP_EXT_AUDIO_PORTS {
        ext(&AUDIO_PORTS)
    } else if id == CLAP_EXT_NOTE_PORTS {
        ext(&NOTE_PORTS)
    } else if id == CLAP_EXT_STATE {
        ext(&STATE)
    } else {
        null()
    }
}

// The plugin's own three parameters are part of the contract hosts save automation against.
const _: () = assert!(PARAM_BANK == 0 && PARAM_PROGRAM == 1 && PARAM_FETCH == 2);
