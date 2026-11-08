//! One VST3 plugin instance: component, audio processor and edit controller (one object or two,
//! connected), created and initialised from a factory, and torn down in the right order.

use super::host::{w_text, Handler, HostApp, MemStream};
use super::library::Factory;
use crate::ParamDesc;
use std::ffi::c_void;
use std::mem::MaybeUninit;
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use studio_device::Unit;
use vst3::Steinberg::Vst::{
    BusDirections_, BusInfo, IAudioProcessor, IAudioProcessorTrait, IComponent, IComponentHandler,
    IComponentTrait, IConnectionPoint, IConnectionPointTrait, IEditController,
    IEditControllerTrait, IMidiMapping, IMidiMappingTrait, MediaTypes_, ParamID, ParameterInfo,
    ParameterInfo_::ParameterFlags_, SpeakerArr, SpeakerArrangement, String128,
};
use vst3::Steinberg::{kResultOk, FUnknown, IBStream, IPluginBaseTrait, IPluginFactoryTrait, TUID};
use vst3::{ComPtr, ComWrapper, Interface};

/// List parameters with more entries than this are shown as plain knobs.
const MAX_CHOICES: i32 = 64;

/// A class id as 32 hex digits, in the byte order the factory reports it.
pub(crate) fn cid_hex(cid: &TUID) -> String {
    cid.iter().map(|b| format!("{:02X}", *b as u8)).collect()
}

pub(crate) fn parse_cid(hex: &str) -> Option<TUID> {
    if hex.len() != 32 || !hex.is_ascii() {
        return None;
    }
    let mut out: TUID = [0; 16];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok()? as _;
    }
    Some(out)
}

/// How a parameter's studio value maps to the plugin's normalised one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Scale {
    /// The value is the normalised value.
    Normal,
    /// The value is a list index; normalised = index / steps.
    Steps(i32),
}

/// An audio bus: channel count and whether it is a main bus.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Bus {
    pub channels: u32,
    pub main: bool,
}

/// The input bus the studio feeds a sidechain key into: the first auxiliary bus with channels.
pub(crate) fn sidechain_bus(inputs: &[Bus]) -> Option<usize> {
    inputs.iter().position(|b| !b.main && b.channels > 0)
}

pub(crate) struct Plugin {
    pub component: ComPtr<IComponent>,
    pub processor: ComPtr<IAudioProcessor>,
    pub controller: Option<ComPtr<IEditController>>,
    /// The controller is a second object (initialised and terminated on its own).
    separate: bool,
    connected: Option<(ComPtr<IConnectionPoint>, ComPtr<IConnectionPoint>)>,
    _host: ComWrapper<HostApp>,
    pub handler: ComWrapper<Handler>,
    active: AtomicBool,
    processing: AtomicBool,
}

// SAFETY: VST3 objects are driven from one thread at a time by the device that owns them,
// keeping the main-thread / audio-thread split (`setProcessing` and `process` on the audio side).
unsafe impl Send for Plugin {}
// SAFETY: shared with the control side, which only makes main-thread calls, all of them under
// `live::main_thread`; audio-thread calls come from the one device that owns it.
unsafe impl Sync for Plugin {}

fn create<I: Interface>(factory: Factory, cid: &TUID) -> Option<ComPtr<I>> {
    let mut obj: *mut c_void = ptr::null_mut();
    let iid = I::IID;
    let r = unsafe {
        factory
            .0
            .createInstance(cid.as_ptr(), iid.as_ptr() as *const _, &mut obj)
    };
    if r != kResultOk {
        return None;
    }
    // SAFETY: createInstance returned an owned reference of the requested interface.
    unsafe { ComPtr::from_raw(obj as *mut I) }
}

