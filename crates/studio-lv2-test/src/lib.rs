//! A tiny LV2 bundle built in-tree (the library plus `bundle/*.ttl`), so the studio's LV2 host is
//! tested against a real plugin binary rather than only its Turtle reader.
//!
//! - **Test LV2 Gain** (`urn:nervess:test:lv2:gain`, effect): `gain` (0..2) and an enumerated
//!   `polarity` (0 Normal, 10 Inverted); its latency output reports 32 samples (it does not
//!   actually delay: that is only for checking the host reads the port). With `duck` on, a
//!   stereo sidechain input turns it down by the key's level (`1 - |key|`). While its time
//!   port says the transport plays, the latency port reports the tempo instead (a test hook).
//! - **Test LV2 Sine** (`urn:nervess:test:lv2:sine`, instrument): an 8-voice sine per MIDI
//!   note at `level`. A note's pitch is worked out on the host's worker (`worker:schedule`):
//!   the voice starts when the response arrives, so a note sounds only after the host ran the
//!   job. The mod wheel sets a transposition (0..12 semitones), kept in its state
//!   (`state:interface`), not in a port.
//!
//! The C API types are declared here; this crate does not depend on the host.

#![allow(clippy::missing_safety_doc, non_camel_case_types)]

use std::ffi::{c_char, c_void, CStr};
use std::ptr::null;
use std::sync::atomic::{AtomicI32, Ordering};

pub const GAIN_URI: &str = "urn:nervess:test:lv2:gain";
pub const SINE_URI: &str = "urn:nervess:test:lv2:sine";

type LV2_Handle = *mut c_void;

#[repr(C)]
pub struct LV2_Feature {
    uri: *const c_char,
    data: *mut c_void,
}

#[repr(C)]
pub struct LV2_Descriptor {
    uri: *const c_char,
    instantiate: Option<
        unsafe extern "C" fn(
            *const LV2_Descriptor,
            f64,
            *const c_char,
            *const *const LV2_Feature,
        ) -> LV2_Handle,
    >,
    connect_port: Option<unsafe extern "C" fn(LV2_Handle, u32, *mut c_void)>,
    activate: Option<unsafe extern "C" fn(LV2_Handle)>,
    run: Option<unsafe extern "C" fn(LV2_Handle, u32)>,
    deactivate: Option<unsafe extern "C" fn(LV2_Handle)>,
    cleanup: Option<unsafe extern "C" fn(LV2_Handle)>,
    extension_data: Option<unsafe extern "C" fn(*const c_char) -> *const c_void>,
}

// SAFETY: static strings and functions only.
unsafe impl Sync for LV2_Descriptor {}

#[repr(C)]
struct LV2_URID_Map {
    handle: *mut c_void,
    map: Option<unsafe extern "C" fn(*mut c_void, *const c_char) -> u32>,
}

#[repr(C)]
struct LV2_Worker_Schedule {
    handle: *mut c_void,
    schedule_work: Option<unsafe extern "C" fn(*mut c_void, u32, *const c_void) -> u32>,
}

type Respond = unsafe extern "C" fn(*mut c_void, u32, *const c_void) -> u32;

#[repr(C)]
struct LV2_Worker_Interface {
    work: Option<unsafe extern "C" fn(LV2_Handle, Respond, *mut c_void, u32, *const c_void) -> u32>,
    work_response: Option<unsafe extern "C" fn(LV2_Handle, u32, *const c_void) -> u32>,
    end_run: Option<unsafe extern "C" fn(LV2_Handle) -> u32>,
}

type Store = unsafe extern "C" fn(*mut c_void, u32, *const c_void, usize, u32, u32) -> u32;
type Retrieve =
    unsafe extern "C" fn(*mut c_void, u32, *mut usize, *mut u32, *mut u32) -> *const c_void;

