//! An in-process CLAP plugin for the tests: a synth that outputs `level × held notes` as DC, a
//! gain effect, and a note effect the scanner leaves out.

use super::library::Entry;
use clap_sys::audio_buffer::clap_audio_buffer;
use clap_sys::entry::clap_plugin_entry;
use clap_sys::events::{
    clap_event_header, clap_event_param_value, CLAP_EVENT_NOTE_OFF, CLAP_EVENT_NOTE_ON,
    CLAP_EVENT_PARAM_VALUE,
};
use clap_sys::ext::audio_ports::{
    clap_audio_port_info, clap_plugin_audio_ports, CLAP_AUDIO_PORT_IS_MAIN, CLAP_EXT_AUDIO_PORTS,
};
use clap_sys::ext::latency::{clap_plugin_latency, CLAP_EXT_LATENCY};
use clap_sys::ext::params::{
    clap_param_info, clap_plugin_params, CLAP_EXT_PARAMS, CLAP_PARAM_IS_AUTOMATABLE,
    CLAP_PARAM_IS_ENUM, CLAP_PARAM_IS_HIDDEN, CLAP_PARAM_IS_STEPPED,
};
use clap_sys::ext::state::{clap_plugin_state, CLAP_EXT_STATE};
use clap_sys::ext::thread_check::{clap_host_thread_check, CLAP_EXT_THREAD_CHECK};
use clap_sys::factory::plugin_factory::{clap_plugin_factory, CLAP_PLUGIN_FACTORY_ID};
use clap_sys::host::clap_host;
use clap_sys::id::clap_id;
use clap_sys::plugin::{clap_plugin, clap_plugin_descriptor};
use clap_sys::process::{
    clap_process, clap_process_status, CLAP_PROCESS_CONTINUE, CLAP_PROCESS_ERROR,
};
use clap_sys::stream::{clap_istream, clap_ostream};
use clap_sys::version::CLAP_VERSION;
use std::ffi::{c_char, c_void, CStr};
use std::ptr::{self, null};
use std::sync::atomic::{AtomicUsize, Ordering};

/// `on_main_thread` calls, over all fake instances.
pub(crate) static MAIN_THREAD_CALLS: AtomicUsize = AtomicUsize::new(0);
/// Gain values that make the fake gain act as if its editor did something (see `process`).
pub(crate) const EDIT_IN_EDITOR: f64 = 3.5;
pub(crate) const CHANGE_LATENCY: f64 = 3.25;

pub(crate) fn entry() -> Entry {
    &ENTRY
}

struct Features([*const c_char; 3]);
// SAFETY: pointers to static strings.
unsafe impl Sync for Features {}

static SYNTH_FEATURES: Features =
    Features([c"instrument".as_ptr(), c"synthesizer".as_ptr(), null()]);
static GAIN_FEATURES: Features = Features([c"audio-effect".as_ptr(), c"utility".as_ptr(), null()]);
static ARP_FEATURES: Features = Features([c"note-effect".as_ptr(), null(), null()]);

const fn descriptor(
    id: &'static CStr,
    name: &'static CStr,
    features: &'static Features,
) -> clap_plugin_descriptor {
    clap_plugin_descriptor {
        clap_version: CLAP_VERSION,
        id: id.as_ptr(),
        name: name.as_ptr(),
        vendor: c"Acme".as_ptr(),
        url: null(),
        manual_url: null(),
        support_url: null(),
        version: c"1.0".as_ptr(),
        description: c"".as_ptr(),
        features: &features.0 as *const [*const c_char; 3] as *const *const c_char,
    }
}

static DESCRIPTORS: [clap_plugin_descriptor; 3] = [
    descriptor(c"test.synth", c"Fake Synth", &SYNTH_FEATURES),
    descriptor(c"test.gain", c"Fake Gain", &GAIN_FEATURES),
    descriptor(c"test.arp", c"Fake Arp", &ARP_FEATURES),
];

static ENTRY: clap_plugin_entry = clap_plugin_entry {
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
    if CStr::from_ptr(id) == CLAP_PLUGIN_FACTORY_ID {
        (&FACTORY as *const clap_plugin_factory).cast()
    } else {
        null()
    }
}

