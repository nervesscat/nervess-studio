//! An LV2 plugin running as a studio device: the library and descriptor, the features handed to
//! the instance, its port buffers (allocated once, connected before activation), MIDI written
//! into its atom sequence, state through `state:interface`, and the device traits on top.
//!
//! Nothing on the audio path allocates: control values are written into their port cells, MIDI
//! events into a preallocated sequence buffer (excess events are dropped), and blocks longer
//! than [`MAX_FRAMES`] are run in pieces.

use super::ffi::*;
use super::urid::{self, urid, urid_str};
use super::worker::Worker;
use super::{PluginSpec, PortKind, PortSpec, LV2};
use crate::live::{self, main_thread, Control, Registration, Shared};
use crate::state::{decode, encode, STATE_KEY};
use std::collections::HashMap;
use std::ffi::{c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use studio_device::{DeviceInfo, Effect, Instrument, Preset};

/// Most frames handed to the plugin in one `run`.
pub(crate) const MAX_FRAMES: usize = 1024;
/// Bytes of an atom sequence buffer (unless a port asks for more).
const ATOM_BYTES: usize = 8192;

/// Loaded binaries, never unloaded (plugins keep statics and threads).
static LOADED: OnceLock<Mutex<HashMap<PathBuf, usize>>> = OnceLock::new();

fn descriptor_fn(binary: &Path) -> Result<DescriptorFn, String> {
    let loaded = LOADED.get_or_init(Default::default);
    let mut loaded = loaded.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(f) = loaded.get(binary) {
        // SAFETY: stored from a `DescriptorFn` below.
        return Ok(unsafe { std::mem::transmute::<usize, DescriptorFn>(*f) });
    }
    // SAFETY: loading a plugin runs its initialisers; that is what hosting a plugin means.
    let lib = unsafe { crate::clap::open_library(binary) }?;
    let f: DescriptorFn = unsafe {
        *lib.get::<DescriptorFn>(b"lv2_descriptor\0")
            .map_err(|e| format!("not an LV2 plugin binary: {e}"))?
    };
    std::mem::forget(lib);
    loaded.insert(binary.to_path_buf(), f as usize);
    Ok(f)
}

fn find_descriptor(binary: &Path, uri: &str) -> Result<&'static LV2_Descriptor, String> {
    let get = descriptor_fn(binary)?;
    for i in 0..4096 {
        // SAFETY: descriptors are static data of the loaded library.
        let Some(d) = (unsafe { get(i).as_ref() }) else {
            break;
        };
        if !d.uri.is_null() && unsafe { CStr::from_ptr(d.uri) }.to_bytes() == uri.as_bytes() {
            return Ok(d);
        }
    }
    Err(format!("{} has no plugin {uri}", binary.display()))
}

/// The features one instance gets, kept alive (and in place) as long as it lives.
struct Features {
    _values: Box<[i32; 4]>,
    _rate: Box<f32>,
    _options: Box<[LV2_Options_Option]>,
    _list: Box<[LV2_Feature]>,
    ptrs: Box<[*const LV2_Feature]>,
    worker: Box<Worker>,
}

impl Features {
    fn new(sample_rate: f32) -> Features {
        let int = urid_str("http://lv2plug.in/ns/ext/atom#Int");
        let float = urid_str("http://lv2plug.in/ns/ext/atom#Float");
        let values = Box::new([1, MAX_FRAMES as i32, MAX_FRAMES as i32, ATOM_BYTES as i32]);
        let rate = Box::new(sample_rate);
        let opt = |key: &str, type_: u32, value: *const c_void| LV2_Options_Option {
            context: LV2_OPTIONS_INSTANCE,
            subject: 0,
            key: urid_str(key),
            size: 4,
            type_,
            value,
        };
        let bs = "http://lv2plug.in/ns/ext/buf-size#";
        let options: Box<[LV2_Options_Option]> = vec![
            opt(
                &format!("{bs}minBlockLength"),
                int,
                (&values[0] as *const i32).cast(),
            ),
            opt(
                &format!("{bs}maxBlockLength"),
                int,
                (&values[1] as *const i32).cast(),
            ),
            opt(
                &format!("{bs}nominalBlockLength"),
                int,
                (&values[2] as *const i32).cast(),
            ),
            opt(
                &format!("{bs}sequenceSize"),
                int,
                (&values[3] as *const i32).cast(),
            ),
            opt(
                "http://lv2plug.in/ns/ext/parameters#sampleRate",
                float,
                (&*rate as *const f32).cast(),
            ),
            LV2_Options_Option {
                context: 0,
                subject: 0,
                key: 0,
                size: 0,
                type_: 0,
                value: std::ptr::null(),
            },
        ]
        .into_boxed_slice();
        let mut worker = Worker::new();
        let feature = |uri: &'static CStr, data: *const c_void| LV2_Feature {
            uri: uri.as_ptr(),
            data: data.cast_mut(),
        };
        let list: Box<[LV2_Feature]> = vec![
            feature(
                URID_MAP,
                (&urid::FEATURES.map as *const LV2_URID_Map).cast(),
            ),
            feature(
                URID_UNMAP,
                (&urid::FEATURES.unmap as *const LV2_URID_Unmap).cast(),
            ),
            feature(OPTIONS, options.as_ptr().cast()),
            feature(BOUNDED_BLOCK, std::ptr::null()),
            feature(
                WORKER_SCHEDULE,
                (&mut worker.schedule as *mut LV2_Worker_Schedule).cast(),
            ),
        ]
        .into_boxed_slice();
        let ptrs: Box<[*const LV2_Feature]> = list
            .iter()
            .map(|f| f as *const LV2_Feature)
            .chain([std::ptr::null()])
            .collect();
        Features {
            _values: values,
            _rate: rate,
            _options: options,
            _list: list,
            ptrs,
            worker,
        }
    }
}