#[repr(C)]
struct LV2_State_Interface {
    save: Option<
        unsafe extern "C" fn(LV2_Handle, Store, *mut c_void, u32, *const *const LV2_Feature) -> u32,
    >,
    restore: Option<
        unsafe extern "C" fn(
            LV2_Handle,
            Retrieve,
            *mut c_void,
            u32,
            *const *const LV2_Feature,
        ) -> u32,
    >,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Atom {
    size: u32,
    type_: u32,
}

const VOICES: usize = 8;

#[derive(Clone, Copy, Default)]
struct Voice {
    on: bool,
    key: u8,
    gain: f32,
    phase: f64,
    inc: f64,
}

struct Plugin {
    sine: bool,
    sample_rate: f64,
    ports: [*mut f32; 11],
    /// URIDs for reading `time:Position` (the gain).
    time_urids: [u32; 4],
    /// The tempo while the transport plays, from the last `time:Position`.
    playing_bpm: Option<f32>,
    midi_event: u32,
    atom_int: u32,
    transpose_key: u32,
    schedule: *const LV2_Worker_Schedule,
    voices: [Voice; VOICES],
    /// Keys held since their note-on (a response for a released key starts nothing).
    gate: [bool; 128],
    transpose: AtomicI32,
}

static DESCRIPTORS: [LV2_Descriptor; 2] = [
    LV2_Descriptor {
        uri: c"urn:nervess:test:lv2:gain".as_ptr(),
        instantiate: Some(instantiate),
        connect_port: Some(connect_port),
        activate: Some(activate),
        run: Some(run),
        deactivate: Some(deactivate),
        cleanup: Some(cleanup),
        extension_data: Some(no_extension_data),
    },
    LV2_Descriptor {
        uri: c"urn:nervess:test:lv2:sine".as_ptr(),
        instantiate: Some(instantiate),
        connect_port: Some(connect_port),
        activate: Some(activate),
        run: Some(run),
        deactivate: Some(deactivate),
        cleanup: Some(cleanup),
        extension_data: Some(sine_extension_data),
    },
];

/// The entry point hosts look up.
#[no_mangle]
pub unsafe extern "C" fn lv2_descriptor(index: u32) -> *const LV2_Descriptor {
    DESCRIPTORS
        .get(index as usize)
        .map_or(null(), |d| d as *const _)
}

unsafe fn feature(features: *const *const LV2_Feature, uri: &CStr) -> *mut c_void {
    let mut f = features;
    while !f.is_null() && !(*f).is_null() {
        if CStr::from_ptr((**f).uri) == uri {
            return (**f).data;
        }
        f = f.add(1);
    }
    std::ptr::null_mut()
}

unsafe extern "C" fn instantiate(
    d: *const LV2_Descriptor,
    rate: f64,
    _bundle: *const c_char,
    features: *const *const LV2_Feature,
) -> LV2_Handle {
    let sine = d == &DESCRIPTORS[1] as *const _;
    let (mut midi_event, mut atom_int, mut transpose_key) = (0, 0, 0);
    let mut time_urids = [0u32; 4];
    let map = feature(features, c"http://lv2plug.in/ns/ext/urid#map") as *const LV2_URID_Map;
    if let Some((h, f)) = map.as_ref().and_then(|m| m.map.map(|f| (m.handle, f))) {
        time_urids = [
            f(h, c"http://lv2plug.in/ns/ext/atom#Object".as_ptr()),
            f(h, c"http://lv2plug.in/ns/ext/time#Position".as_ptr()),
            f(h, c"http://lv2plug.in/ns/ext/time#speed".as_ptr()),
            f(h, c"http://lv2plug.in/ns/ext/time#beatsPerMinute".as_ptr()),
        ];
    }
    let mut schedule = null();
    if sine {
        let map = feature(features, c"http://lv2plug.in/ns/ext/urid#map") as *const LV2_URID_Map;
        schedule = feature(features, c"http://lv2plug.in/ns/ext/worker#schedule")
            as *const LV2_Worker_Schedule;
        let Some(m) = map.as_ref().and_then(|m| m.map.map(|f| (m.handle, f))) else {
            return std::ptr::null_mut();
        };
        if schedule.is_null() {
            return std::ptr::null_mut();
        }
        midi_event = (m.1)(m.0, c"http://lv2plug.in/ns/ext/midi#MidiEvent".as_ptr());
        atom_int = (m.1)(m.0, c"http://lv2plug.in/ns/ext/atom#Int".as_ptr());
        transpose_key = (m.1)(m.0, c"urn:nervess:test:lv2#transpose".as_ptr());
    }
    Box::into_raw(Box::new(Plugin {
        sine,
        sample_rate: rate,
        ports: [std::ptr::null_mut(); 11],
        time_urids,
        playing_bpm: None,
        midi_event,
        atom_int,
        transpose_key,
        schedule,
        voices: [Voice::default(); VOICES],
        gate: [false; 128],
        transpose: AtomicI32::new(0),
    }))
    .cast()
}

unsafe fn plugin<'a>(h: LV2_Handle) -> &'a mut Plugin {
    &mut *(h as *mut Plugin)
}

unsafe extern "C" fn connect_port(h: LV2_Handle, port: u32, data: *mut c_void) {
    if let Some(p) = plugin(h).ports.get_mut(port as usize) {
        *p = data.cast();
    }
}

unsafe extern "C" fn activate(h: LV2_Handle) {
    plugin(h).voices = [Voice::default(); VOICES];
}

unsafe extern "C" fn deactivate(_: LV2_Handle) {}

unsafe extern "C" fn cleanup(h: LV2_Handle) {
    drop(Box::from_raw(h as *mut Plugin));
}

unsafe extern "C" fn run(h: LV2_Handle, n: u32) {
    let p = plugin(h);
    let n = n as usize;
    if p.sine {
        run_sine(p, n)
    } else {
        let gain = *p.ports[4];
        let sign = if *p.ports[5] >= 5.0 { -1.0 } else { 1.0 };
        let duck = *p.ports[9] > 0.5;
        for c in 0..2 {
            let i = std::slice::from_raw_parts(p.ports[c], n);
            let sc = std::slice::from_raw_parts(p.ports[c + 7], n);
            let o = std::slice::from_raw_parts_mut(p.ports[c + 2], n);
            for ((o, i), k) in o.iter_mut().zip(i).zip(sc) {
                let d = if duck { 1.0 - k.abs().min(1.0) } else { 1.0 };
                *o = i * gain * sign * d;
            }
        }
        read_time(p);
        // While the transport plays, the latency port reports the tempo it was told (a test
        // hook: it does not delay), else 32.
        *p.ports[6] = p.playing_bpm.map_or(32.0, |b| b.round());
    }
}

/// The gain's time port: the last `time:Position` object's speed and tempo.
unsafe fn read_time(p: &mut Plugin) {
    let seq = p.ports[10] as *const u8;
    if seq.is_null() || p.time_urids[0] == 0 {
        return;
    }
    let [object, position, speed_key, bpm_key] = p.time_urids;
    let total = (*(seq as *const Atom)).size as usize;
    let mut at = 8;
    while at + 16 <= total {
        let ev = seq.add(8 + at);
        let body = *(ev.add(8) as *const Atom);
        let data = ev.add(16);
        if body.type_ == object && body.size >= 8 && *(data.add(4) as *const u32) == position {
            let (mut speed, mut bpm) = (0.0f32, 120.0f32);
            let mut q = 8;
            while q + 16 <= body.size as usize {
                let key = *(data.add(q) as *const u32);
                let size = *(data.add(q + 8) as *const u32) as usize;
                let v = *(data.add(q + 16) as *const f32);
                if key == speed_key {
                    speed = v;
                } else if key == bpm_key {
                    bpm = v;
                }
                q += 16 + size.div_ceil(8) * 8;
            }
            p.playing_bpm = (speed > 0.0).then_some(bpm);
        }
        at += (16 + body.size as usize).div_ceil(8) * 8;
    }
}

unsafe fn run_sine(p: &mut Plugin, n: usize) {
    // The MIDI sequence: an atom header, the sequence body (unit, pad), then events.
    let seq = p.ports[0] as *const u8;
    let total = (*(seq as *const Atom)).size as usize;
    let mut at = 8;
    while at + 16 <= total {
        let ev = seq.add(8 + at);
        let body = *(ev.add(8) as *const Atom);
        if body.type_ == p.midi_event && body.size >= 2 {
            let d = std::slice::from_raw_parts(ev.add(16), body.size as usize);
            let status = d[0] & 0xF0;
            let key = d[1] & 0x7F;
            let vel = d.get(2).copied().unwrap_or(0);
            match status {
                0x90 if vel > 0 => {
                    p.gate[key as usize] = true;
                    let s = &*p.schedule;
                    let msg = [key, vel];
                    (s.schedule_work.unwrap())(s.handle, 2, msg.as_ptr().cast());
                }
                0x80 | 0x90 => {
                    p.gate[key as usize] = false;
                    for v in p.voices.iter_mut() {
                        if v.on && v.key == key {
                            v.on = false;
                        }
                    }
                }
                0xB0 if key == 1 => {
                    let t = (vel as f32 / 127.0 * 12.0).round() as i32;
                    p.transpose.store(t, Ordering::Relaxed);
                }
                _ => {}
            }
        }
        at += (16 + body.size as usize).div_ceil(8) * 8;
    }
    let level = *p.ports[3];
    let l = std::slice::from_raw_parts_mut(p.ports[1], n);
    let r = std::slice::from_raw_parts_mut(p.ports[2], n);
    l.fill(0.0);
    for v in p.voices.iter_mut().filter(|v| v.on) {
        for s in l.iter_mut() {
            *s += (v.gain * level) * (v.phase * std::f64::consts::TAU).sin() as f32;
            v.phase = (v.phase + v.inc).fract();
        }
    }
    r.copy_from_slice(l);
}

/// Worker thread: a note's pitch, from its key and the transposition.
unsafe extern "C" fn work(
    h: LV2_Handle,
    respond: Respond,
    handle: *mut c_void,
    size: u32,
    data: *const c_void,
) -> u32 {
    let p = plugin(h);
    if size != 2 {
        return 1;
    }
    let d = std::slice::from_raw_parts(data as *const u8, 2);
    let semis = d[0] as f64 + p.transpose.load(Ordering::Relaxed) as f64 - 69.0;
    let inc = 440.0 * 2f64.powf(semis / 12.0) / p.sample_rate;
    let mut msg = [0u8; 10];
    msg[0] = d[0];
    msg[1] = d[1];
    msg[2..].copy_from_slice(&inc.to_le_bytes());
    respond(handle, 10, msg.as_ptr().cast())
}

/// Audio thread, after `run`: the voice starts.
unsafe extern "C" fn work_response(h: LV2_Handle, size: u32, data: *const c_void) -> u32 {
    let p = plugin(h);
    if size != 10 {
        return 1;
    }
    let d = std::slice::from_raw_parts(data as *const u8, 10);
    let key = d[0];
    if !p.gate[key as usize] {
        return 0;
    }
    let inc = f64::from_le_bytes(d[2..10].try_into().unwrap());
    let slot = p.voices.iter().position(|v| !v.on).unwrap_or(0);
    p.voices[slot] = Voice {
        on: true,
        key,
        gain: d[1] as f32 / 127.0,
        phase: 0.0,
        inc,
    };
    0
}

unsafe extern "C" fn end_run(_: LV2_Handle) -> u32 {
    0
}

static WORKER: LV2_Worker_Interface = LV2_Worker_Interface {
    work: Some(work),
    work_response: Some(work_response),
    end_run: Some(end_run),
};

unsafe extern "C" fn save(
    h: LV2_Handle,
    store: Store,
    handle: *mut c_void,
    _flags: u32,
    _: *const *const LV2_Feature,
) -> u32 {
    let p = plugin(h);
    let t = p.transpose.load(Ordering::Relaxed);
    store(
        handle,
        p.transpose_key,
        (&t as *const i32).cast(),
        4,
        p.atom_int,
        1 | 2,
    )
}

unsafe extern "C" fn restore(
    h: LV2_Handle,
    retrieve: Retrieve,
    handle: *mut c_void,
    _flags: u32,
    _: *const *const LV2_Feature,
) -> u32 {
    let p = plugin(h);
    let (mut size, mut type_, mut flags) = (0usize, 0u32, 0u32);
    let v = retrieve(handle, p.transpose_key, &mut size, &mut type_, &mut flags);
    if v.is_null() || size != 4 || type_ != p.atom_int {
        return 5;
    }
    p.transpose.store(*(v as *const i32), Ordering::Relaxed);
    0
}

static STATE: LV2_State_Interface = LV2_State_Interface {
    save: Some(save),
    restore: Some(restore),
};

unsafe extern "C" fn no_extension_data(_: *const c_char) -> *const c_void {
    null()
}

unsafe extern "C" fn sine_extension_data(uri: *const c_char) -> *const c_void {
    match CStr::from_ptr(uri).to_bytes() {
        b"http://lv2plug.in/ns/ext/worker#interface" => {
            (&WORKER as *const LV2_Worker_Interface).cast()
        }
        b"http://lv2plug.in/ns/ext/state#interface" => {
            (&STATE as *const LV2_State_Interface).cast()
        }
        _ => null(),
    }
}

/// The bundle's Turtle files, `(file name, contents)`; `BINARY` in the manifest stands for the
/// library's file name.
pub const BUNDLE: [(&str, &str); 2] = [
    ("manifest.ttl", include_str!("../bundle/manifest.ttl")),
    ("plugins.ttl", include_str!("../bundle/plugins.ttl")),
];
