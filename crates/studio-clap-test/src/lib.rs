//! A tiny CLAP plugin built in-tree, so the studio's CLAP host is tested against a real shared
//! library (`libnervess_test_clap.so` / `.dylib` / `nervess_test_clap.dll`, rename it to
//! `.clap` to install it) rather than only the in-process fakes.
//!
//! Two plugins:
//!
//! - **Test Gain** (`nervess.test.gain`, audio effect): `Gain` (0..2, modulatable), and
//!   `Latency` (0..1024 samples, stepped): the signal is delayed by that many samples, the
//!   plugin reports it through `clap.latency` and asks the host for a restart when it changes.
//!   Its state is both values.
//! - **Test Sine** (`nervess.test.sine`, instrument): a 16-voice sine per note. Notes come as
//!   CLAP or MIDI events. `Level` (0..1) and `Detune` (±12 semitones) take values and
//!   modulation, globally and per note (by note id, or key/channel); the tuning and volume note
//!   expressions work too. Voices are rendered through the host's `clap.thread-pool` when it
//!   offers one, one task per voice. A released note ends at once and is reported with a
//!   `NOTE_END` event. MIDI pitch bend (±2 semitones) and mod wheel (vibrato) work too.
//!   `clap.tail` reports 0 (no release tail); the gain's tail is its delay.
//!
//! Everything a test may want to check is observable from audio or host callbacks; nothing here
//! talks to the studio directly.

#![allow(clippy::missing_safety_doc)]

use clap_sys::audio_buffer::clap_audio_buffer;
use clap_sys::entry::clap_plugin_entry;
use clap_sys::events::{
    clap_event_header, clap_event_midi, clap_event_note, clap_event_note_expression,
    clap_event_param_mod, clap_event_param_value, clap_input_events, clap_output_events,
    CLAP_CORE_EVENT_SPACE_ID, CLAP_EVENT_MIDI, CLAP_EVENT_NOTE_CHOKE, CLAP_EVENT_NOTE_END,
    CLAP_EVENT_NOTE_EXPRESSION, CLAP_EVENT_NOTE_OFF, CLAP_EVENT_NOTE_ON, CLAP_EVENT_PARAM_MOD,
    CLAP_EVENT_PARAM_VALUE, CLAP_NOTE_EXPRESSION_TUNING, CLAP_NOTE_EXPRESSION_VOLUME,
};
use clap_sys::ext::audio_ports::{
    clap_audio_port_info, clap_plugin_audio_ports, CLAP_AUDIO_PORT_IS_MAIN, CLAP_EXT_AUDIO_PORTS,
    CLAP_PORT_STEREO,
};
use clap_sys::ext::latency::{clap_plugin_latency, CLAP_EXT_LATENCY};
use clap_sys::ext::note_ports::{
    clap_note_port_info, clap_plugin_note_ports, CLAP_EXT_NOTE_PORTS, CLAP_NOTE_DIALECT_CLAP,
    CLAP_NOTE_DIALECT_MIDI,
};
use clap_sys::ext::params::{
    clap_host_params, clap_param_info, clap_plugin_params, CLAP_EXT_PARAMS,
    CLAP_PARAM_IS_AUTOMATABLE, CLAP_PARAM_IS_AUTOMATABLE_PER_CHANNEL,
    CLAP_PARAM_IS_AUTOMATABLE_PER_KEY, CLAP_PARAM_IS_AUTOMATABLE_PER_NOTE_ID,
    CLAP_PARAM_IS_MODULATABLE, CLAP_PARAM_IS_MODULATABLE_PER_CHANNEL,
    CLAP_PARAM_IS_MODULATABLE_PER_KEY, CLAP_PARAM_IS_MODULATABLE_PER_NOTE_ID,
    CLAP_PARAM_IS_STEPPED, CLAP_PARAM_RESCAN_VALUES,
};
use clap_sys::ext::state::{clap_host_state, clap_plugin_state, CLAP_EXT_STATE};
use clap_sys::ext::tail::{clap_host_tail, clap_plugin_tail, CLAP_EXT_TAIL};
use clap_sys::ext::thread_pool::{
    clap_host_thread_pool, clap_plugin_thread_pool, CLAP_EXT_THREAD_POOL,
};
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
use std::mem::size_of;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};