/// One instantiated plugin.
pub(crate) struct Instance {
    desc: &'static LV2_Descriptor,
    handle: LV2_Handle,
    features: Features,
    state: *const LV2_State_Interface,
    active: AtomicBool,
}

// SAFETY: LV2 threading classes are kept: `run` from the device's audio thread, instantiation
// and state calls under `live::main_thread`.
unsafe impl Send for Instance {}
unsafe impl Sync for Instance {}

impl Instance {
    fn new(spec: &PluginSpec, sample_rate: f32) -> Result<Instance, String> {
        let desc = find_descriptor(&spec.binary, &spec.uri)?;
        let instantiate = desc.instantiate.ok_or("plugin has no instantiate")?;
        let features = Features::new(sample_rate);
        let mut bundle = spec.bundle.to_string_lossy().into_owned();
        if !bundle.ends_with(std::path::MAIN_SEPARATOR) {
            bundle.push(std::path::MAIN_SEPARATOR);
        }
        let bundle = CString::new(bundle).map_err(|e| e.to_string())?;
        // SAFETY: the features outlive the instance (both owned by it).
        let handle = unsafe {
            instantiate(
                desc,
                sample_rate as f64,
                bundle.as_ptr(),
                features.ptrs.as_ptr(),
            )
        };
        if handle.is_null() {
            return Err(format!("{}: instantiate failed", spec.name));
        }
        let ext = |uri: &CStr| match desc.extension_data {
            Some(f) => unsafe { f(uri.as_ptr()) },
            None => std::ptr::null(),
        };
        features.worker.attach(handle, ext(WORKER_INTERFACE).cast());
        Ok(Instance {
            desc,
            handle,
            state: ext(STATE_INTERFACE).cast(),
            features,
            active: AtomicBool::new(false),
        })
    }

    fn connect(&self, port: u32, data: *mut c_void) {
        if let Some(c) = self.desc.connect_port {
            unsafe { c(self.handle, port, data) };
        }
    }

    fn activate(&self) {
        if let Some(a) = self.desc.activate {
            unsafe { a(self.handle) };
        }
        self.active.store(true, Ordering::Release);
    }

    fn run(&self, frames: u32) {
        if let Some(run) = self.desc.run {
            let w = &self.features.worker;
            w.running.store(true, Ordering::Release);
            unsafe { run(self.handle, frames) };
            w.running.store(false, Ordering::Release);
            w.deliver();
        }
    }

    /// The plugin's state, serialised; `None` without `state:interface`. Main thread.
    fn save(&self) -> Option<Vec<u8>> {
        let save = unsafe { self.state.as_ref() }?.save?;
        let mut entries: Vec<(u32, u32, u32, Vec<u8>)> = Vec::new();
        let status = unsafe {
            save(
                self.handle,
                store,
                (&mut entries as *mut Vec<(u32, u32, u32, Vec<u8>)>).cast(),
                LV2_STATE_IS_POD | LV2_STATE_IS_PORTABLE,
                self.features.ptrs.as_ptr(),
            )
        };
        (status == LV2_STATE_SUCCESS).then(|| serialise(&entries))
    }

    /// Restores a state from [`Instance::save`]. Main thread.
    fn restore(&self, bytes: &[u8]) -> bool {
        let Some(restore) = unsafe { self.state.as_ref() }.and_then(|s| s.restore) else {
            return false;
        };
        let Some(entries) = deserialise(bytes) else {
            return false;
        };
        let status = unsafe {
            restore(
                self.handle,
                retrieve,
                (&entries as *const Vec<(u32, u32, u32, Vec<u8>)>)
                    .cast_mut()
                    .cast(),
                0,
                self.features.ptrs.as_ptr(),
            )
        };
        status == LV2_STATE_SUCCESS
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        main_thread(|| unsafe {
            if self.active.swap(false, Ordering::AcqRel) {
                if let Some(d) = self.desc.deactivate {
                    d(self.handle);
                }
            }
            if let Some(c) = self.desc.cleanup {
                c(self.handle);
            }
        });
    }
}

