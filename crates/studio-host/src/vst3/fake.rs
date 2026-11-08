//! An in-process VST3 plugin for the tests: a synth (component + separate controller) that
//! outputs `held notes × (level + wave / 10)` as DC, and a gain effect that is component and
//! controller in one object.

use super::host::write_w;
use super::library::Factory;
use std::cell::Cell;
use std::ffi::{c_char, c_void};
use std::ptr;
use vst3::Steinberg::Vst::{
    BusDirection, BusDirections_, BusInfo, BusTypes_, ControllerNumbers_, Event,
    Event_::EventTypes_, IAudioProcessor, IAudioProcessorTrait, IComponent, IComponentHandler,
    IComponentTrait, IEditController, IEditControllerTrait, IEventListTrait, IMidiMapping,
    IMidiMappingTrait, IParamValueQueueTrait, IParameterChangesTrait, IoMode, MediaType,
    MediaTypes_, ParamID, ParamValue, ParameterInfo, ParameterInfo_::ParameterFlags_,
    ProcessContext_::StatesAndFlags_, ProcessData, ProcessSetup, RoutingInfo, SpeakerArr,
    SpeakerArrangement, String128, TChar,
};
use vst3::Steinberg::{
    int32, kInvalidArgument, kNotImplemented, kResultFalse, kResultOk, tresult, FIDString,
    FUnknown, IBStream, IBStreamTrait, IPlugView, IPluginBaseTrait, IPluginFactory,
    IPluginFactory2, IPluginFactory2Trait, IPluginFactoryTrait, PClassInfo, PClassInfo2,
    PFactoryInfo, TBool, TUID,
};
use vst3::{uid, Class, ComPtr, ComRef, ComWrapper};

pub(crate) const SYNTH_CID: TUID = uid(0x11111111, 0x22222222, 0x33333333, 0x44444444);
const SYNTH_CTRL_CID: TUID = uid(0x11111111, 0x22222222, 0x33333333, 0x55555555);
const GAIN_CID: TUID = uid(0x66666666, 0x77777777, 0x88888888, 0x99999999);

pub(crate) fn factory() -> Factory {
    let f: ComPtr<IPluginFactory> = ComWrapper::new(FakeFactory)
        .to_com_ptr::<IPluginFactory>()
        .unwrap();
    Factory(Box::leak(Box::new(f)))
}

fn write_c(dst: &mut [c_char], s: &str) {
    for (d, b) in dst.iter_mut().zip(s.bytes().chain([0])) {
        *d = b as c_char;
    }
}

struct FakeFactory;

impl Class for FakeFactory {
    type Interfaces = (IPluginFactory2,);
}

const CLASSES: [(TUID, &str, &str, &str, &str); 3] = [
    (
        SYNTH_CID,
        "Audio Module Class",
        "Fake Synth",
        "Instrument|Synth",
        "Acme",
    ),
    (
        SYNTH_CTRL_CID,
        "Component Controller Class",
        "Fake Synth",
        "",
        "Acme",
    ),
    (GAIN_CID, "Audio Module Class", "Fake Gain", "Fx|Tools", ""),
];

impl IPluginFactoryTrait for FakeFactory {
    unsafe fn getFactoryInfo(&self, info: *mut PFactoryInfo) -> tresult {
        write_c(&mut (*info).vendor, "Acme");
        kResultOk
    }

    unsafe fn countClasses(&self) -> int32 {
        CLASSES.len() as int32
    }

    unsafe fn getClassInfo(&self, index: int32, info: *mut PClassInfo) -> tresult {
        let Some((cid, category, name, _, _)) = CLASSES.get(index as usize) else {
            return kInvalidArgument;
        };
        let info = &mut *info;
        info.cid = *cid;
        info.cardinality = 0x7FFF_FFFF;
        write_c(&mut info.category, category);
        write_c(&mut info.name, name);
        kResultOk
    }

    unsafe fn createInstance(
        &self,
        cid: FIDString,
        iid: FIDString,
        obj: *mut *mut c_void,
    ) -> tresult {
        let unknown: Option<ComPtr<FUnknown>> = match *(cid as *const TUID) {
            SYNTH_CID => ComWrapper::new(Synth::default()).to_com_ptr(),
            SYNTH_CTRL_CID => ComWrapper::new(SynthController::default()).to_com_ptr(),
            GAIN_CID => ComWrapper::new(Gain::default()).to_com_ptr(),
            _ => None,
        };
        match unknown {
            Some(u) => {
                let p = u.as_ptr();
                ((*(*p).vtbl).queryInterface)(p, iid as *const TUID, obj)
            }
            None => kInvalidArgument,
        }
    }
}

