//! The VST3 entry point: one component that is also its own edit controller (the "single
//! component" layout), an instrument with a stereo output and one event input.
//!
//! The parameters are the same as the CLAP plugin's: `Bank`, `Program`, `Fetch`, then the
//! multisampler's. The processor never allocates, locks or blocks: see [`crate::core::Engine`].

#![allow(non_snake_case, non_upper_case_globals, clippy::missing_safety_doc)]

use crate::core::{spec_index, specs, Core, Engine, PARAM_BANK};
use std::cell::{Cell, UnsafeCell};
use std::ffi::{c_char, c_void, CString};
use std::ptr;
use vst3::Steinberg::Vst::{
    BusDirection, BusDirections_, BusInfo, BusInfo_::BusFlags_, BusTypes_, Event,
    Event_::EventTypes_, IAudioProcessor, IAudioProcessorTrait, IComponent, IComponentHandler,
    IComponentTrait, IEditController, IEditControllerTrait, IEventListTrait, IParamValueQueueTrait,
    IParameterChangesTrait, IProcessContextRequirements, IProcessContextRequirementsTrait, IoMode,
    MediaType, MediaTypes_, ParameterInfo, ParameterInfo_::ParameterFlags_, ProcessData,
    ProcessSetup, RoutingInfo, SpeakerArr, SpeakerArrangement, String128, SymbolicSampleSizes_,
    TChar,
};
use vst3::Steinberg::{
    int32, kInvalidArgument, kNotImplemented, kResultFalse, kResultOk, kResultTrue, tresult,
    FIDString, FUnknown, IBStream, IBStreamTrait, IPlugView, IPluginBaseTrait, IPluginFactory,
    IPluginFactory2, IPluginFactory2Trait, IPluginFactoryTrait, PClassInfo, PClassInfo2,
    PFactoryInfo, PFactoryInfo_::FactoryFlags_, TBool, TUID,
};
use vst3::{uid, Class, ComRef, ComWrapper};

const NAME: &str = "Nervess Soundbank";
const VENDOR: &str = "nervess";
const CID: TUID = uid(0x6E657276, 0x65737353, 0x6F756E64, 0x42616E6B);

fn copy_cstring(src: &str, dst: &mut [c_char]) {
    let c = CString::new(src).unwrap_or_default();
    let bytes = c.as_bytes_with_nul();
    let too_long = bytes.len() > dst.len();
    for (d, s) in dst.iter_mut().zip(bytes) {
        *d = *s as c_char;
    }
    if let (true, Some(last)) = (too_long, dst.last_mut()) {
        *last = 0;
    }
}

fn copy_wstring(src: &str, dst: &mut [TChar]) {
    let mut n = 0;
    for (d, s) in dst.iter_mut().zip(src.encode_utf16()) {
        *d = s as TChar;
        n += 1;
    }
    if n < dst.len() {
        dst[n] = 0;
    } else if let Some(last) = dst.last_mut() {
        *last = 0;
    }
}

unsafe fn wstring(p: *const TChar) -> String {
    let mut n = 0;
    while *p.add(n) != 0 {
        n += 1;
    }
    String::from_utf16_lossy(std::slice::from_raw_parts(p as *const u16, n))
}

/// Normalised (0..1) to the parameter's plain value, and back.
fn to_plain(id: u32, n: f64) -> f64 {
    spec_index(id).map_or(0.0, |i| {
        let s = &specs()[i];
        let v = s.min + n.clamp(0.0, 1.0) * (s.max - s.min);
        if s.stepped {
            v.round()
        } else {
            v
        }
    })
}

fn to_normal(id: u32, v: f64) -> f64 {
    spec_index(id).map_or(0.0, |i| {
        let s = &specs()[i];
        if s.max > s.min {
            ((v - s.min) / (s.max - s.min)).clamp(0.0, 1.0)
        } else {
            0.0
        }
    })
}

struct Soundbank {
    core: Core,
    engine: UnsafeCell<Option<Engine>>,
    sample_rate: Cell<f64>,
}

impl Class for Soundbank {
    type Interfaces = (
        IComponent,
        IAudioProcessor,
        IProcessContextRequirements,
        IEditController,
    );
}