unsafe extern "C" fn plugin_count(_: *const clap_plugin_factory) -> u32 {
    DESCRIPTORS.len() as u32
}

unsafe extern "C" fn plugin_descriptor(
    _: *const clap_plugin_factory,
    i: u32,
) -> *const clap_plugin_descriptor {
    DESCRIPTORS
        .get(i as usize)
        .map_or(null(), |d| d as *const _)
}

#[repr(C)]
struct Fake {
    plugin: clap_plugin,
    host: *const clap_host,
    synth: bool,
    level: f64,
    gain: f64,
    held: i32,
    latency: u32,
    active: bool,
    processing: bool,
}

unsafe fn fake<'a>(p: *const clap_plugin) -> &'a mut Fake {
    &mut *((*p).plugin_data as *mut Fake)
}

unsafe extern "C" fn create_plugin(
    _: *const clap_plugin_factory,
    host: *const clap_host,
    id: *const c_char,
) -> *const clap_plugin {
    let id = CStr::from_ptr(id);
    let index = match DESCRIPTORS.iter().position(|d| CStr::from_ptr(d.id) == id) {
        Some(i) => i,
        None => return null(),
    };
    let f = Box::leak(Box::new(Fake {
        plugin: clap_plugin {
            desc: &DESCRIPTORS[index],
            plugin_data: ptr::null_mut(),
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
        synth: index == 0,
        level: 0.5,
        gain: 1.0,
        held: 0,
        latency: 32,
        active: false,
        processing: false,
    }));
    f.plugin.plugin_data = (f as *mut Fake).cast();
    &f.plugin
}

unsafe extern "C" fn init(_: *const clap_plugin) -> bool {
    true
}
unsafe extern "C" fn destroy(p: *const clap_plugin) {
    let f = fake(p);
    assert!(!f.active, "destroyed while active");
    drop(Box::from_raw(f as *mut Fake));
}
unsafe extern "C" fn activate(p: *const clap_plugin, sr: f64, _: u32, max: u32) -> bool {
    assert!(sr > 0.0 && max >= 256);
    fake(p).active = true;
    true
}
unsafe extern "C" fn deactivate(p: *const clap_plugin) {
    let f = fake(p);
    assert!(!f.processing, "deactivated while processing");
    f.active = false;
}

/// Whether the host says this is its audio thread.
unsafe fn on_audio_thread(f: &Fake) -> bool {
    let get = (*f.host).get_extension.unwrap();
    let tc = get(f.host, CLAP_EXT_THREAD_CHECK.as_ptr()) as *const clap_host_thread_check;
    (*tc).is_audio_thread.unwrap()(f.host)
}

unsafe extern "C" fn start_processing(p: *const clap_plugin) -> bool {
    let f = fake(p);
    if !f.active || !on_audio_thread(f) {
        return false;
    }
    f.processing = true;
    true
}
unsafe extern "C" fn stop_processing(p: *const clap_plugin) {
    fake(p).processing = false;
}
unsafe extern "C" fn reset(p: *const clap_plugin) {
    fake(p).held = 0;
}
unsafe extern "C" fn on_main_thread(p: *const clap_plugin) {
    assert!(!on_audio_thread(fake(p)));
    MAIN_THREAD_CALLS.fetch_add(1, Ordering::Relaxed);
}

unsafe extern "C" fn process(
    p: *const clap_plugin,
    pr: *const clap_process,
) -> clap_process_status {
    let f = fake(p);
    let pr = &*pr;
    if !f.processing || !on_audio_thread(f) || (*pr.transport).tempo <= 0.0 {
        return CLAP_PROCESS_ERROR;
    }
    let events = &*pr.in_events;
    for i in 0..events.size.unwrap()(events) {
        let h = &*events.get.unwrap()(events, i);
        let e = h as *const clap_event_header;
        match h.type_ {
            CLAP_EVENT_NOTE_ON => f.held += 1,
            CLAP_EVENT_NOTE_OFF => f.held = (f.held - 1).max(0),
            CLAP_EVENT_PARAM_VALUE => {
                let pv = &*(e as *const clap_event_param_value);
                match pv.param_id {
                    3 => f.level = pv.value,
                    10 if pv.value == EDIT_IN_EDITOR => {
                        // As if the user turned the gain to 2 in the editor: the plugin tells
                        // the host, and asks for a main-thread callback.
                        f.gain = 2.0;
                        let out = &*pr.out_events;
                        let mut ev = *pv;
                        ev.value = 2.0;
                        out.try_push.unwrap()(out, &ev.header);
                        (*f.host).request_callback.unwrap()(f.host);
                    }
                    10 if pv.value == CHANGE_LATENCY => {
                        f.latency = 64;
                        (*f.host).request_restart.unwrap()(f.host);
                    }
                    10 => f.gain = pv.value,
                    _ => {}
                }
            }
            _ => {}
        }
    }
    let n = pr.frames_count as usize;
    let out: &clap_audio_buffer = &*pr.audio_outputs;
    for c in 0..out.channel_count as usize {
        let o = std::slice::from_raw_parts_mut(*out.data32.add(c), n);
        if f.synth {
            o.fill((f.level * f.held as f64) as f32);
        } else {
            let input: &clap_audio_buffer = &*pr.audio_inputs;
            let i = std::slice::from_raw_parts(*input.data32.add(c), n);
            for (o, i) in o.iter_mut().zip(i) {
                *o = i * f.gain as f32;
            }
            // The sidechain is added to the output.
            if pr.audio_inputs_count > 1 {
                let key: &clap_audio_buffer = &*pr.audio_inputs.add(1);
                let k = std::slice::from_raw_parts(*key.data32.add(c), n);
                for (o, k) in o.iter_mut().zip(k) {
                    *o += k;
                }
            }
        }
    }
    CLAP_PROCESS_CONTINUE
}

fn write(buf: &mut [c_char], s: &str) {
    for (d, b) in buf.iter_mut().zip(s.bytes().chain([0])) {
        *d = b as c_char;
    }
}

const SYNTH_PARAMS: [(clap_id, &str, u32, f64, f64, f64); 3] = [
    (3, "Level", CLAP_PARAM_IS_AUTOMATABLE, 0.0, 1.0, 0.5),
    (5, "Secret", CLAP_PARAM_IS_HIDDEN, 0.0, 1.0, 0.0),
    (
        4,
        "Wave",
        CLAP_PARAM_IS_STEPPED | CLAP_PARAM_IS_ENUM,
        0.0,
        2.0,
        0.0,
    ),
];
const GAIN_PARAMS: [(clap_id, &str, u32, f64, f64, f64); 1] =
    [(10, "Gain", CLAP_PARAM_IS_AUTOMATABLE, 0.0, 4.0, 1.0)];

unsafe fn params_of(
    p: *const clap_plugin,
) -> &'static [(clap_id, &'static str, u32, f64, f64, f64)] {
    if fake(p).synth {
        &SYNTH_PARAMS
    } else {
        &GAIN_PARAMS
    }
}