impl IPluginFactory2Trait for FakeFactory {
    unsafe fn getClassInfo2(&self, index: int32, info: *mut PClassInfo2) -> tresult {
        let Some((cid, category, name, sub, vendor)) = CLASSES.get(index as usize) else {
            return kInvalidArgument;
        };
        let info = &mut *info;
        info.cid = *cid;
        write_c(&mut info.category, category);
        write_c(&mut info.name, name);
        write_c(&mut info.subCategories, sub);
        write_c(&mut info.vendor, vendor);
        write_c(&mut info.version, "1.2.0");
        kResultOk
    }
}

/// What both fakes share: activity flags and the parameter values the processor received.
#[derive(Default)]
struct Core {
    active: Cell<bool>,
    processing: Cell<bool>,
    held: Cell<i32>,
    /// The host switched on the sidechain (aux input bus 1).
    aux_active: Cell<bool>,
}

impl Core {
    /// Reads the block's parameter changes (last point each) and note events.
    unsafe fn take_input(&self, data: &ProcessData, mut param: impl FnMut(ParamID, f64)) {
        if let Some(changes) = ComRef::from_raw(data.inputParameterChanges) {
            for i in 0..changes.getParameterCount() {
                if let Some(q) = ComRef::from_raw(changes.getParameterData(i)) {
                    let (mut offset, mut value) = (0, 0.0);
                    if q.getPoint(q.getPointCount() - 1, &mut offset, &mut value) == kResultOk {
                        param(q.getParameterId(), value);
                    }
                }
            }
        }
        if let Some(events) = ComRef::from_raw(data.inputEvents) {
            for i in 0..events.getEventCount() {
                let mut e: Event = std::mem::zeroed();
                if events.getEvent(i, &mut e) == kResultOk {
                    match e.r#type as u32 {
                        t if t == EventTypes_::kNoteOnEvent as u32 => {
                            self.held.set(self.held.get() + 1)
                        }
                        t if t == EventTypes_::kNoteOffEvent as u32 => {
                            self.held.set((self.held.get() - 1).max(0))
                        }
                        _ => {}
                    }
                }
            }
        }
    }
}

unsafe fn bus_info(input: bool, index: i32, bus: *mut BusInfo) {
    let bus = &mut *bus;
    bus.mediaType = MediaTypes_::kAudio as MediaType;
    bus.direction = if input {
        BusDirections_::kInput
    } else {
        BusDirections_::kOutput
    } as BusDirection;
    bus.channelCount = 2;
    if index == 1 {
        write_w(&mut bus.name, "Sidechain");
        bus.busType = BusTypes_::kAux as i32;
        bus.flags = 0;
    } else {
        write_w(&mut bus.name, "Main");
        bus.busType = BusTypes_::kMain as i32;
        bus.flags = 1;
    }
}