impl Soundbank {
    fn new() -> Soundbank {
        Soundbank {
            core: Core::new(None),
            engine: UnsafeCell::new(None),
            sample_rate: Cell::new(48_000.0),
        }
    }
}

impl IPluginBaseTrait for Soundbank {
    unsafe fn initialize(&self, _context: *mut FUnknown) -> tresult {
        kResultOk
    }

    unsafe fn terminate(&self) -> tresult {
        kResultOk
    }
}

unsafe fn read_all(s: *mut IBStream) -> Option<Vec<u8>> {
    let s = ComRef::from_raw(s)?;
    let mut out = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let mut n = 0;
        if s.read(chunk.as_mut_ptr().cast(), chunk.len() as i32, &mut n) != kResultOk {
            return None;
        }
        if n <= 0 {
            return Some(out);
        }
        out.extend_from_slice(&chunk[..n as usize]);
        if out.len() > 1 << 20 {
            return None;
        }
    }
}

impl IComponentTrait for Soundbank {
    unsafe fn getControllerClassId(&self, _class_id: *mut TUID) -> tresult {
        // This object is its own controller.
        kNotImplemented
    }

    unsafe fn setIoMode(&self, _mode: IoMode) -> tresult {
        kResultOk
    }

    unsafe fn getBusCount(&self, media: MediaType, dir: BusDirection) -> int32 {
        match (media as u32, dir as u32) {
            (m, d) if m == MediaTypes_::kAudio as u32 && d == BusDirections_::kOutput as u32 => 1,
            (m, d) if m == MediaTypes_::kEvent as u32 && d == BusDirections_::kInput as u32 => 1,
            _ => 0,
        }
    }

    unsafe fn getBusInfo(
        &self,
        media: MediaType,
        dir: BusDirection,
        index: int32,
        bus: *mut BusInfo,
    ) -> tresult {
        if index != 0 {
            return kInvalidArgument;
        }
        let bus = &mut *bus;
        match (media as u32, dir as u32) {
            (m, d) if m == MediaTypes_::kAudio as u32 && d == BusDirections_::kOutput as u32 => {
                bus.mediaType = MediaTypes_::kAudio as MediaType;
                bus.direction = BusDirections_::kOutput as BusDirection;
                bus.channelCount = 2;
                copy_wstring("Output", &mut bus.name);
                bus.busType = BusTypes_::kMain as i32;
                bus.flags = BusFlags_::kDefaultActive as u32;
                kResultOk
            }
            (m, d) if m == MediaTypes_::kEvent as u32 && d == BusDirections_::kInput as u32 => {
                bus.mediaType = MediaTypes_::kEvent as MediaType;
                bus.direction = BusDirections_::kInput as BusDirection;
                bus.channelCount = 1;
                copy_wstring("Notes", &mut bus.name);
                bus.busType = BusTypes_::kMain as i32;
                bus.flags = BusFlags_::kDefaultActive as u32;
                kResultOk
            }
            _ => kInvalidArgument,
        }
    }

    unsafe fn getRoutingInfo(
        &self,
        _in_info: *mut RoutingInfo,
        _out_info: *mut RoutingInfo,
    ) -> tresult {
        kNotImplemented
    }

    unsafe fn activateBus(
        &self,
        _media: MediaType,
        _dir: BusDirection,
        _index: int32,
        _state: TBool,
    ) -> tresult {
        kResultOk
    }

    unsafe fn setActive(&self, state: TBool) -> tresult {
        let engine = &mut *self.engine.get();
        if state != 0 {
            if engine.is_none() {
                *engine = Some(self.core.engine(self.sample_rate.get()));
            }
        } else {
            *engine = None;
        }
        kResultOk
    }

    unsafe fn setState(&self, state: *mut IBStream) -> tresult {
        match read_all(state).map(|b| self.core.load_state(&b)) {
            Some(Ok(())) => kResultOk,
            _ => kResultFalse,
        }
    }