unsafe extern "C" fn store(
    handle: *mut c_void,
    key: u32,
    value: *const c_void,
    size: usize,
    type_: u32,
    flags: u32,
) -> LV2_State_Status {
    let Some(entries) = (handle as *mut Vec<(u32, u32, u32, Vec<u8>)>).as_mut() else {
        return LV2_STATE_ERR_UNKNOWN;
    };
    let bytes = if value.is_null() || size == 0 {
        Vec::new()
    } else {
        std::slice::from_raw_parts(value.cast::<u8>(), size).to_vec()
    };
    entries.retain(|e| e.0 != key);
    entries.push((key, type_, flags, bytes));
    LV2_STATE_SUCCESS
}

unsafe extern "C" fn retrieve(
    handle: *mut c_void,
    key: u32,
    size: *mut usize,
    type_: *mut u32,
    flags: *mut u32,
) -> *const c_void {
    let Some(entries) = (handle as *const Vec<(u32, u32, u32, Vec<u8>)>).as_ref() else {
        return std::ptr::null();
    };
    let Some(e) = entries.iter().find(|e| e.0 == key) else {
        return std::ptr::null();
    };
    if !size.is_null() {
        *size = e.3.len();
    }
    if !type_.is_null() {
        *type_ = e.1;
    }
    if !flags.is_null() {
        *flags = e.2;
    }
    e.3.as_ptr().cast()
}

const MAGIC: &[u8; 4] = b"NLV2";

fn put_str(out: &mut Vec<u8>, s: &[u8]) {
    out.extend_from_slice(&(s.len() as u32).to_le_bytes());
    out.extend_from_slice(s);
}

/// Keys and types are saved as URIs, so a state reloads in another process.
fn serialise(entries: &[(u32, u32, u32, Vec<u8>)]) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    let mut sorted: Vec<_> = entries.iter().collect();
    sorted.sort_by_key(|e| urid::uri(e.0).map(|u| u.to_bytes().to_vec()));
    for (key, type_, flags, value) in sorted {
        put_str(&mut out, urid::uri(*key).map_or(&[][..], |u| u.to_bytes()));
        put_str(
            &mut out,
            urid::uri(*type_).map_or(&[][..], |u| u.to_bytes()),
        );
        out.extend_from_slice(&flags.to_le_bytes());
        put_str(&mut out, value);
    }
    out
}

fn deserialise(bytes: &[u8]) -> Option<Vec<(u32, u32, u32, Vec<u8>)>> {
    let mut at = 0;
    let mut take = |n: usize| -> Option<&[u8]> {
        let s = bytes.get(at..at + n)?;
        at += n;
        Some(s)
    };
    if take(4)? != MAGIC {
        return None;
    }
    let u32_of = |b: &[u8]| u32::from_le_bytes(b.try_into().unwrap());
    let n = u32_of(take(4)?);
    let mut out = Vec::new();
    for _ in 0..n {
        let len = u32_of(take(4)?) as usize;
        let key = CString::new(take(len)?).ok()?;
        let len = u32_of(take(4)?) as usize;
        let type_ = CString::new(take(len)?).ok()?;
        let flags = u32_of(take(4)?);
        let len = u32_of(take(4)?) as usize;
        let value = take(len)?.to_vec();
        out.push((urid(&key), urid(&type_), flags, value));
    }
    Some(out)
}

/// An atom sequence port buffer, 8-byte aligned.
struct AtomBuf {
    data: Box<[u64]>,
}

impl AtomBuf {
    fn new(bytes: usize) -> AtomBuf {
        AtomBuf {
            data: vec![0u64; bytes.max(ATOM_BYTES).div_ceil(8)].into_boxed_slice(),
        }
    }

    fn bytes(&self) -> usize {
        self.data.len() * 8
    }

    fn seq(&mut self) -> &mut LV2_Atom_Sequence {
        // SAFETY: the buffer is at least 16 bytes and 8-aligned.
        unsafe { &mut *(self.data.as_mut_ptr() as *mut LV2_Atom_Sequence) }
    }

    fn ptr(&mut self) -> *mut c_void {
        self.data.as_mut_ptr().cast()
    }

    /// An empty input sequence.
    fn clear_input(&mut self, sequence: u32) {
        let s = self.seq();
        s.atom = LV2_Atom {
            size: 8,
            type_: sequence,
        };
        s.body = LV2_Atom_Sequence_Body { unit: 0, pad: 0 };
    }