/// Shared IComponent / IAudioProcessor behaviour, parameterised by the fake's buses.
macro_rules! component_and_processor {
    ($t:ty, $inputs:expr, $latency:expr) => {
        impl IComponentTrait for $t {
            unsafe fn getControllerClassId(&self, cid: *mut TUID) -> tresult {
                self.controller_cid(cid)
            }
            unsafe fn setIoMode(&self, _mode: IoMode) -> tresult {
                kResultOk
            }
            unsafe fn getBusCount(&self, media: MediaType, dir: BusDirection) -> int32 {
                let input = dir == BusDirections_::kInput as i32;
                match (media == MediaTypes_::kAudio as i32, input) {
                    (true, true) => $inputs,
                    (true, false) => 1,
                    (false, true) => 1,
                    (false, false) => 0,
                }
            }
            unsafe fn getBusInfo(
                &self,
                media: MediaType,
                dir: BusDirection,
                index: int32,
                bus: *mut BusInfo,
            ) -> tresult {
                let input = dir == BusDirections_::kInput as i32;
                let count = if input { $inputs } else { 1 };
                if media != MediaTypes_::kAudio as i32 || index < 0 || index >= count {
                    return kInvalidArgument;
                }
                bus_info(input, index, bus);
                kResultOk
            }
            unsafe fn getRoutingInfo(&self, _: *mut RoutingInfo, _: *mut RoutingInfo) -> tresult {
                kNotImplemented
            }
            unsafe fn activateBus(
                &self,
                media: MediaType,
                dir: BusDirection,
                index: int32,
                state: TBool,
            ) -> tresult {
                if media == MediaTypes_::kAudio as i32
                    && dir == BusDirections_::kInput as i32
                    && index == 1
                {
                    self.core.aux_active.set(state != 0);
                }
                kResultOk
            }
            unsafe fn setActive(&self, state: TBool) -> tresult {
                assert!(state == 0 || !self.core.processing.get());
                self.core.active.set(state != 0);
                kResultOk
            }
            unsafe fn setState(&self, s: *mut IBStream) -> tresult {
                let mut b = [0u8; 8];
                let mut n = 0;
                ComRef::from_raw(s)
                    .unwrap()
                    .read(b.as_mut_ptr().cast(), 8, &mut n);
                if n != 8 {
                    return kResultFalse;
                }
                self.set_state_value(f64::from_le_bytes(b));
                kResultOk
            }
            unsafe fn getState(&self, s: *mut IBStream) -> tresult {
                let mut v = self.state_value().to_le_bytes();
                let mut n = 0;
                ComRef::from_raw(s)
                    .unwrap()
                    .write(v.as_mut_ptr().cast(), 8, &mut n);
                kResultOk
            }
        }

        impl IAudioProcessorTrait for $t {
            unsafe fn setBusArrangements(
                &self,
                ins: *mut SpeakerArrangement,
                n_ins: int32,
                outs: *mut SpeakerArrangement,
                n_outs: int32,
            ) -> tresult {
                let ok = n_ins == $inputs
                    && n_outs == 1
                    && (n_ins == 0 || *ins == SpeakerArr::kStereo)
                    && *outs == SpeakerArr::kStereo;
                if ok {
                    kResultOk
                } else {
                    kResultFalse
                }
            }
            unsafe fn getBusArrangement(
                &self,
                dir: BusDirection,
                index: int32,
                arr: *mut SpeakerArrangement,
            ) -> tresult {
                let count = if dir == BusDirections_::kInput as i32 {
                    $inputs
                } else {
                    1
                };
                if index < 0 || index >= count {
                    return kInvalidArgument;
                }
                *arr = SpeakerArr::kStereo;
                kResultOk
            }
            unsafe fn canProcessSampleSize(&self, size: int32) -> tresult {
                if size == 0 {
                    kResultOk
                } else {
                    kNotImplemented
                }
            }
            unsafe fn getLatencySamples(&self) -> u32 {
                $latency
            }
            unsafe fn setupProcessing(&self, setup: *mut ProcessSetup) -> tresult {
                assert!((*setup).sampleRate > 0.0 && (*setup).maxSamplesPerBlock >= 256);
                kResultOk
            }
            unsafe fn setProcessing(&self, state: TBool) -> tresult {
                if !self.core.active.get() {
                    return kResultFalse;
                }
                self.core.processing.set(state != 0);
                kResultOk
            }
            unsafe fn process(&self, data: *mut ProcessData) -> tresult {
                let data = &*data;
                if !self.core.processing.get() || (*data.processContext).tempo <= 0.0 {
                    return kResultFalse;
                }
                self.run(data);
                kResultOk
            }
            unsafe fn getTailSamples(&self) -> u32 {
                0
            }
        }
    };
}

unsafe fn channels<'a>(
    bus: &vst3::Steinberg::Vst::AudioBusBuffers,
    n: usize,
) -> Vec<&'a mut [f32]> {
    (0..bus.numChannels as usize)
        .map(|c| std::slice::from_raw_parts_mut(*bus.__field0.channelBuffers32.add(c), n))
        .collect()
}

struct Synth {
    core: Core,
    level: Cell<f64>,
    wave: Cell<f64>,
    bend: Cell<f64>,
    modw: Cell<f64>,
}

impl Default for Synth {
    fn default() -> Self {
        Synth {
            core: Core::default(),
            level: Cell::new(0.5),
            wave: Cell::new(0.5),
            bend: Cell::new(0.5),
            modw: Cell::new(0.0),
        }
    }
}

impl Class for Synth {
    type Interfaces = (IComponent, IAudioProcessor);
}

impl IPluginBaseTrait for Synth {
    unsafe fn initialize(&self, _: *mut FUnknown) -> tresult {
        kResultOk
    }
    unsafe fn terminate(&self) -> tresult {
        kResultOk
    }
}