impl Plugin {
    /// Creates and initialises the component `cid` and its controller.
    pub fn create(factory: Factory, cid: &TUID) -> Result<Plugin, String> {
        let host = ComWrapper::new(HostApp);
        let host_unknown = host
            .as_com_ref::<FUnknown>()
            .map_or(ptr::null_mut(), |r| r.as_ptr());
        let component: ComPtr<IComponent> =
            create(factory, cid).ok_or("the factory could not create the component")?;
        if unsafe { component.initialize(host_unknown) } != kResultOk {
            return Err("the component failed to initialise".into());
        }
        let Some(processor) = component.cast::<IAudioProcessor>() else {
            unsafe { component.terminate() };
            return Err("the component is not an audio processor".into());
        };
        let handler = ComWrapper::new(Handler::default());
        let mut plugin = Plugin {
            component,
            processor,
            controller: None,
            separate: false,
            connected: None,
            _host: host,
            handler,
            active: AtomicBool::new(false),
            processing: AtomicBool::new(false),
        };
        // The controller: the component itself, or a second class to create.
        if let Some(c) = plugin.component.cast::<IEditController>() {
            plugin.controller = Some(c);
        } else {
            let mut ccid: TUID = [0; 16];
            if unsafe { plugin.component.getControllerClassId(&mut ccid) } == kResultOk {
                if let Some(c) = create::<IEditController>(factory, &ccid) {
                    if unsafe { c.initialize(host_unknown) } == kResultOk {
                        plugin.controller = Some(c);
                        plugin.separate = true;
                    }
                }
            }
        }
        if let Some(c) = &plugin.controller {
            let handler = plugin
                .handler
                .as_com_ref::<IComponentHandler>()
                .map_or(ptr::null_mut(), |r| r.as_ptr());
            unsafe { c.setComponentHandler(handler) };
            if plugin.separate {
                if let (Some(a), Some(b)) = (
                    plugin.component.cast::<IConnectionPoint>(),
                    c.cast::<IConnectionPoint>(),
                ) {
                    unsafe {
                        a.connect(b.as_ptr());
                        b.connect(a.as_ptr());
                    }
                    plugin.connected = Some((a, b));
                }
            }
        }
        plugin.sync_controller();
        Ok(plugin)
    }

    /// The parameter the plugin maps a MIDI controller to on bus 0, channel 0 (VST3 has no MIDI:
    /// pitch bend and the mod wheel reach a plugin as the parameters its `IMidiMapping` names).
    pub fn midi_param(&self, controller: i16) -> Option<ParamID> {
        let mapping = self.controller.as_ref()?.cast::<IMidiMapping>()?;
        let mut id: ParamID = 0;
        let r = unsafe { mapping.getMidiControllerAssignment(0, 0, controller, &mut id) };
        (r == kResultOk).then_some(id)
    }

    /// Hands the component's state to a separate controller so their parameters agree.
    pub fn sync_controller(&self) {
        let (Some(c), true) = (&self.controller, self.separate) else {
            return;
        };
        let stream = MemStream::new(Vec::new());
        let s = stream
            .as_com_ref::<IBStream>()
            .map_or(ptr::null_mut(), |r| r.as_ptr());
        unsafe {
            if self.component.getState(s) == kResultOk {
                stream.rewind();
                c.setComponentState(s);
            }
        }
    }

    /// The parameters as the studio shows them: hidden, read-only and program-change ones left
    /// out. Values are normalised 0..1, or list indices for short lists.
    pub fn params(&self) -> Vec<(ParamDesc, Scale)> {
        let Some(c) = &self.controller else {
            return Vec::new();
        };
        let n = unsafe { c.getParameterCount() };
        let mut out = Vec::with_capacity(n.max(0) as usize);
        let skip = ParameterFlags_::kIsHidden
            | ParameterFlags_::kIsReadOnly
            | ParameterFlags_::kIsProgramChange;
        for i in 0..n {
            let mut info = MaybeUninit::<ParameterInfo>::zeroed();
            if unsafe { c.getParameterInfo(i, info.as_mut_ptr()) } != kResultOk {
                continue;
            }
            let info = unsafe { info.assume_init() };
            if info.flags & skip as i32 != 0 {
                continue;
            }
            let steps = info.stepCount;
            let list = info.flags & ParameterFlags_::kIsList as i32 != 0;
            let bypass = info.flags & ParameterFlags_::kIsBypass as i32 != 0;
            let mut desc = ParamDesc {
                id: info.id.to_string(),
                name: w_text(&info.title),
                min: 0.0,
                max: 1.0,
                default: info.defaultNormalizedValue as f32,
                unit: Unit::Normal,
                choices: Vec::new(),
                group: String::new(),
            };
            let mut scale = Scale::Normal;
            if steps == 1 || bypass {
                desc.unit = Unit::Toggle;
            } else if list && steps > 1 && steps <= MAX_CHOICES {
                desc.unit = Unit::Choice;
                desc.max = steps as f32;
                desc.default = (info.defaultNormalizedValue * steps as f64).round() as f32;
                desc.choices = (0..=steps)
                    .map(|k| {
                        let mut s: String128 = [0; 128];
                        let v = k as f64 / steps as f64;
                        let ok = unsafe { c.getParamStringByValue(info.id, v, &mut s) };
                        let t = w_text(&s);
                        if ok == kResultOk && !t.is_empty() {
                            t
                        } else {
                            k.to_string()
                        }
                    })
                    .collect();
                scale = Scale::Steps(steps);
            }
            out.push((desc, scale));
        }
        out
    }