pub const GAIN_ID: &str = "nervess.test.gain";
pub const SINE_ID: &str = "nervess.test.sine";

/// Parameter ids (stable: projects save them).
pub const PARAM_GAIN: clap_id = 1;
pub const PARAM_LATENCY: clap_id = 2;
pub const PARAM_LEVEL: clap_id = 10;
pub const PARAM_DETUNE: clap_id = 11;

pub const VOICES: usize = 16;
pub const MAX_LATENCY: usize = 1024;

struct Features([*const c_char; 4]);
// SAFETY: pointers to static strings.
unsafe impl Sync for Features {}

static GAIN_FEATURES: Features = Features([
    c"audio-effect".as_ptr(),
    c"utility".as_ptr(),
    c"stereo".as_ptr(),
    null(),
]);
static SINE_FEATURES: Features = Features([
    c"instrument".as_ptr(),
    c"synthesizer".as_ptr(),
    c"stereo".as_ptr(),
    null(),
]);

struct Descriptors([clap_plugin_descriptor; 2]);
// SAFETY: pointers to static strings and arrays.
unsafe impl Sync for Descriptors {}

const fn descriptor(
    id: &'static CStr,
    name: &'static CStr,
    description: &'static CStr,
    features: &'static Features,
) -> clap_plugin_descriptor {
    clap_plugin_descriptor {
        clap_version: CLAP_VERSION,
        id: id.as_ptr(),
        name: name.as_ptr(),
        vendor: c"nervess".as_ptr(),
        url: c"https://github.com/nervesscat/nervess-studio".as_ptr(),
        manual_url: null(),
        support_url: null(),
        version: c"1.0.0".as_ptr(),
        description: description.as_ptr(),
        features: &features.0 as *const [*const c_char; 4] as *const *const c_char,
    }
}

static DESCRIPTORS: Descriptors = Descriptors([
    descriptor(
        c"nervess.test.gain",
        c"Test Gain",
        c"Gain and a sample delay, for testing the CLAP host.",
        &GAIN_FEATURES,
    ),
    descriptor(
        c"nervess.test.sine",
        c"Test Sine",
        c"A sine per note, for testing the CLAP host.",
        &SINE_FEATURES,
    ),
]);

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
    DESCRIPTORS.0.len() as u32
}

unsafe extern "C" fn plugin_descriptor(
    _: *const clap_plugin_factory,
    i: u32,
) -> *const clap_plugin_descriptor {
    DESCRIPTORS
        .0
        .get(i as usize)
        .map_or(null(), |d| d as *const _)
}

#[derive(Clone, Copy, Default)]
struct Voice {
    on: bool,
    key: i16,
    channel: i16,
    note_id: i32,
    velocity: f64,
    phase: f64,
    vibrato: f64,
    /// Per-note values and modulation.
    level_mod: f64,
    detune_mod: f64,
    level_value: Option<f64>,
    detune_value: Option<f64>,
    /// Note expressions: semitones and linear gain.
    tuning: f64,
    volume: f64,
}

#[repr(C)]
struct Plug {
    plugin: clap_plugin,
    host: *const clap_host,
    sine: bool,
    sample_rate: f64,
    max_frames: usize,
    active: bool,
    processing: bool,
    // Gain.
    gain: f64,
    gain_mod: f64,
    latency: usize,
    /// Latency as last activated: the delay line runs at this until the host restarts.
    active_latency: usize,
    delay: Vec<[f32; 2]>,
    delay_at: usize,
    // Sine.
    level: f64,
    level_mod: f64,
    detune: f64,
    detune_mod: f64,
    voices: [Voice; VOICES],
    /// Voice buffers (one per voice, `max_frames` each) and the voices of the current task run.
    voice_buf: Vec<f32>,
    tasks: [usize; VOICES],
    task_frames: usize,
    pool: *const clap_host_thread_pool,
    pool_used: bool,
    /// MIDI pitch bend (semitones, ±2) and mod wheel (0..1: vibrato depth, up to ±0.5 st).
    bend: f64,
    wheel: f64,
    /// State changed since the host was last told.
    dirty: AtomicBool,
}