    /// An output sequence the plugin may fill: its capacity as a chunk.
    fn clear_output(&mut self, chunk: u32) {
        let cap = (self.bytes() - 8) as u32;
        let s = self.seq();
        s.atom = LV2_Atom {
            size: cap,
            type_: chunk,
        };
    }

    /// Appends an event to an input sequence; false when full.
    fn push(&mut self, frames: i64, type_: u32, body: &[u8]) -> bool {
        let used = 8 + self.seq().atom.size as usize;
        let need = (16 + body.len()).div_ceil(8) * 8;
        if used + need > self.bytes() {
            return false;
        }
        // SAFETY: in bounds (checked above); events are 8-aligned.
        unsafe {
            let base = (self.data.as_mut_ptr() as *mut u8).add(used);
            *(base as *mut LV2_Atom_Event) = LV2_Atom_Event {
                frames,
                body: LV2_Atom {
                    size: body.len() as u32,
                    type_,
                },
            };
            std::ptr::copy_nonoverlapping(body.as_ptr(), base.add(16), body.len());
        }
        self.seq().atom.size += need as u32;
        true
    }
}

/// The control side of an LV2 instance: runs worker jobs and saves state.
struct Lv2Control {
    instance: Arc<Instance>,
}

impl Control for Lv2Control {
    fn idle(&mut self, _: &Shared) {
        self.instance.features.worker.work();
    }

    fn studio_value(&self, _: u32, raw: f64) -> f32 {
        raw as f32
    }

    fn save(&mut self) -> Vec<(String, String)> {
        self.instance
            .save()
            .map(|b| vec![(STATE_KEY.to_string(), encode(&b))])
            .unwrap_or_default()
    }
}

struct Param {
    symbol: &'static str,
    spec: PortSpec,
}

pub(crate) struct Processor {
    /// First, so the control side lets go before the instance is cleaned up.
    _registration: Registration,
    shared: Arc<Shared>,
    instance: Arc<Instance>,
    info: &'static DeviceInfo,
    /// By symbol, sorted.
    params: Vec<Param>,
    /// Control port cells, by port index.
    controls: Box<[f32]>,
    audio_in: Vec<Box<[f32]>>,
    audio_out: Vec<Box<[f32]>>,
    /// Main left/right ports among `audio_in` / `audio_out` (see `PluginSpec::main_audio`).
    main_in: [Option<usize>; 2],
    main_out: [Option<usize>; 2],
    /// Sidechain inputs among `audio_in` (see `PluginSpec::sidechain`).
    side_in: Vec<usize>,
    _other: Vec<Box<[f32]>>,
    atom_in: Vec<AtomBuf>,
    atom_out: Vec<AtomBuf>,
    /// Which of `atom_in` takes MIDI.
    midi: Option<usize>,
    latency_port: Option<usize>,
    held: [bool; 128],
    sequence: u32,
    chunk: u32,
    midi_event: u32,
    /// Which of `atom_in` takes `time:Position`, and the URIDs for writing one.
    time_port: Option<usize>,
    time: TimeUrids,
    tempo: f32,
    sample_rate: f64,
    /// Where the transport is for the coming block (`None`: stopped).
    position: Option<f64>,
    /// Effects are told the position only while playing: whether they were this block.
    position_given: bool,
    /// What the plugin was last told: (tempo, playing), to send again only on change while
    /// stopped.
    told: Option<(f32, bool)>,
    /// The state last loaded from or handed to the project, to report only changes.
    state: Option<Vec<u8>>,
}

// SAFETY: see `Instance`; the buffers it points into are owned here.
unsafe impl Send for Processor {}

impl Processor {
    /// Instantiates and activates the plugin, connecting every port, and registers it with the
    /// control side under `tag`. Main thread.
    pub fn new(
        spec: PluginSpec,
        info: &'static DeviceInfo,
        sample_rate: f32,
        tag: u64,
    ) -> Result<Processor, String> {
        if !spec.missing.is_empty() {
            return Err(format!("{} needs {}", spec.name, spec.missing.join(", ")));
        }
        if spec.audio(false).next().is_none() {
            return Err(format!("{} has no audio output", spec.name));
        }
        main_thread(|| Self::new_main(spec, info, sample_rate, tag))
    }