unsafe extern "C" fn params_count(p: *const clap_plugin) -> u32 {
    params_of(p).len() as u32
}
unsafe extern "C" fn params_info(
    p: *const clap_plugin,
    i: u32,
    info: *mut clap_param_info,
) -> bool {
    let Some(&(id, name, flags, min, max, default)) = params_of(p).get(i as usize) else {
        return false;
    };
    let info = &mut *info;
    info.id = id;
    info.flags = flags;
    info.cookie = ptr::null_mut();
    write(&mut info.name, name);
    write(&mut info.module, "Main");
    info.min_value = min;
    info.max_value = max;
    info.default_value = default;
    true
}
unsafe extern "C" fn params_value(_: *const clap_plugin, _: clap_id, v: *mut f64) -> bool {
    *v = 0.0;
    true
}
unsafe extern "C" fn params_to_text(
    _: *const clap_plugin,
    id: clap_id,
    value: f64,
    out: *mut c_char,
    cap: u32,
) -> bool {
    let names = ["Sine", "Saw", "Square"];
    match (id, names.get(value as usize)) {
        (4, Some(n)) => {
            write(std::slice::from_raw_parts_mut(out, cap as usize), n);
            true
        }
        _ => false,
    }
}

static PARAMS: clap_plugin_params = clap_plugin_params {
    count: Some(params_count),
    get_info: Some(params_info),
    get_value: Some(params_value),
    value_to_text: Some(params_to_text),
    text_to_value: None,
    flush: None,
};