unsafe fn plug<'a>(p: *const clap_plugin) -> &'a mut Plug {
    &mut *((*p).plugin_data as *mut Plug)
}

unsafe fn host_ext<T>(host: *const clap_host, id: &CStr) -> *const T {
    match (*host).get_extension {
        Some(get) => get(host, id.as_ptr()) as *const T,
        None => null(),
    }
}

unsafe extern "C" fn create_plugin(
    _: *const clap_plugin_factory,
    host: *const clap_host,
    id: *const c_char,
) -> *const clap_plugin {
    if host.is_null() || id.is_null() {
        return null();
    }
    let id = CStr::from_ptr(id);
    let Some(index) = DESCRIPTORS
        .0
        .iter()
        .position(|d| CStr::from_ptr(d.id) == id)
    else {
        return null();
    };
    let p = Box::leak(Box::new(Plug {
        plugin: clap_plugin {
            desc: &DESCRIPTORS.0[index],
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
        sine: index == 1,
        sample_rate: 48_000.0,
        max_frames: 0,
        active: false,
        processing: false,
        gain: 1.0,
        gain_mod: 0.0,
        latency: 0,
        active_latency: 0,
        delay: Vec::new(),
        delay_at: 0,
        level: 0.5,
        level_mod: 0.0,
        detune: 0.0,
        detune_mod: 0.0,
        voices: [Voice::default(); VOICES],
        voice_buf: Vec::new(),
        tasks: [0; VOICES],
        task_frames: 0,
        pool: null(),
        pool_used: false,
        bend: 0.0,
        wheel: 0.0,
        dirty: AtomicBool::new(false),
    }));
    p.plugin.plugin_data = (p as *mut Plug).cast();
    &p.plugin
}

unsafe extern "C" fn init(p: *const clap_plugin) -> bool {
    let p = plug(p);
    p.pool = host_ext(p.host, CLAP_EXT_THREAD_POOL);
    true
}

unsafe extern "C" fn destroy(p: *const clap_plugin) {
    drop(Box::from_raw(plug(p) as *mut Plug));
}

unsafe extern "C" fn activate(p: *const clap_plugin, sr: f64, _min: u32, max: u32) -> bool {
    let p = plug(p);
    if sr <= 0.0 || max == 0 || p.active {
        return false;
    }
    p.sample_rate = sr;
    p.max_frames = max as usize;
    p.active_latency = p.latency;
    p.delay = vec![[0.0; 2]; MAX_LATENCY + 1];
    p.delay_at = 0;
    p.voice_buf = vec![0.0; VOICES * max as usize];
    p.active = true;
    if !p.sine {
        // The tail follows the latency the gain was activated with.
        if let Some(changed) = host_ext::<clap_host_tail>(p.host, CLAP_EXT_TAIL)
            .as_ref()
            .and_then(|t| t.changed)
        {
            changed(p.host);
        }
    }
    true
}

unsafe extern "C" fn deactivate(p: *const clap_plugin) {
    plug(p).active = false;
}

unsafe extern "C" fn start_processing(p: *const clap_plugin) -> bool {
    let p = plug(p);
    if p.active {
        p.processing = true;
    }
    p.active
}

unsafe extern "C" fn stop_processing(p: *const clap_plugin) {
    plug(p).processing = false;
}

unsafe extern "C" fn reset(p: *const clap_plugin) {
    let p = plug(p);
    p.voices = [Voice::default(); VOICES];
    p.delay.iter_mut().for_each(|s| *s = [0.0; 2]);
}

unsafe extern "C" fn on_main_thread(p: *const clap_plugin) {
    let p = plug(p);
    if p.dirty.swap(false, Ordering::AcqRel) {
        mark_dirty(p.host);
    }
}

/// Whether a per-note event addresses a voice: by note id when it has one, else by key and
/// channel (-1 = any).
fn matches(v: &Voice, note_id: i32, key: i16, channel: i16) -> bool {
    v.on && if note_id >= 0 {
        v.note_id == note_id
    } else {
        (key < 0 || v.key == key) && (channel < 0 || v.channel == channel)
    }
}

fn per_note(note_id: i32, key: i16, channel: i16) -> bool {
    note_id >= 0 || key >= 0 || channel >= 0
}

impl Plug {
    fn note_on(&mut self, note_id: i32, channel: i16, key: i16, velocity: f64) {
        let slot = self
            .voices
            .iter()
            .position(|v| !v.on)
            .unwrap_or(key as usize % VOICES);
        self.voices[slot] = Voice {
            on: true,
            key,
            channel,
            note_id,
            velocity,
            volume: 1.0,
            ..Voice::default()
        };
    }

    /// Ends the matching voices, reporting each with a `NOTE_END`.
    unsafe fn note_off(
        &mut self,
        note_id: i32,
        channel: i16,
        key: i16,
        time: u32,
        out: &clap_output_events,
    ) {
        for v in self.voices.iter_mut() {
            if matches(v, note_id, key, channel) {
                v.on = false;
                let end = clap_event_note {
                    header: clap_event_header {
                        size: size_of::<clap_event_note>() as u32,
                        time,
                        space_id: CLAP_CORE_EVENT_SPACE_ID,
                        type_: CLAP_EVENT_NOTE_END,
                        flags: 0,
                    },
                    note_id: v.note_id,
                    port_index: 0,
                    channel: v.channel,
                    key: v.key,
                    velocity: 0.0,
                };
                if let Some(push) = out.try_push {
                    push(out, &end.header);
                }
            }
        }
    }

    unsafe fn event(&mut self, h: &clap_event_header, out: &clap_output_events) {
        if h.space_id != CLAP_CORE_EVENT_SPACE_ID {
            return;
        }
        let e = h as *const clap_event_header;
        match h.type_ {
            CLAP_EVENT_NOTE_ON if self.sine => {
                let n = &*(e as *const clap_event_note);
                self.note_on(n.note_id, n.channel, n.key, n.velocity);
            }
            CLAP_EVENT_NOTE_OFF | CLAP_EVENT_NOTE_CHOKE if self.sine => {
                let n = &*(e as *const clap_event_note);
                self.note_off(n.note_id, n.channel, n.key, h.time, out);
            }
            CLAP_EVENT_MIDI if self.sine => {
                let m = &*(e as *const clap_event_midi);
                let (status, channel) = (m.data[0] & 0xF0, (m.data[0] & 0x0F) as i16);
                let key = m.data[1] as i16;
                match status {
                    0x90 if m.data[2] > 0 => {
                        self.note_on(-1, channel, key, m.data[2] as f64 / 127.0)
                    }
                    0x80 | 0x90 => self.note_off(-1, channel, key, h.time, out),
                    0xE0 => {
                        let v = (m.data[2] as i32) << 7 | m.data[1] as i32;
                        self.bend = (v - 8192) as f64 / 8192.0 * 2.0;
                    }
                    0xB0 if m.data[1] == 1 => self.wheel = m.data[2] as f64 / 127.0,
                    _ => {}
                }
            }
            CLAP_EVENT_NOTE_EXPRESSION if self.sine => {
                let x = &*(e as *const clap_event_note_expression);
                for v in self.voices.iter_mut() {
                    if matches(v, x.note_id, x.key, x.channel) {
                        match x.expression_id {
                            CLAP_NOTE_EXPRESSION_TUNING => v.tuning = x.value,
                            CLAP_NOTE_EXPRESSION_VOLUME => v.volume = x.value,
                            _ => {}
                        }
                    }
                }
            }
            CLAP_EVENT_PARAM_VALUE => {
                let pv = &*(e as *const clap_event_param_value);
                if per_note(pv.note_id, pv.key, pv.channel) {
                    for v in self.voices.iter_mut() {
                        if matches(v, pv.note_id, pv.key, pv.channel) {
                            match pv.param_id {
                                PARAM_LEVEL => v.level_value = Some(pv.value),
                                PARAM_DETUNE => v.detune_value = Some(pv.value),
                                _ => {}
                            }
                        }
                    }
                    return;
                }
                match pv.param_id {
                    PARAM_GAIN => self.gain = pv.value,
                    PARAM_LATENCY => {
                        let l = (pv.value.round().max(0.0) as usize).min(MAX_LATENCY);
                        if l != self.latency {
                            self.latency = l;
                            // The new latency takes effect when the host restarts us.
                            if let Some(restart) = (*self.host).request_restart {
                                restart(self.host);
                            }
                        }
                    }
                    PARAM_LEVEL => self.level = pv.value,
                    PARAM_DETUNE => self.detune = pv.value,
                    _ => {}
                }
                self.dirty_later();
            }
            CLAP_EVENT_PARAM_MOD => {
                let pm = &*(e as *const clap_event_param_mod);
                if per_note(pm.note_id, pm.key, pm.channel) {
                    for v in self.voices.iter_mut() {
                        if matches(v, pm.note_id, pm.key, pm.channel) {
                            match pm.param_id {
                                PARAM_LEVEL => v.level_mod = pm.amount,
                                PARAM_DETUNE => v.detune_mod = pm.amount,
                                _ => {}
                            }
                        }
                    }
                    return;
                }
                match pm.param_id {
                    PARAM_GAIN => self.gain_mod = pm.amount,
                    PARAM_LEVEL => self.level_mod = pm.amount,
                    PARAM_DETUNE => self.detune_mod = pm.amount,
                    _ => {}
                }
            }
            _ => {}
        }
    }

    /// Renders voice `v` into its own buffer, `frames` samples.
    unsafe fn render_voice(this: *mut Plug, v: usize, frames: usize) {
        let p = &*this;
        let voice = &mut *(&raw const p.voices[v]).cast_mut();
        let buf = std::slice::from_raw_parts_mut(
            p.voice_buf.as_ptr().cast_mut().add(v * p.max_frames),
            frames,
        );
        let level = (voice.level_value.unwrap_or(p.level) + p.level_mod + voice.level_mod)
            .clamp(0.0, 1.0)
            * voice.velocity
            * voice.volume;
        let semis = voice.key as f64 - 69.0
            + voice.detune_value.unwrap_or(p.detune)
            + p.detune_mod
            + voice.detune_mod
            + voice.tuning
            + p.bend;
        let inc = 440.0 * 2f64.powf(semis / 12.0) / p.sample_rate;
        let (depth, vib_inc) = (p.wheel * 0.5, 6.0 / p.sample_rate);
        for s in buf.iter_mut() {
            *s = (level * (voice.phase * std::f64::consts::TAU).sin()) as f32;
            let vib = if depth > 0.0 {
                2f64.powf(depth * (voice.vibrato * std::f64::consts::TAU).sin() / 12.0)
            } else {
                1.0
            };
            voice.phase = (voice.phase + inc * vib).fract();
            voice.vibrato = (voice.vibrato + vib_inc).fract();
        }
    }

    /// Renders `frames` samples of every sounding voice and adds them to `l` / `r`.
    unsafe fn render_sine(&mut self, l: &mut [f32], r: &mut [f32]) {
        let frames = l.len();
        let mut n = 0;
        for (i, v) in self.voices.iter().enumerate() {
            if v.on {
                self.tasks[n] = i;
                n += 1;
            }
        }
        if n == 0 {
            return;
        }
        self.task_frames = frames;
        let this: *mut Plug = self;
        let pooled = match self.pool.as_ref().and_then(|p| p.request_exec) {
            Some(exec) => exec(self.host, n as u32),
            None => false,
        };
        if pooled {
            self.pool_used = true;
        } else {
            for t in 0..n {
                Plug::render_voice(this, self.tasks[t], frames);
            }
        }
        for t in 0..n {
            let v = self.tasks[t];
            let buf = &self.voice_buf[v * self.max_frames..v * self.max_frames + frames];
            for ((a, b), s) in l.iter_mut().zip(r.iter_mut()).zip(buf) {
                *a += s;
                *b += s;
            }
        }
    }

    /// The state changed on the audio thread: tell the host from the main thread.
    unsafe fn dirty_later(&mut self) {
        self.dirty.store(true, Ordering::Release);
        if let Some(cb) = (*self.host).request_callback {
            cb(self.host);
        }
    }

    fn run_gain(&mut self, l: &mut [f32], r: &mut [f32]) {
        let g = (self.gain + self.gain_mod).clamp(0.0, 4.0) as f32;
        let len = self.delay.len();
        for (a, b) in l.iter_mut().zip(r.iter_mut()) {
            self.delay[self.delay_at] = [*a * g, *b * g];
            let read = (self.delay_at + len - self.active_latency) % len;
            [*a, *b] = self.delay[read];
            self.delay_at = (self.delay_at + 1) % len;
        }
    }
}

/// `clap.state` mark_dirty, from the main thread.
unsafe fn mark_dirty(host: *const clap_host) {
    if let Some(f) = host_ext::<clap_host_state>(host, CLAP_EXT_STATE)
        .as_ref()
        .and_then(|s| s.mark_dirty)
    {
        f(host);
    }
}

unsafe extern "C" fn process(
    p: *const clap_plugin,
    pr: *const clap_process,
) -> clap_process_status {
    let p = plug(p);
    let pr = &*pr;
    if !p.processing || pr.audio_outputs_count == 0 || pr.frames_count as usize > p.max_frames {
        return CLAP_PROCESS_ERROR;
    }
    let out_buf: &clap_audio_buffer = &*pr.audio_outputs;
    if out_buf.channel_count < 2 || out_buf.data32.is_null() {
        return CLAP_PROCESS_ERROR;
    }
    let frames = pr.frames_count as usize;
    let l = std::slice::from_raw_parts_mut(*out_buf.data32, frames);
    let r = std::slice::from_raw_parts_mut(*out_buf.data32.add(1), frames);
    if p.sine {
        l.fill(0.0);
        r.fill(0.0);
    } else {
        if pr.audio_inputs_count == 0 {
            return CLAP_PROCESS_ERROR;
        }
        let in_buf: &clap_audio_buffer = &*pr.audio_inputs;
        let il = std::slice::from_raw_parts(*in_buf.data32, frames);
        let ir = std::slice::from_raw_parts(
            *in_buf.data32.add(1.min(in_buf.channel_count as usize - 1)),
            frames,
        );
        l.copy_from_slice(il);
        r.copy_from_slice(ir);
    }
    let events: &clap_input_events = &*pr.in_events;
    let out_events: &clap_output_events = &*pr.out_events;
    let count = events.size.map_or(0, |s| s(events));
    let mut next = 0;
    let mut at = 0;
    // Sample-accurate: run up to each event's time, then apply it.
    while at < frames {
        while next < count {
            let h = &*events.get.unwrap()(events, next);
            if h.time as usize > at {
                break;
            }
            p.event(h, out_events);
            next += 1;
        }
        let until = if next < count {
            ((*events.get.unwrap()(events, next)).time as usize).clamp(at + 1, frames)
        } else {
            frames
        };
        if p.sine {
            p.render_sine(&mut l[at..until], &mut r[at..until]);
        } else {
            p.run_gain(&mut l[at..until], &mut r[at..until]);
        }
        at = until;
    }
    while next < count {
        p.event(&*events.get.unwrap()(events, next), out_events);
        next += 1;
    }
    CLAP_PROCESS_CONTINUE
}

unsafe extern "C" fn pool_exec(p: *const clap_plugin, task: u32) {
    let this: *mut Plug = plug(p);
    let t = task as usize;
    if t < VOICES {
        Plug::render_voice(this, (*this).tasks[t], (*this).task_frames);
    }
}

static THREAD_POOL: clap_plugin_thread_pool = clap_plugin_thread_pool {
    exec: Some(pool_exec),
};

fn write(buf: &mut [c_char], s: &str) {
    let n = buf.len().saturating_sub(1);
    for (d, b) in buf.iter_mut().zip(s.bytes().take(n).chain([0])) {
        *d = b as c_char;
    }
}

struct ParamSpec {
    id: clap_id,
    name: &'static str,
    module: &'static str,
    flags: u32,
    min: f64,
    max: f64,
    default: f64,
}

const POLY: u32 = CLAP_PARAM_IS_AUTOMATABLE
    | CLAP_PARAM_IS_AUTOMATABLE_PER_NOTE_ID
    | CLAP_PARAM_IS_AUTOMATABLE_PER_KEY
    | CLAP_PARAM_IS_AUTOMATABLE_PER_CHANNEL
    | CLAP_PARAM_IS_MODULATABLE
    | CLAP_PARAM_IS_MODULATABLE_PER_NOTE_ID
    | CLAP_PARAM_IS_MODULATABLE_PER_KEY
    | CLAP_PARAM_IS_MODULATABLE_PER_CHANNEL;

const GAIN_PARAMS: [ParamSpec; 2] = [
    ParamSpec {
        id: PARAM_GAIN,
        name: "Gain",
        module: "Main",
        flags: CLAP_PARAM_IS_AUTOMATABLE | CLAP_PARAM_IS_MODULATABLE,
        min: 0.0,
        max: 2.0,
        default: 1.0,
    },
    ParamSpec {
        id: PARAM_LATENCY,
        name: "Latency",
        module: "Main",
        flags: CLAP_PARAM_IS_AUTOMATABLE | CLAP_PARAM_IS_STEPPED,
        min: 0.0,
        max: MAX_LATENCY as f64,
        default: 0.0,
    },
];
const SINE_PARAMS: [ParamSpec; 2] = [
    ParamSpec {
        id: PARAM_LEVEL,
        name: "Level",
        module: "Voice",
        flags: POLY,
        min: 0.0,
        max: 1.0,
        default: 0.5,
    },
    ParamSpec {
        id: PARAM_DETUNE,
        name: "Detune",
        module: "Voice",
        flags: POLY,
        min: -12.0,
        max: 12.0,
        default: 0.0,
    },
];

unsafe fn params_of(p: *const clap_plugin) -> &'static [ParamSpec] {
    if plug(p).sine {
        &SINE_PARAMS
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
    let Some(s) = params_of(p).get(i as usize) else {
        return false;
    };
    let info = &mut *info;
    info.id = s.id;
    info.flags = s.flags;
    info.cookie = null_mut();
    write(&mut info.name, s.name);
    write(&mut info.module, s.module);
    info.min_value = s.min;
    info.max_value = s.max;
    info.default_value = s.default;
    true
}

unsafe extern "C" fn params_value(p: *const clap_plugin, id: clap_id, v: *mut f64) -> bool {
    let p = plug(p);
    *v = match id {
        PARAM_GAIN if !p.sine => p.gain,
        PARAM_LATENCY if !p.sine => p.latency as f64,
        PARAM_LEVEL if p.sine => p.level,
        PARAM_DETUNE if p.sine => p.detune,
        _ => return false,
    };
    true
}

unsafe extern "C" fn params_to_text(
    _: *const clap_plugin,
    id: clap_id,
    value: f64,
    out: *mut c_char,
    cap: u32,
) -> bool {
    let text = match id {
        PARAM_GAIN => format!("{:.1} dB", 20.0 * value.max(1e-9).log10()),
        PARAM_LATENCY => format!("{} smp", value.round()),
        PARAM_LEVEL => format!("{:.0} %", value * 100.0),
        PARAM_DETUNE => format!("{value:+.2} st"),
        _ => return false,
    };
    write(std::slice::from_raw_parts_mut(out, cap as usize), &text);
    true
}

/// Flush outside processing: values arrive with no audio to run.
unsafe extern "C" fn params_flush(
    p: *const clap_plugin,
    events: *const clap_input_events,
    out: *const clap_output_events,
) {
    let (Some(events), Some(out)) = (events.as_ref(), out.as_ref()) else {
        return;
    };
    let p = plug(p);
    for i in 0..events.size.map_or(0, |s| s(events)) {
        p.event(&*events.get.unwrap()(events, i), out);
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

unsafe extern "C" fn ports_count(p: *const clap_plugin, input: bool) -> u32 {
    if input && plug(p).sine {
        0
    } else {
        1
    }
}

unsafe extern "C" fn ports_get(
    p: *const clap_plugin,
    i: u32,
    input: bool,
    info: *mut clap_audio_port_info,
) -> bool {
    if i != 0 || (input && plug(p).sine) {
        return false;
    }
    let info = &mut *info;
    info.id = 0;
    write(&mut info.name, if input { "In" } else { "Out" });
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

unsafe extern "C" fn note_ports_count(p: *const clap_plugin, input: bool) -> u32 {
    (input && plug(p).sine) as u32
}

unsafe extern "C" fn note_ports_get(
    p: *const clap_plugin,
    i: u32,
    input: bool,
    info: *mut clap_note_port_info,
) -> bool {
    if i != 0 || !input || !plug(p).sine {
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

unsafe extern "C" fn latency_get(p: *const clap_plugin) -> u32 {
    let p = plug(p);
    if p.active {
        p.active_latency as u32
    } else {
        p.latency as u32
    }
}

static LATENCY: clap_plugin_latency = clap_plugin_latency {
    get: Some(latency_get),
};

/// The gain's delay rings on for its latency; the sine stops at once.
unsafe extern "C" fn tail_get(p: *const clap_plugin) -> u32 {
    let p = plug(p);
    if p.sine {
        0
    } else {
        p.active_latency as u32
    }
}

static TAIL: clap_plugin_tail = clap_plugin_tail {
    get: Some(tail_get),
};

/// The state: a tag byte, then the plugin's two values as little-endian f64s.
unsafe extern "C" fn state_save(p: *const clap_plugin, s: *const clap_ostream) -> bool {
    let p = plug(p);
    let (a, b) = if p.sine {
        (p.level, p.detune)
    } else {
        (p.gain, p.latency as f64)
    };
    let mut bytes = vec![if p.sine { b'S' } else { b'G' }];
    bytes.extend_from_slice(&a.to_le_bytes());
    bytes.extend_from_slice(&b.to_le_bytes());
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
    let Some(read) = (*s).read else {
        return false;
    };
    let mut bytes = [0u8; 17];
    let mut at = 0;
    while at < bytes.len() {
        let n = read(
            s,
            bytes[at..].as_mut_ptr().cast(),
            (bytes.len() - at) as u64,
        );
        if n <= 0 {
            return false;
        }
        at += n as usize;
    }
    if bytes[0] != if p.sine { b'S' } else { b'G' } {
        return false;
    }
    let a = f64::from_le_bytes(bytes[1..9].try_into().unwrap());
    let b = f64::from_le_bytes(bytes[9..17].try_into().unwrap());
    if let Some(rescan) = host_ext::<clap_host_params>(p.host, CLAP_EXT_PARAMS)
        .as_ref()
        .and_then(|h| h.rescan)
    {
        // Loading a state changes values the host shows: it should read them again.
        rescan(p.host, CLAP_PARAM_RESCAN_VALUES);
    }
    if p.sine {
        p.level = a;
        p.detune = b;
    } else {
        p.gain = a;
        let l = (b.round().max(0.0) as usize).min(MAX_LATENCY);
        if l != p.latency {
            p.latency = l;
            if let Some(restart) = (*p.host).request_restart {
                restart(p.host);
            }
        }
    }
    true
}

static STATE: clap_plugin_state = clap_plugin_state {
    save: Some(state_save),
    load: Some(state_load),
};

unsafe extern "C" fn get_extension(p: *const clap_plugin, id: *const c_char) -> *const c_void {
    if id.is_null() {
        return null();
    }
    let id = CStr::from_ptr(id);
    let sine = plug(p).sine;
    fn ext<T>(e: &'static T) -> *const c_void {
        (e as *const T).cast()
    }
    if id == CLAP_EXT_PARAMS {
        ext(&PARAMS)
    } else if id == CLAP_EXT_AUDIO_PORTS {
        ext(&AUDIO_PORTS)
    } else if id == CLAP_EXT_STATE {
        ext(&STATE)
    } else if id == CLAP_EXT_TAIL {
        ext(&TAIL)
    } else if id == CLAP_EXT_LATENCY && !sine {
        ext(&LATENCY)
    } else if id == CLAP_EXT_NOTE_PORTS && sine {
        ext(&NOTE_PORTS)
    } else if id == CLAP_EXT_THREAD_POOL && sine {
        ext(&THREAD_POOL)
    } else {
        null()
    }
}

/// Whether a plugin instance rendered voices through the host's thread pool (for tests holding
/// the raw plugin; the studio's tests observe it through the host instead).
///
/// # Safety
/// `p` is a live instance created by this library.
pub unsafe fn used_thread_pool(p: *const clap_plugin) -> bool {
    plug(p).pool_used
}