    fn new_main(
        spec: PluginSpec,
        info: &'static DeviceInfo,
        sample_rate: f32,
        tag: u64,
    ) -> Result<Processor, String> {
        let instance = Arc::new(Instance::new(&spec, sample_rate)?);
        let ports = spec.ports.iter().map(|p| p.index + 1).max().unwrap_or(0);
        let mut controls = vec![0.0f32; ports as usize].into_boxed_slice();
        let (mut audio_in, mut audio_out, mut other) = (Vec::new(), Vec::new(), Vec::new());
        let (mut atom_in, mut atom_out, mut midi, mut latency_port) =
            (Vec::new(), Vec::new(), None, None);
        let lv2 = |s: &str| format!("{LV2}{s}");
        for p in &spec.ports {
            let i = p.index as usize;
            match p.kind {
                PortKind::Control => {
                    controls[i] = match p.designation.as_deref() {
                        Some(d) if d == lv2("enabled") => 1.0,
                        Some(d) if d == lv2("freeWheeling") => 0.0,
                        Some(d) if d == lv2("sampleRate") => sample_rate,
                        _ => p.default,
                    };
                    if p.latency && latency_port.is_none() {
                        latency_port = Some(i);
                    }
                }
                PortKind::Audio => {
                    let buf = vec![0.0f32; MAX_FRAMES].into_boxed_slice();
                    if p.input {
                        audio_in.push(buf);
                    } else {
                        audio_out.push(buf);
                    }
                }
                PortKind::Atom { midi: is_midi } => {
                    let buf = AtomBuf::new(p.min_size);
                    if p.input {
                        if is_midi && midi.is_none() {
                            midi = Some(atom_in.len());
                        }
                        atom_in.push(buf);
                    } else {
                        atom_out.push(buf);
                    }
                }
                PortKind::Cv | PortKind::Other => {
                    other.push(vec![0.0f32; MAX_FRAMES.max(ATOM_BYTES / 4)].into_boxed_slice())
                }
            }
        }
        // Connect in a second pass, once every buffer is in place.
        let (mut ai, mut ao, mut ot, mut ti, mut to) = (0, 0, 0, 0, 0);
        for p in &spec.ports {
            let ptr: *mut c_void = match p.kind {
                PortKind::Control => (&mut controls[p.index as usize] as *mut f32).cast(),
                PortKind::Audio if p.input => {
                    ai += 1;
                    audio_in[ai - 1].as_mut_ptr().cast()
                }
                PortKind::Audio => {
                    ao += 1;
                    audio_out[ao - 1].as_mut_ptr().cast()
                }
                PortKind::Atom { .. } if p.input => {
                    ti += 1;
                    atom_in[ti - 1].ptr()
                }
                PortKind::Atom { .. } => {
                    to += 1;
                    atom_out[to - 1].ptr()
                }
                PortKind::Cv | PortKind::Other => {
                    ot += 1;
                    other[ot - 1].as_mut_ptr().cast()
                }
            };
            instance.connect(p.index, ptr);
        }
        let sequence = urid_str("http://lv2plug.in/ns/ext/atom#Sequence");
        let chunk = urid_str("http://lv2plug.in/ns/ext/atom#Chunk");
        for a in &mut atom_in {
            a.clear_input(sequence);
        }
        for a in &mut atom_out {
            a.clear_output(chunk);
        }
        instance.activate();
        let mut params: Vec<Param> = spec
            .ports
            .iter()
            .filter(|p| p.is_param())
            .filter_map(|p| {
                let symbol = info.params.iter().find(|q| q.id == p.symbol)?.id;
                Some(Param {
                    symbol,
                    spec: p.clone(),
                })
            })
            .collect();
        params.sort_by(|a, b| a.symbol.cmp(b.symbol));
        let shared = Shared::new(tag, info.kind, 0, Vec::new());
        let registration = live::register(
            shared.clone(),
            Box::new(Lv2Control {
                instance: instance.clone(),
            }),
        );
        Ok(Processor {
            _registration: registration,
            shared,
            instance,
            info,
            params,
            controls,
            side_in: spec.sidechain(),
            main_in: spec.main_audio(true),
            main_out: spec.main_audio(false),
            audio_in,
            audio_out,
            _other: other,
            atom_in,
            atom_out,
            midi,
            latency_port,
            held: [false; 128],
            sequence,
            chunk,
            midi_event: urid_str(super::MIDI_EVENT),
            time_port: spec
                .ports
                .iter()
                .filter(|p| matches!(p.kind, PortKind::Atom { .. }) && p.input)
                .position(|p| p.time),
            time: TimeUrids::new(),
            tempo: 120.0,
            sample_rate: sample_rate as f64,
            position: None,
            position_given: false,
            told: None,
            state: None,
        })
    }

    fn set_param(&mut self, id: &str, value: f32) {
        if !value.is_finite() {
            return;
        }
        if let Ok(i) = self.params.binary_search_by(|p| p.symbol.cmp(id)) {
            let p = &self.params[i];
            self.controls[p.spec.index as usize] = p.spec.port_value(value);
        }
    }