    unsafe fn getState(&self, state: *mut IBStream) -> tresult {
        let Some(s) = ComRef::from_raw(state) else {
            return kInvalidArgument;
        };
        let bytes = self.core.save_state();
        let mut at = 0usize;
        while at < bytes.len() {
            let mut n = 0;
            if s.write(
                bytes[at..].as_ptr() as *mut c_void,
                (bytes.len() - at) as i32,
                &mut n,
            ) != kResultOk
                || n <= 0
            {
                return kResultFalse;
            }
            at += n as usize;
        }
        kResultOk
    }
}

impl IAudioProcessorTrait for Soundbank {
    unsafe fn setBusArrangements(
        &self,
        inputs: *mut SpeakerArrangement,
        num_ins: i32,
        outputs: *mut SpeakerArrangement,
        num_outs: i32,
    ) -> tresult {
        let _ = inputs;
        if num_ins == 0 && num_outs == 1 && *outputs == SpeakerArr::kStereo {
            kResultTrue
        } else {
            kResultFalse
        }
    }

    unsafe fn getBusArrangement(
        &self,
        dir: BusDirection,
        index: i32,
        arr: *mut SpeakerArrangement,
    ) -> tresult {
        if dir as u32 == BusDirections_::kOutput as u32 && index == 0 {
            *arr = SpeakerArr::kStereo;
            kResultOk
        } else {
            kInvalidArgument
        }
    }

    unsafe fn canProcessSampleSize(&self, size: i32) -> tresult {
        if size as u32 == SymbolicSampleSizes_::kSample32 as u32 {
            kResultOk
        } else {
            kNotImplemented
        }
    }

    unsafe fn getLatencySamples(&self) -> u32 {
        0
    }

    unsafe fn setupProcessing(&self, setup: *mut ProcessSetup) -> tresult {
        let sr = (*setup).sampleRate;
        if sr <= 0.0 {
            return kInvalidArgument;
        }
        self.sample_rate.set(sr);
        // Already active (a host that sets up again): rebuild the audio side at the new rate.
        let engine = &mut *self.engine.get();
        if engine.is_some() {
            *engine = Some(self.core.engine(sr));
        }
        kResultOk
    }

    unsafe fn setProcessing(&self, state: TBool) -> tresult {
        if state == 0 {
            if let Some(e) = (*self.engine.get()).as_mut() {
                e.all_notes_off();
            }
        }
        kResultOk
    }

    unsafe fn process(&self, data: *mut ProcessData) -> tresult {
        let data = &*data;
        let Some(engine) = (*self.engine.get()).as_mut() else {
            return kResultFalse;
        };
        engine.poll();
        // Parameter changes first (every point, in order).
        if let Some(changes) = ComRef::from_raw(data.inputParameterChanges) {
            for i in 0..changes.getParameterCount() {
                if let Some(q) = ComRef::from_raw(changes.getParameterData(i)) {
                    let id = q.getParameterId();
                    for k in 0..q.getPointCount() {
                        let (mut offset, mut value) = (0, 0.0);
                        if q.getPoint(k, &mut offset, &mut value) == kResultTrue {
                            engine.set_param(id, to_plain(id, value));
                        }
                    }
                }
            }
        }
        let frames = data.numSamples.max(0) as usize;
        if data.numOutputs < 1 || data.outputs.is_null() {
            return kResultOk;
        }
        let out = &*data.outputs;
        if out.numChannels < 2 {
            return kResultOk;
        }
        let ch = std::slice::from_raw_parts(out.__field0.channelBuffers32, 2);
        let l = std::slice::from_raw_parts_mut(ch[0], frames);
        let r = std::slice::from_raw_parts_mut(ch[1], frames);
        l.fill(0.0);
        r.fill(0.0);
        let events = ComRef::from_raw(data.inputEvents);
        let count = events.as_ref().map_or(0, |e| e.getEventCount());
        let get = |i: i32| -> Option<Event> {
            let mut e: Event = std::mem::zeroed();
            (events.as_ref()?.getEvent(i, &mut e) == kResultOk).then_some(e)
        };
        let apply = |engine: &mut Engine, e: &Event| {
            let t = e.r#type as u32;
            if t == EventTypes_::kNoteOnEvent as u32 {
                let n = e.__field0.noteOn;
                if (0..128).contains(&n.pitch) {
                    if n.velocity > 0.0 {
                        engine.note_on(n.pitch as u8, n.velocity);
                    } else {
                        engine.note_off(n.pitch as u8);
                    }
                }
            } else if t == EventTypes_::kNoteOffEvent as u32 {
                let n = e.__field0.noteOff;
                if (0..128).contains(&n.pitch) {
                    engine.note_off(n.pitch as u8);
                }
            }
        };
        // Events are in time order; run up to each, then apply it.
        let (mut next, mut at) = (0, 0usize);
        let mut pending = get(next);
        while at < frames {
            while let Some(e) = pending.filter(|e| e.sampleOffset.max(0) as usize <= at) {
                apply(engine, &e);
                next += 1;
                pending = if next < count { get(next) } else { None };
            }
            let until = pending.map_or(frames, |e| {
                (e.sampleOffset.max(0) as usize).clamp(at + 1, frames)
            });
            engine.render(&mut l[at..until], &mut r[at..until]);
            at = until;
        }
        while let Some(e) = pending {
            apply(engine, &e);
            next += 1;
            pending = if next < count { get(next) } else { None };
        }
        kResultOk
    }