    /// Audio buses on one side, as the plugin reports them.
    pub fn buses(&self, input: bool) -> Vec<Bus> {
        let dir = if input {
            BusDirections_::kInput
        } else {
            BusDirections_::kOutput
        } as i32;
        let audio = MediaTypes_::kAudio as i32;
        let n = unsafe { self.component.getBusCount(audio, dir) };
        (0..n)
            .map(|i| {
                let mut info = MaybeUninit::<BusInfo>::zeroed();
                let ok = unsafe { self.component.getBusInfo(audio, dir, i, info.as_mut_ptr()) };
                let info = unsafe { info.assume_init() };
                let mut arr: SpeakerArrangement = 0;
                let channels =
                    if unsafe { self.processor.getBusArrangement(dir, i, &mut arr) } == kResultOk {
                        arr.count_ones()
                    } else if ok == kResultOk {
                        info.channelCount.max(0) as u32
                    } else {
                        0
                    };
                Bus {
                    channels,
                    main: ok == kResultOk && info.busType == 0,
                }
            })
            .collect()
    }

    /// Asks for stereo main buses (other buses keep their arrangement), activates the main
    /// buses, the sidechain ([`sidechain_bus`]) and the first event input, sets up processing and activates the component.
    pub fn activate(&self, sample_rate: f64, max_frames: i32) -> Result<(), String> {
        use vst3::Steinberg::Vst::{ProcessModes_, ProcessSetup, SymbolicSampleSizes_};
        let arrangement = |input: bool| -> Vec<SpeakerArrangement> {
            let dir = if input {
                BusDirections_::kInput
            } else {
                BusDirections_::kOutput
            } as i32;
            self.buses(input)
                .iter()
                .enumerate()
                .map(|(i, b)| {
                    if b.main {
                        SpeakerArr::kStereo
                    } else {
                        let mut a: SpeakerArrangement = 0;
                        unsafe { self.processor.getBusArrangement(dir, i as i32, &mut a) };
                        a
                    }
                })
                .collect()
        };
        let (mut ins, mut outs) = (arrangement(true), arrangement(false));
        unsafe {
            // A plugin that refuses keeps its own arrangement; `buses` reads whatever it chose.
            self.processor.setBusArrangements(
                ins.as_mut_ptr(),
                ins.len() as i32,
                outs.as_mut_ptr(),
                outs.len() as i32,
            );
        }
        let audio = MediaTypes_::kAudio as i32;
        let event = MediaTypes_::kEvent as i32;
        let (input, output) = (
            BusDirections_::kInput as i32,
            BusDirections_::kOutput as i32,
        );
        let ins = self.buses(true);
        let sidechain = sidechain_bus(&ins);
        for (dir, buses) in [(input, ins), (output, self.buses(false))] {
            for (i, b) in buses.iter().enumerate() {
                // The main buses, and on the input side the sidechain.
                let on = b.main || (dir == input && Some(i) == sidechain);
                unsafe { self.component.activateBus(audio, dir, i as i32, on as u8) };
            }
        }
        if unsafe { self.component.getBusCount(event, input) } > 0 {
            unsafe { self.component.activateBus(event, input, 0, 1) };
        }
        let mut setup = ProcessSetup {
            processMode: ProcessModes_::kRealtime as i32,
            symbolicSampleSize: SymbolicSampleSizes_::kSample32 as i32,
            maxSamplesPerBlock: max_frames,
            sampleRate: sample_rate,
        };
        if unsafe { self.processor.setupProcessing(&mut setup) } != kResultOk {
            return Err("setupProcessing failed".into());
        }
        if unsafe { self.component.setActive(1) } != kResultOk {
            return Err("the component failed to activate".into());
        }
        self.active.store(true, Ordering::Release);
        Ok(())
    }