    /// Writes the transport into the time port for the coming block: every block while
    /// playing, and on a change of tempo or of playing while stopped.
    fn send_time(&mut self) {
        let Some(port) = self.time_port else {
            return;
        };
        let playing = self.position.is_some();
        if !playing && self.told == Some((self.tempo, false)) {
            return;
        }
        self.told = Some((self.tempo, playing));
        let beats = self.position.unwrap_or(0.0).max(0.0);
        let t = &self.time;
        let mut body = [0u8; 256];
        let n = position_object(t, self.tempo, playing, beats, &mut body);
        self.atom_in[port].push(0, t.object, &body[..n]);
    }

    fn midi(&mut self, data: [u8; 3]) {
        if let Some(i) = self.midi {
            let t = self.midi_event;
            self.atom_in[i].push(0, t, &data);
        }
    }

    fn note(&mut self, pitch: u8, velocity: f32, on: bool) {
        let key = pitch.min(127);
        self.held[key as usize] = on;
        if on {
            let vel = ((velocity.clamp(0.0, 1.0) * 127.0).round() as u8).max(1);
            self.midi([0x90, key, vel]);
        } else {
            self.midi([0x80, key, 0]);
        }
    }

    fn all_notes_off(&mut self) {
        for k in 0..128u8 {
            if self.held[k as usize] {
                self.note(k, 0.0, false);
            }
        }
    }

    fn run(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        add: bool,
        key: Option<(&[f32], &[f32])>,
    ) {
        let frames = left.len().min(right.len());
        self.run_block_start();
        let mut at = 0;
        while at < frames {
            let n = (frames - at).min(MAX_FRAMES);
            if at > 0 {
                // A long block's later pieces: the transport has moved on.
                if let Some(b) = self.position.as_mut() {
                    *b += MAX_FRAMES as f64 / self.sample_rate * self.tempo as f64 / 60.0;
                }
                if self.position.is_some() {
                    self.send_time();
                }
            }
            let key = key.map(|(l, r)| (key_part(l, at, n), key_part(r, at, n)));
            self.run_chunk(&mut left[at..at + n], &mut right[at..at + n], add, key);
            at += n;
        }
    }

    /// Fills the sidechain inputs from `key` (silence without one).
    fn fill_sidechain(&mut self, key: Option<(&[f32], &[f32])>, n: usize) {
        let (kl, kr) = key.unwrap_or((&[], &[]));
        let at = |k: &[f32], i: usize| k.get(i).copied().unwrap_or(0.0);
        match self.side_in[..] {
            [l, r, ..] => {
                for i in 0..n {
                    self.audio_in[l][i] = at(kl, i);
                    self.audio_in[r][i] = at(kr, i);
                }
            }
            [m] => {
                for i in 0..n {
                    self.audio_in[m][i] = 0.5 * (at(kl, i) + at(kr, i));
                }
            }
            [] => {}
        }
    }

    /// Effects hear the position only while playing: no position this block means stopped.
    fn effect_block(&mut self) {
        if !std::mem::take(&mut self.position_given) {
            self.position = None;
        }
    }

    fn run_block_start(&mut self) {
        self.send_time();
    }

    fn run_chunk(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        add: bool,
        key: Option<(&[f32], &[f32])>,
    ) {
        let n = left.len();
        self.fill_sidechain(key, n);
        match self.main_in {
            [Some(l), Some(r)] if l != r => {
                self.audio_in[l][..n].copy_from_slice(left);
                self.audio_in[r][..n].copy_from_slice(right);
            }
            [Some(m), _] => {
                for (o, (a, b)) in self.audio_in[m]
                    .iter_mut()
                    .zip(left.iter().zip(right.iter()))
                {
                    *o = 0.5 * (a + b);
                }
            }
            _ => {}
        }
        for a in &mut self.atom_out {
            a.clear_output(self.chunk);
        }
        self.instance.run(n as u32);
        for a in &mut self.atom_in {
            a.clear_input(self.sequence);
        }
        if let Some(l) = self.latency_port {
            let v = self.controls[l];
            if v.is_finite() && v >= 0.0 {
                self.shared
                    .latency
                    .store(v.round() as usize, Ordering::Relaxed);
            }
        }
        let (l, r) = match self.main_out {
            [Some(l), Some(r)] => (&self.audio_out[l][..n], &self.audio_out[r][..n]),
            [Some(m), None] => (&self.audio_out[m][..n], &self.audio_out[m][..n]),
            _ => return,
        };
        if add {
            for (o, s) in left.iter_mut().zip(l) {
                *o += s;
            }
            for (o, s) in right.iter_mut().zip(r) {
                *o += s;
            }
        } else {
            left.copy_from_slice(l);
            right.copy_from_slice(r);
        }
    }

    fn set_data(&mut self, key: &str, value: &str) {
        if key != STATE_KEY || value.is_empty() {
            return;
        }
        match decode(value) {
            Some(bytes) if self.state.as_ref() == Some(&bytes) => {}
            Some(bytes) if main_thread(|| self.instance.restore(&bytes)) => {
                self.state = Some(bytes)
            }
            _ => eprintln!("{}: could not restore the plugin state", self.info.name),
        }
    }