unsafe extern "C" fn ports_count(p: *const clap_plugin, input: bool) -> u32 {
    match (input, fake(p).synth) {
        (true, true) => 0,
        // The gain's second input is a sidechain.
        (true, false) => 2,
        (false, _) => 1,
    }
}
unsafe extern "C" fn ports_get(
    p: *const clap_plugin,
    i: u32,
    input: bool,
    info: *mut clap_audio_port_info,
) -> bool {
    if i >= ports_count(p, input) {
        return false;
    }
    let info = &mut *info;
    info.id = i;
    write(&mut info.name, if i == 0 { "Main" } else { "Sidechain" });
    info.flags = if i == 0 { CLAP_AUDIO_PORT_IS_MAIN } else { 0 };
    info.channel_count = 2;
    info.port_type = null();
    info.in_place_pair = clap_sys::id::CLAP_INVALID_ID;
    true
}

static AUDIO_PORTS: clap_plugin_audio_ports = clap_plugin_audio_ports {
    count: Some(ports_count),
    get: Some(ports_get),
};

unsafe extern "C" fn latency(p: *const clap_plugin) -> u32 {
    fake(p).latency
}
static LATENCY: clap_plugin_latency = clap_plugin_latency { get: Some(latency) };

/// The fake gain's editor (feature `editor`): it parents to the host's window, registers a
/// timer, and on its first tick asks to be resized to 320×240.
#[cfg(feature = "editor")]
pub(crate) mod gui {
    use super::*;
    use clap_sys::ext::gui::{clap_host_gui, clap_plugin_gui, clap_window, CLAP_EXT_GUI};
    use clap_sys::ext::timer_support::{
        clap_host_timer_support, clap_plugin_timer_support, CLAP_EXT_TIMER_SUPPORT,
    };
    use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize};

    pub(crate) static PARENT: AtomicU64 = AtomicU64::new(0);
    pub(crate) static SIZE: AtomicU64 = AtomicU64::new(0);
    pub(crate) static TICKS: AtomicUsize = AtomicUsize::new(0);
    pub(crate) static CREATED: AtomicBool = AtomicBool::new(false);
    static TIMER: AtomicU64 = AtomicU64::new(u64::MAX);

    unsafe fn host_ext<T>(p: *const clap_plugin, id: &CStr) -> &'static T {
        let h = fake(p).host;
        &*((*h).get_extension.unwrap()(h, id.as_ptr()) as *const T)
    }

    unsafe extern "C" fn supported(
        _: *const clap_plugin,
        api: *const c_char,
        floating: bool,
    ) -> bool {
        !floating && crate::editor::API.is_some() && !api.is_null()
    }
    unsafe extern "C" fn create(p: *const clap_plugin, api: *const c_char, floating: bool) -> bool {
        assert!(supported(p, api, floating));
        let timers: &clap_host_timer_support = host_ext(p, CLAP_EXT_TIMER_SUPPORT);
        let mut id = 0;
        assert!(timers.register_timer.unwrap()(fake(p).host, 1, &mut id));
        TIMER.store(id as u64, Ordering::Relaxed);
        CREATED.store(true, Ordering::Relaxed);
        true
    }
    unsafe extern "C" fn destroy(p: *const clap_plugin) {
        let timers: &clap_host_timer_support = host_ext(p, CLAP_EXT_TIMER_SUPPORT);
        assert!(timers.unregister_timer.unwrap()(
            fake(p).host,
            TIMER.load(Ordering::Relaxed) as clap_id
        ));
        CREATED.store(false, Ordering::Relaxed);
    }
    unsafe extern "C" fn set_scale(_: *const clap_plugin, _: f64) -> bool {
        false
    }
    unsafe extern "C" fn get_size(_: *const clap_plugin, w: *mut u32, h: *mut u32) -> bool {
        *w = 300;
        *h = 200;
        true
    }
    unsafe extern "C" fn can_resize(_: *const clap_plugin) -> bool {
        true
    }
    unsafe extern "C" fn set_size(_: *const clap_plugin, w: u32, h: u32) -> bool {
        SIZE.store((w as u64) << 32 | h as u64, Ordering::Relaxed);
        true
    }
    unsafe extern "C" fn set_parent(_: *const clap_plugin, w: *const clap_window) -> bool {
        PARENT.store((*w).specific.ptr as u64, Ordering::Relaxed);
        true
    }
    unsafe extern "C" fn show(_: *const clap_plugin) -> bool {
        true
    }
    unsafe extern "C" fn on_timer(p: *const clap_plugin, id: clap_id) {
        assert_eq!(id as u64, TIMER.load(Ordering::Relaxed));
        if TICKS.fetch_add(1, Ordering::Relaxed) == 0 {
            let g: &clap_host_gui = host_ext(p, CLAP_EXT_GUI);
            assert!(g.request_resize.unwrap()(fake(p).host, 320, 240));
        }
    }

    pub(super) static GUI: clap_plugin_gui = clap_plugin_gui {
        is_api_supported: Some(supported),
        get_preferred_api: None,
        create: Some(create),
        destroy: Some(destroy),
        set_scale: Some(set_scale),
        get_size: Some(get_size),
        can_resize: Some(can_resize),
        get_resize_hints: None,
        adjust_size: None,
        set_size: Some(set_size),
        set_parent: Some(set_parent),
        set_transient: None,
        suggest_title: None,
        show: Some(show),
        hide: None,
    };
    pub(super) static TIMER_EXT: clap_plugin_timer_support = clap_plugin_timer_support {
        on_timer: Some(on_timer),
    };

    pub(super) fn ext(id: &CStr) -> *const c_void {
        if id == CLAP_EXT_GUI {
            (&GUI as *const clap_plugin_gui).cast()
        } else if id == CLAP_EXT_TIMER_SUPPORT {
            (&TIMER_EXT as *const clap_plugin_timer_support).cast()
        } else {
            null()
        }
    }
}