impl Synth {
    unsafe fn controller_cid(&self, cid: *mut TUID) -> tresult {
        *cid = SYNTH_CTRL_CID;
        kResultOk
    }
    fn state_value(&self) -> f64 {
        self.level.get()
    }
    fn set_state_value(&self, v: f64) {
        self.level.set(v)
    }
    unsafe fn run(&self, data: &ProcessData) {
        self.core.take_input(data, |id, v| match id {
            3 => self.level.set(v),
            4 => self.wave.set(v),
            BEND_PARAM => self.bend.set(v),
            MOD_PARAM => self.modw.set(v),
            _ => {}
        });
        // The pitch wheel (centred at 0.5) and the mod wheel offset the output.
        let v = self.core.held.get() as f64 * (self.level.get() + self.wave.get() / 10.0)
            + (self.bend.get() - 0.5)
            + self.modw.get();
        for c in channels(&*data.outputs, data.numSamples as usize) {
            c.fill(v as f32);
        }
    }
}

component_and_processor!(Synth, 0, 16);

#[derive(Default)]
struct SynthController {
    level: Cell<f64>,
}

impl Class for SynthController {
    type Interfaces = (IEditController, IMidiMapping);
}

/// The hidden parameters the fake synth maps the pitch wheel and the mod wheel to.
pub(crate) const BEND_PARAM: ParamID = 6;
pub(crate) const MOD_PARAM: ParamID = 7;

impl IMidiMappingTrait for SynthController {
    unsafe fn getMidiControllerAssignment(
        &self,
        bus: int32,
        channel: i16,
        controller: i16,
        id: *mut ParamID,
    ) -> tresult {
        let to = match controller as i32 {
            c if c == ControllerNumbers_::kPitchBend as i32 => BEND_PARAM,
            c if c == ControllerNumbers_::kCtrlModWheel as i32 => MOD_PARAM,
            _ => return kResultFalse,
        };
        if bus != 0 || channel != 0 {
            return kResultFalse;
        }
        *id = to;
        kResultOk
    }
}

impl IPluginBaseTrait for SynthController {
    unsafe fn initialize(&self, _: *mut FUnknown) -> tresult {
        kResultOk
    }
    unsafe fn terminate(&self) -> tresult {
        kResultOk
    }
}

const SYNTH_PARAMS: [(ParamID, &str, i32, f64, i32); 5] = [
    (3, "Level", 0, 0.5, ParameterFlags_::kCanAutomate as i32),
    (5, "Secret", 0, 0.0, ParameterFlags_::kIsHidden as i32),
    (4, "Wave", 2, 0.5, ParameterFlags_::kIsList as i32),
    (
        BEND_PARAM,
        "Pitch Bend",
        0,
        0.5,
        ParameterFlags_::kIsHidden as i32,
    ),
    (
        MOD_PARAM,
        "Mod Wheel",
        0,
        0.0,
        ParameterFlags_::kIsHidden as i32,
    ),
];
const GAIN_PARAMS: [(ParamID, &str, i32, f64, i32); 1] =
    [(10, "Gain", 0, 0.5, ParameterFlags_::kCanAutomate as i32)];

/// IEditController over a parameter table.
macro_rules! controller {
    ($t:ty, $params:expr) => {
        impl IEditControllerTrait for $t {
            unsafe fn setComponentState(&self, s: *mut IBStream) -> tresult {
                self.read_state(s)
            }
            unsafe fn setState(&self, _: *mut IBStream) -> tresult {
                kResultOk
            }
            unsafe fn getState(&self, _: *mut IBStream) -> tresult {
                kResultOk
            }
            unsafe fn getParameterCount(&self) -> int32 {
                $params.len() as int32
            }
            unsafe fn getParameterInfo(&self, i: int32, info: *mut ParameterInfo) -> tresult {
                let Some(&(id, name, steps, default, flags)) = $params.get(i as usize) else {
                    return kInvalidArgument;
                };
                let info = &mut *info;
                info.id = id;
                write_w(&mut info.title, name);
                write_w(&mut info.shortTitle, name);
                write_w(&mut info.units, "");
                info.stepCount = steps;
                info.defaultNormalizedValue = default;
                info.unitId = 0;
                info.flags = flags;
                kResultOk
            }
            unsafe fn getParamStringByValue(
                &self,
                id: ParamID,
                v: ParamValue,
                s: *mut String128,
            ) -> tresult {
                let names = ["Sine", "Saw", "Square"];
                match (id, names.get((v * 2.0).round() as usize)) {
                    (4, Some(n)) => {
                        write_w(&mut *s, n);
                        kResultOk
                    }
                    _ => kInvalidArgument,
                }
            }
            unsafe fn getParamValueByString(
                &self,
                _: ParamID,
                _: *mut TChar,
                _: *mut ParamValue,
            ) -> tresult {
                kNotImplemented
            }
            unsafe fn normalizedParamToPlain(&self, _: ParamID, v: ParamValue) -> ParamValue {
                v
            }
            unsafe fn plainParamToNormalized(&self, _: ParamID, v: ParamValue) -> ParamValue {
                v
            }
            unsafe fn getParamNormalized(&self, _: ParamID) -> ParamValue {
                0.0
            }
            unsafe fn setParamNormalized(&self, _: ParamID, _: ParamValue) -> tresult {
                kResultOk
            }
            unsafe fn setComponentHandler(&self, _: *mut IComponentHandler) -> tresult {
                kResultOk
            }
            unsafe fn createView(&self, _: FIDString) -> *mut IPlugView {
                ptr::null_mut()
            }
        }
    };
}