    fn take_data(&mut self) -> Vec<(String, String)> {
        match main_thread(|| self.instance.save()) {
            Some(now) if self.state.as_ref() != Some(&now) => {
                let text = encode(&now);
                self.state = Some(now);
                vec![(STATE_KEY.to_string(), text)]
            }
            _ => Vec::new(),
        }
    }
}

/// URIDs of the `time:Position` object and its properties.
struct TimeUrids {
    object: u32,
    position: u32,
    float: u32,
    double: u32,
    long: u32,
    int: u32,
    speed: u32,
    bpm: u32,
    bar: u32,
    bar_beat: u32,
    beat: u32,
    beats_per_bar: u32,
    beat_unit: u32,
}

impl TimeUrids {
    fn new() -> TimeUrids {
        let a = |s: &str| urid_str(&format!("http://lv2plug.in/ns/ext/atom#{s}"));
        let t = |s: &str| urid_str(&format!("http://lv2plug.in/ns/ext/time#{s}"));
        TimeUrids {
            object: a("Object"),
            position: t("Position"),
            float: a("Float"),
            double: a("Double"),
            long: a("Long"),
            int: a("Int"),
            speed: t("speed"),
            bpm: t("beatsPerMinute"),
            bar: t("bar"),
            bar_beat: t("barBeat"),
            beat: t("beat"),
            beats_per_bar: t("beatsPerBar"),
            beat_unit: t("beatUnit"),
        }
    }
}

/// A `time:Position` atom object's body (object header and properties, 4/4) into `out`;
/// returns its length. No allocation.
fn position_object(t: &TimeUrids, bpm: f32, playing: bool, beats: f64, out: &mut [u8]) -> usize {
    let mut at = 0;
    let mut put = |b: &[u8]| {
        out[at..at + b.len()].copy_from_slice(b);
        at += b.len();
    };
    // Object body: id (0: a blank object), then its type.
    put(&0u32.to_le_bytes());
    put(&t.position.to_le_bytes());
    let bar = (beats / 4.0).floor();
    let mut prop = |key: u32, type_: u32, value: &[u8]| {
        put(&key.to_le_bytes());
        put(&0u32.to_le_bytes());
        put(&(value.len() as u32).to_le_bytes());
        put(&type_.to_le_bytes());
        put(value);
        // Each property is padded to 8 bytes.
        let pad = (8 - value.len() % 8) % 8;
        put(&[0u8; 8][..pad]);
    };
    prop(t.speed, t.float, &(playing as u8 as f32).to_le_bytes());
    prop(t.bpm, t.float, &bpm.to_le_bytes());
    prop(t.beat, t.double, &beats.to_le_bytes());
    prop(t.bar, t.long, &(bar as i64).to_le_bytes());
    prop(
        t.bar_beat,
        t.float,
        &((beats - bar * 4.0) as f32).to_le_bytes(),
    );
    prop(t.beats_per_bar, t.float, &4.0f32.to_le_bytes());
    prop(t.beat_unit, t.int, &4i32.to_le_bytes());
    at
}

/// Frames `at..at + n` of a sidechain key (shorter at its end).
fn key_part(k: &[f32], at: usize, n: usize) -> &[f32] {
    &k[at.min(k.len())..(at + n).min(k.len())]
}

pub(crate) struct Lv2Instrument(pub Processor);

impl Instrument for Lv2Instrument {
    fn info(&self) -> &'static DeviceInfo {
        self.0.info
    }
    fn presets(&self) -> &'static [Preset] {
        crate::presets(self.0.info.kind)
    }
    fn set_param(&mut self, id: &str, value: f32) {
        self.0.set_param(id, value);
    }
    fn note_on(&mut self, pitch: u8, velocity: f32) {
        self.0.note(pitch, velocity, true);
    }
    fn note_off(&mut self, pitch: u8) {
        self.0.note(pitch, 0.0, false);
    }
    fn all_notes_off(&mut self) {
        self.0.all_notes_off();
    }
    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.0.run(left, right, true, None);
    }
    fn set_data(&mut self, key: &str, value: &str) {
        self.0.set_data(key, value);
    }
    fn take_data(&mut self) -> Vec<(String, String)> {
        self.0.take_data()
    }
    fn latency(&self) -> usize {
        self.0.shared.latency.load(Ordering::Relaxed)
    }
    fn pitch_bend(&mut self, bend: f32) {
        if bend.is_finite() {
            let v = (((bend.clamp(-1.0, 1.0) + 1.0) * 8192.0).round() as i32).clamp(0, 16383);
            self.0.midi([0xE0, (v & 0x7F) as u8, (v >> 7) as u8]);
        }
    }
    fn set_tempo(&mut self, bpm: f32) {
        if bpm.is_finite() && bpm > 0.0 {
            self.0.tempo = bpm;
        }
    }
    fn set_position(&mut self, beats: Option<f64>) {
        self.0.position = beats.filter(|b| b.is_finite());
    }
    fn mod_wheel(&mut self, amount: f32) {
        if amount.is_finite() {
            self.0
                .midi([0xB0, 1, (amount.clamp(0.0, 1.0) * 127.0).round() as u8]);
        }
    }
}