    /// The component's state, and a separate controller's own state when it gives one.
    /// Main thread.
    pub fn save_state(&self) -> Option<(Vec<u8>, Option<Vec<u8>>)> {
        let read = |get: &dyn Fn(*mut IBStream) -> i32| -> Option<Vec<u8>> {
            let stream = MemStream::new(Vec::new());
            let s = stream
                .as_com_ref::<IBStream>()
                .map_or(ptr::null_mut(), |r| r.as_ptr());
            (get(s) == kResultOk).then(|| stream.data.borrow().clone())
        };
        let component = read(&|s| unsafe { self.component.getState(s) })?;
        let controller = match (&self.controller, self.separate) {
            (Some(c), true) => read(&|s| unsafe { c.getState(s) }).filter(|b| !b.is_empty()),
            _ => None,
        };
        Some((component, controller))
    }

    /// Restores states from [`Plugin::save_state`]; the controller follows the component.
    /// Main thread.
    pub fn load_state(&self, component: &[u8], controller: Option<&[u8]>) -> bool {
        let stream = MemStream::new(component.to_vec());
        let s = stream
            .as_com_ref::<IBStream>()
            .map_or(ptr::null_mut(), |r| r.as_ptr());
        if unsafe { self.component.setState(s) } != kResultOk {
            return false;
        }
        if let (Some(c), true) = (&self.controller, self.separate) {
            stream.rewind();
            unsafe { c.setComponentState(s) };
            if let Some(bytes) = controller {
                let cs = MemStream::new(bytes.to_vec());
                let p = cs
                    .as_com_ref::<IBStream>()
                    .map_or(ptr::null_mut(), |r| r.as_ptr());
                unsafe { c.setState(p) };
            }
        }
        true
    }

    pub fn latency(&self) -> u32 {
        unsafe { self.processor.getLatencySamples() }
    }

    pub fn is_processing(&self) -> bool {
        self.processing.load(Ordering::Acquire)
    }

    /// Starts processing (audio thread, before the first `process`).
    pub fn start_processing(&self) -> bool {
        let r = unsafe { self.processor.setProcessing(1) };
        // kNotImplemented is allowed: the plugin does not need the call.
        let ok = r == kResultOk || r == vst3::Steinberg::kNotImplemented;
        self.processing.store(ok, Ordering::Release);
        ok
    }

    /// Stops processing (audio thread), e.g. before a restart.
    pub fn stop_processing(&self) {
        if self.processing.swap(false, Ordering::AcqRel) {
            unsafe { self.processor.setProcessing(0) };
        }
    }

    /// Deactivates the component (main thread, not while processing).
    pub fn deactivate(&self) {
        if self.active.swap(false, Ordering::AcqRel) {
            unsafe { self.component.setActive(0) };
        }
    }
}

impl Drop for Plugin {
    fn drop(&mut self) {
        crate::live::main_thread(|| {
            self.stop_processing();
            self.deactivate();
            unsafe {
                if let Some((a, b)) = self.connected.take() {
                    a.disconnect(b.as_ptr());
                    b.disconnect(a.as_ptr());
                }
                if let Some(c) = &self.controller {
                    c.setComponentHandler(ptr::null_mut());
                    if self.separate {
                        c.terminate();
                    }
                }
                self.component.terminate();
            }
        });
    }
}