impl SynthController {
    unsafe fn read_state(&self, s: *mut IBStream) -> tresult {
        let mut b = [0u8; 8];
        let mut n = 0;
        ComRef::from_raw(s)
            .unwrap()
            .read(b.as_mut_ptr().cast(), 8, &mut n);
        if n != 8 {
            return kResultFalse;
        }
        self.level.set(f64::from_le_bytes(b));
        kResultOk
    }
}

controller!(SynthController, SYNTH_PARAMS);

thread_local! {
    /// What the last block of a fake gain on this thread was told of the transport:
    /// (playing, project time in quarter notes, bar start).
    pub(crate) static LAST_CONTEXT: Cell<Option<(bool, f64, f64)>> = const { Cell::new(None) };
}

struct Gain {
    core: Core,
    gain: Cell<f64>,
}

impl Default for Gain {
    fn default() -> Self {
        Gain {
            core: Core::default(),
            gain: Cell::new(0.5),
        }
    }
}

impl Class for Gain {
    type Interfaces = (IComponent, IAudioProcessor, IEditController);
}

impl IPluginBaseTrait for Gain {
    unsafe fn initialize(&self, _: *mut FUnknown) -> tresult {
        kResultOk
    }
    unsafe fn terminate(&self) -> tresult {
        kResultOk
    }
}

impl Gain {
    unsafe fn controller_cid(&self, _: *mut TUID) -> tresult {
        kResultFalse
    }
    fn state_value(&self) -> f64 {
        self.gain.get()
    }
    fn set_state_value(&self, v: f64) {
        self.gain.set(v)
    }
    unsafe fn read_state(&self, _: *mut IBStream) -> tresult {
        kResultOk
    }
    unsafe fn run(&self, data: &ProcessData) {
        let c = &*data.processContext;
        LAST_CONTEXT.with(|l| {
            l.set(Some((
                c.state & StatesAndFlags_::kPlaying as u32 != 0,
                c.projectTimeMusic,
                c.barPositionMusic,
            )))
        });
        self.core.take_input(data, |id, v| {
            if id == 10 {
                self.gain.set(v)
            }
        });
        // Asked for 0.75, the fake corrects itself to 0.25 and tells the host, the way a
        // processor reports changes it makes on its own.
        if self.gain.get() == 0.75 {
            self.gain.set(0.25);
            if let Some(out) = vst3::ComRef::from_raw(data.outputParameterChanges) {
                let mut index = 0;
                let q = out.addParameterData(&10, &mut index);
                if let Some(q) = vst3::ComRef::from_raw(q) {
                    q.addPoint(0, 0.25, &mut index);
                }
            }
        }
        let n = data.numSamples as usize;
        let g = (self.gain.get() * 2.0) as f32;
        let ins = channels(&*data.inputs, n);
        // The sidechain, when the host switched it on, is added to the output.
        let key = if self.core.aux_active.get() && data.numInputs > 1 {
            channels(&*data.inputs.add(1), n)
        } else {
            Vec::new()
        };
        let outs = channels(&*data.outputs, n);
        for (c, (o, i)) in outs.into_iter().zip(ins).enumerate() {
            for (j, (o, i)) in o.iter_mut().zip(i.iter()).enumerate() {
                *o = i * g + key.get(c).map_or(0.0, |k| k[j]);
            }
        }
    }
}

component_and_processor!(Gain, 2, 32);
controller!(Gain, GAIN_PARAMS);