pub(crate) struct Lv2Effect(pub Processor);

impl Effect for Lv2Effect {
    fn info(&self) -> &'static DeviceInfo {
        self.0.info
    }
    fn presets(&self) -> &'static [Preset] {
        crate::presets(self.0.info.kind)
    }
    fn set_param(&mut self, id: &str, value: f32) {
        self.0.set_param(id, value);
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.0.effect_block();
        self.0.run(left, right, false, None);
    }
    fn set_tempo(&mut self, bpm: f32) {
        if bpm.is_finite() && bpm > 0.0 {
            self.0.tempo = bpm;
        }
    }
    fn set_position(&mut self, beats: f64) {
        if beats.is_finite() {
            self.0.position = Some(beats);
            self.0.position_given = true;
        }
    }
    fn accepts_sidechain(&self) -> bool {
        !self.0.side_in.is_empty()
    }
    fn process_sidechain(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        key_left: &[f32],
        key_right: &[f32],
    ) {
        self.0.effect_block();
        self.0.run(left, right, false, Some((key_left, key_right)));
    }
    /// LV2 has no reset outside deactivate/activate (main thread): tails ring out.
    fn reset(&mut self) {}
    fn latency(&self) -> usize {
        self.0.shared.latency.load(Ordering::Relaxed)
    }
    fn set_data(&mut self, key: &str, value: &str) {
        self.0.set_data(key, value);
    }
    fn take_data(&mut self) -> Vec<(String, String)> {
        self.0.take_data()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn states_round_trip_through_uris() {
        let k = urid(c"urn:test:key");
        let t = urid(c"urn:test:type");
        let bytes = serialise(&[(k, t, 3, vec![1, 2, 3])]);
        assert_eq!(deserialise(&bytes), Some(vec![(k, t, 3, vec![1, 2, 3])]));
        assert_eq!(deserialise(b"nope"), None);
        assert_eq!(deserialise(&bytes[..bytes.len() - 1]), None);
    }

    #[test]
    fn time_position_objects_carry_the_transport() {
        let t = TimeUrids::new();
        let mut out = [0u8; 256];
        let n = position_object(&t, 96.0, true, 9.5, &mut out);
        let u32_at = |i: usize| u32::from_le_bytes(out[i..i + 4].try_into().unwrap());
        assert_eq!((u32_at(0), u32_at(4)), (0, t.position));
        // Walk the properties: key, context, size, type, value padded to 8.
        let mut props = std::collections::HashMap::new();
        let mut at = 8;
        while at < n {
            let (key, size, type_) = (u32_at(at), u32_at(at + 8) as usize, u32_at(at + 12));
            props.insert(key, (type_, out[at + 16..at + 16 + size].to_vec()));
            at += 16 + size.div_ceil(8) * 8;
        }
        assert_eq!(at, n);
        let f = |k: u32| f32::from_le_bytes(props[&k].1[..4].try_into().unwrap());
        assert_eq!(f(t.bpm), 96.0);
        assert_eq!(f(t.speed), 1.0);
        assert_eq!(f(t.bar_beat), 1.5);
        assert_eq!(props[&t.bar], (t.long, 2i64.to_le_bytes().to_vec()));
        assert_eq!(props[&t.beat], (t.double, 9.5f64.to_le_bytes().to_vec()));
        // In a sequence it is one event of type atom:Object.
        let mut a = AtomBuf::new(0);
        a.clear_input(7);
        assert!(a.push(0, t.object, &out[..n]));
        assert_eq!(a.seq().atom.size as usize, 8 + 16 + n);
    }

    #[test]
    fn atom_sequences_fill_and_clear() {
        let mut a = AtomBuf::new(0);
        a.clear_input(7);
        assert_eq!(a.seq().atom.size, 8);
        let mut n = 0;
        while a.push(0, 9, &[0x90, 60, 100]) {
            n += 1;
        }
        assert_eq!(n, (ATOM_BYTES - 16) / 24);
        a.clear_input(7);
        assert_eq!(a.seq().atom.size, 8);
        a.clear_output(5);
        assert_eq!(a.seq().atom.size as usize, ATOM_BYTES - 8);
    }
}