unsafe extern "C" fn get_extension(p: *const clap_plugin, id: *const c_char) -> *const c_void {
    let id = CStr::from_ptr(id);
    #[cfg(feature = "editor")]
    if !fake(p).synth && !gui::ext(id).is_null() {
        return gui::ext(id);
    }
    if id == CLAP_EXT_PARAMS {
        (&PARAMS as *const clap_plugin_params).cast()
    } else if id == CLAP_EXT_AUDIO_PORTS {
        (&AUDIO_PORTS as *const clap_plugin_audio_ports).cast()
    } else if id == CLAP_EXT_STATE {
        (&STATE as *const clap_plugin_state).cast()
    } else if id == CLAP_EXT_LATENCY && !fake(p).synth {
        (&LATENCY as *const clap_plugin_latency).cast()
    } else {
        null()
    }
}

/// The state is the level as 8 little-endian bytes.
unsafe extern "C" fn state_save(p: *const clap_plugin, s: *const clap_ostream) -> bool {
    let b = fake(p).level.to_le_bytes();
    (*s).write.unwrap()(s, b.as_ptr().cast(), 8) == 8
}
unsafe extern "C" fn state_load(p: *const clap_plugin, s: *const clap_istream) -> bool {
    let mut b = [0u8; 8];
    if (*s).read.unwrap()(s, b.as_mut_ptr().cast(), 8) != 8 {
        return false;
    }
    fake(p).level = f64::from_le_bytes(b);
    true
}
static STATE: clap_plugin_state = clap_plugin_state {
    save: Some(state_save),
    load: Some(state_load),
};