    unsafe fn getTailSamples(&self) -> u32 {
        0
    }
}

impl IProcessContextRequirementsTrait for Soundbank {
    unsafe fn getProcessContextRequirements(&self) -> u32 {
        0
    }
}

impl IEditControllerTrait for Soundbank {
    unsafe fn setComponentState(&self, _state: *mut IBStream) -> tresult {
        // One object: the component's own setState already restored everything.
        kResultOk
    }

    unsafe fn setState(&self, _state: *mut IBStream) -> tresult {
        kResultOk
    }

    unsafe fn getState(&self, _state: *mut IBStream) -> tresult {
        kResultOk
    }

    unsafe fn getParameterCount(&self) -> i32 {
        specs().len() as i32
    }

    unsafe fn getParameterInfo(&self, index: i32, info: *mut ParameterInfo) -> tresult {
        let Some(s) = specs().get(index.max(0) as usize).filter(|_| index >= 0) else {
            return kInvalidArgument;
        };
        let info = &mut *info;
        info.id = s.id;
        copy_wstring(s.name, &mut info.title);
        copy_wstring(s.name, &mut info.shortTitle);
        copy_wstring(s.unit, &mut info.units);
        info.stepCount = if s.stepped { (s.max - s.min) as i32 } else { 0 };
        info.defaultNormalizedValue = to_normal(s.id, s.default);
        info.unitId = 0;
        info.flags = ParameterFlags_::kCanAutomate as i32;
        kResultOk
    }

    unsafe fn getParamStringByValue(
        &self,
        id: u32,
        value_normalized: f64,
        string: *mut String128,
    ) -> tresult {
        if spec_index(id).is_none() {
            return kInvalidArgument;
        }
        let text = self.core.shared.text(id, to_plain(id, value_normalized));
        copy_wstring(&text, &mut *string);
        kResultOk
    }

    unsafe fn getParamValueByString(
        &self,
        id: u32,
        string: *mut TChar,
        value_normalized: *mut f64,
    ) -> tresult {
        if spec_index(id).is_none() {
            return kInvalidArgument;
        }
        let text = wstring(string);
        let plain = if id == PARAM_BANK {
            // A bank by (the start of) its name.
            let t = text.to_lowercase();
            self.core
                .shared
                .banks()
                .iter()
                .position(|b| b.label().to_lowercase().starts_with(&t))
                .map(|i| i as f64)
        } else {
            text.trim()
                .split(' ')
                .next()
                .and_then(|n| n.parse::<f64>().ok())
        };
        match plain {
            Some(p) => {
                *value_normalized = to_normal(id, p);
                kResultOk
            }
            None => kInvalidArgument,
        }
    }

    unsafe fn normalizedParamToPlain(&self, id: u32, value_normalized: f64) -> f64 {
        to_plain(id, value_normalized)
    }

    unsafe fn plainParamToNormalized(&self, id: u32, plain_value: f64) -> f64 {
        to_normal(id, plain_value)
    }

    unsafe fn getParamNormalized(&self, id: u32) -> f64 {
        self.core.shared.value(id).map_or(0.0, |v| to_normal(id, v))
    }

    unsafe fn setParamNormalized(&self, id: u32, value: f64) -> tresult {
        if spec_index(id).is_none() {
            return kInvalidArgument;
        }
        self.core.shared.set_value(id, to_plain(id, value));
        kResultOk
    }

    unsafe fn setComponentHandler(&self, _handler: *mut IComponentHandler) -> tresult {
        kResultOk
    }

    unsafe fn createView(&self, _name: *const c_char) -> *mut IPlugView {
        ptr::null_mut()
    }
}

struct Factory;

impl Class for Factory {
    type Interfaces = (IPluginFactory2,);
}

impl IPluginFactoryTrait for Factory {
    unsafe fn getFactoryInfo(&self, info: *mut PFactoryInfo) -> tresult {
        let info = &mut *info;
        copy_cstring(VENDOR, &mut info.vendor);
        copy_cstring(
            "https://github.com/nervesscat/nervess-studio",
            &mut info.url,
        );
        copy_cstring("", &mut info.email);
        info.flags = FactoryFlags_::kUnicode as int32;
        kResultOk
    }

    unsafe fn countClasses(&self) -> i32 {
        1
    }

    unsafe fn getClassInfo(&self, index: i32, info: *mut PClassInfo) -> tresult {
        if index != 0 {
            return kInvalidArgument;
        }
        let info = &mut *info;
        info.cid = CID;
        info.cardinality = 0x7FFF_FFFF;
        copy_cstring("Audio Module Class", &mut info.category);
        copy_cstring(NAME, &mut info.name);
        kResultOk
    }

    unsafe fn createInstance(
        &self,
        cid: FIDString,
        iid: FIDString,
        obj: *mut *mut c_void,
    ) -> tresult {
        if *(cid as *const TUID) != CID {
            return kInvalidArgument;
        }
        let Some(instance) = ComWrapper::new(Soundbank::new()).to_com_ptr::<FUnknown>() else {
            return kInvalidArgument;
        };
        let p = instance.as_ptr();
        ((*(*p).vtbl).queryInterface)(p, iid as *mut TUID, obj)
    }
}

impl IPluginFactory2Trait for Factory {
    unsafe fn getClassInfo2(&self, index: i32, info: *mut PClassInfo2) -> tresult {
        if index != 0 {
            return kInvalidArgument;
        }
        let info = &mut *info;
        info.cid = CID;
        info.cardinality = 0x7FFF_FFFF;
        copy_cstring("Audio Module Class", &mut info.category);
        copy_cstring(NAME, &mut info.name);
        info.classFlags = 0;
        copy_cstring("Instrument|Sampler", &mut info.subCategories);
        copy_cstring(VENDOR, &mut info.vendor);
        copy_cstring("1.0.0", &mut info.version);
        copy_cstring("VST 3.7.0", &mut info.sdkVersion);
        kResultOk
    }
}

#[cfg(target_os = "windows")]
#[no_mangle]
extern "system" fn InitDll() -> bool {
    true
}

#[cfg(target_os = "windows")]
#[no_mangle]
extern "system" fn ExitDll() -> bool {
    true
}

#[cfg(target_os = "macos")]
#[no_mangle]
extern "system" fn BundleEntry(_bundle_ref: *mut c_void) -> bool {
    true
}

#[cfg(target_os = "macos")]
#[no_mangle]
extern "system" fn BundleExit() -> bool {
    true
}

#[cfg(target_os = "linux")]
#[no_mangle]
extern "system" fn ModuleEntry(_library_handle: *mut c_void) -> bool {
    true
}

#[cfg(target_os = "linux")]
#[no_mangle]
extern "system" fn ModuleExit() -> bool {
    true
}

#[no_mangle]
extern "system" fn GetPluginFactory() -> *mut IPluginFactory {
    match ComWrapper::new(Factory).to_com_ptr::<IPluginFactory>() {
        Some(f) => f.into_raw(),
        None => ptr::null_mut(),
    }
}
