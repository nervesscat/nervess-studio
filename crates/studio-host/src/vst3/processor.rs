//! A VST3 plugin running as a studio device: preallocated buses, event and parameter lists, and
//! the device traits on top. Nothing allocates after construction; blocks longer than
//! [`MAX_FRAMES`] are processed in pieces.

use super::host::{EventList, ParamChanges};
use super::plugin::{Bus, Plugin, Scale};
use crate::live::{self, main_thread, Control, Registration, Shared};
use crate::sidechain::{fill_bus, key_part};
use crate::state::{decode, encode, CONTROLLER_STATE_KEY, STATE_KEY};
use std::ptr;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use studio_device::{DeviceInfo, Effect, Instrument};
use vst3::ComWrapper;
use vst3::Steinberg::kResultOk;
use vst3::Steinberg::Vst::{
    AudioBusBuffers, AudioBusBuffers__type0, Chord, ControllerNumbers_, Event, Event_::EventTypes_,
    Event__type0, FrameRate, IAudioProcessorTrait, IEventList, IParameterChanges, NoteOffEvent,
    NoteOnEvent, ParamID, ProcessContext, ProcessContext_::StatesAndFlags_, ProcessData,
    ProcessModes_, SymbolicSampleSizes_,
};

pub(crate) const MAX_FRAMES: usize = 1024;
const MAX_EVENTS: usize = 1024;
const MAX_PARAM_CHANGES: usize = 1024;

/// One side's buses: a flat sample store, per-channel pointers, and the VST3 bus buffers.
struct Buses {
    _samples: Vec<f32>,
    _channels: Vec<*mut f32>,
    buffers: Vec<AudioBusBuffers>,
    all: Vec<*mut f32>,
    main: Vec<*mut f32>,
    /// The sidechain bus's channel pointers (empty without one).
    aux: Vec<*mut f32>,
}

impl Buses {
    fn new(buses: &[Bus], aux_index: Option<usize>) -> Buses {
        let total: usize = buses.iter().map(|b| b.channels as usize).sum();
        let mut samples = vec![0.0f32; total * MAX_FRAMES];
        let base = samples.as_mut_ptr();
        let all: Vec<*mut f32> = (0..total)
            .map(|c| unsafe { base.add(c * MAX_FRAMES) })
            .collect();
        let mut channels = all.clone();
        let main_index = buses.iter().position(|b| b.main).unwrap_or(0);
        let mut buffers = Vec::with_capacity(buses.len());
        let mut main = Vec::new();
        let mut aux = Vec::new();
        let mut at = 0;
        for (i, b) in buses.iter().enumerate() {
            let n = b.channels as usize;
            if i == main_index {
                main = all[at..at + n].to_vec();
            }
            if Some(i) == aux_index {
                aux = all[at..at + n].to_vec();
            }
            buffers.push(AudioBusBuffers {
                numChannels: b.channels as i32,
                silenceFlags: 0,
                __field0: AudioBusBuffers__type0 {
                    channelBuffers32: unsafe { channels.as_mut_ptr().add(at) },
                },
            });
            at += n;
        }
        Buses {
            _samples: samples,
            _channels: channels,
            buffers,
            all,
            main,
            aux,
        }
    }

    fn clear(&mut self, frames: usize) {
        for c in &self.all {
            unsafe { std::slice::from_raw_parts_mut(*c, frames) }.fill(0.0);
        }
        for b in &mut self.buffers {
            b.silenceFlags = 0;
        }
    }

    /// Channel `i` of the main bus, its last channel when it has fewer (mono serves both).
    fn main_channel(&self, i: usize) -> Option<*mut f32> {
        self.main
            .get(i.min(self.main.len().saturating_sub(1)))
            .copied()
    }
}

/// Studio value → normalised value.
fn to_normal(scale: Scale, value: f32) -> f64 {
    match scale {
        Scale::Normal => value as f64,
        Scale::Steps(n) => value.round() as f64 / n.max(1) as f64,
    }
    .clamp(0.0, 1.0)
}

/// Normalised value → studio value.
fn from_normal(scale: Scale, normal: f64) -> f32 {
    match scale {
        Scale::Normal => normal as f32,
        Scale::Steps(n) => (normal * n as f64).round() as f32,
    }
}

/// The control side of a VST3 instance (see [`live`]).
struct Vst3Control {
    plugin: Arc<Plugin>,
    scales: Vec<(ParamID, Scale)>,
    sample_rate: f64,
    #[cfg(feature = "editor")]
    name: &'static str,
    #[cfg(feature = "editor")]
    editor: Option<super::view::Vst3Editor>,
}

#[cfg(feature = "editor")]
impl Drop for Vst3Control {
    fn drop(&mut self) {
        if let Some(e) = self.editor.take() {
            main_thread(|| e.close());
        }
    }
}

impl Control for Vst3Control {
    fn idle(&mut self, shared: &Shared) {
        #[cfg(feature = "editor")]
        if let Some(e) = &mut self.editor {
            if !e.idle() {
                self.close_editor();
            }
        }
        if self.plugin.handler.restart.swap(false, Ordering::AcqRel) {
            shared.restart.store(true, Ordering::Release);
        }
        shared.restart_if_parked(|| {
            self.plugin.deactivate();
            self.plugin
                .activate(self.sample_rate, MAX_FRAMES as i32)
                .ok()?;
            Some(self.plugin.latency() as usize)
        });
    }

    fn studio_value(&self, id: u32, raw: f64) -> f32 {
        match self.scales.binary_search_by_key(&id, |s| s.0) {
            Ok(i) => from_normal(self.scales[i].1, raw),
            Err(_) => raw as f32,
        }
    }

    fn save(&mut self) -> Vec<(String, String)> {
        let Some((component, controller)) = self.plugin.save_state() else {
            return Vec::new();
        };
        let mut out = vec![(STATE_KEY.to_string(), encode(&component))];
        if let Some(c) = controller {
            out.push((CONTROLLER_STATE_KEY.to_string(), encode(&c)));
        }
        out
    }

    #[cfg(feature = "editor")]
    fn has_editor(&self) -> bool {
        super::view::has_editor(&self.plugin)
    }

    #[cfg(feature = "editor")]
    fn open_editor(&mut self) -> Result<(), String> {
        if self.editor.is_none() {
            self.editor = Some(super::view::Vst3Editor::open(&self.plugin, self.name)?);
        }
        Ok(())
    }

    #[cfg(feature = "editor")]
    fn close_editor(&mut self) {
        if let Some(e) = self.editor.take() {
            e.close();
        }
    }

    #[cfg(feature = "editor")]
    fn editor_open(&self) -> bool {
        self.editor.is_some()
    }
}

pub(crate) struct Processor {
    /// First, so the control side lets go before the plugin is torn down.
    _registration: Registration,
    shared: Arc<Shared>,
    plugin: Arc<Plugin>,
    info: &'static DeviceInfo,
    inputs: Buses,
    outputs: Buses,
    events: ComWrapper<EventList>,
    out_events: ComWrapper<EventList>,
    changes: ComWrapper<ParamChanges>,
    out_changes: ComWrapper<ParamChanges>,
    /// How each parameter's value maps to the normalised one, by id (sorted).
    scales: Vec<(ParamID, Scale)>,
    context: ProcessContext,
    held: [bool; 128],
    /// The parameters the plugin maps the pitch wheel and the mod wheel to, if any.
    bend_param: Option<ParamID>,
    mod_param: Option<ParamID>,
    /// Where the transport is (beats) for the block about to run, when it plays: taken by each
    /// block, so a block nobody gave a position to runs stopped.
    position: Option<f64>,
    sample_rate: f64,
    /// The states last loaded from or handed to the project, to report only changes.
    state: Option<Vec<u8>>,
    controller_state: Option<Vec<u8>>,
}

// SAFETY: see `Plugin`; the raw pointers point into buffers this struct owns.
unsafe impl Send for Processor {}

impl Processor {
    /// Activates `plugin`, prepares its buffers and registers it with the control side under
    /// `tag`. Main thread.
    pub fn new(
        plugin: Plugin,
        info: &'static DeviceInfo,
        sample_rate: f32,
        tag: u64,
    ) -> Result<Processor, String> {
        main_thread(|| Self::new_main(plugin, info, sample_rate, tag))
    }

    fn new_main(
        plugin: Plugin,
        info: &'static DeviceInfo,
        sample_rate: f32,
        tag: u64,
    ) -> Result<Processor, String> {
        let mut scales: Vec<(ParamID, Scale)> = plugin
            .params()
            .into_iter()
            .filter_map(|(d, s)| Some((d.id.parse().ok()?, s)))
            .collect();
        scales.sort_by_key(|s| s.0);
        plugin.activate(sample_rate as f64, MAX_FRAMES as i32)?;
        let ins = plugin.buses(true);
        let outs = plugin.buses(false);
        if outs.iter().all(|b| b.channels == 0) {
            return Err("no audio output".into());
        }
        let latency = plugin.latency() as usize;
        let context = ProcessContext {
            state: (StatesAndFlags_::kTempoValid | StatesAndFlags_::kTimeSigValid) as u32,
            sampleRate: sample_rate as f64,
            projectTimeSamples: 0,
            systemTime: 0,
            continousTimeSamples: 0,
            projectTimeMusic: 0.0,
            barPositionMusic: 0.0,
            cycleStartMusic: 0.0,
            cycleEndMusic: 0.0,
            tempo: 120.0,
            timeSigNumerator: 4,
            timeSigDenominator: 4,
            chord: Chord {
                keyNote: 0,
                rootNote: 0,
                chordMask: 0,
            },
            smpteOffsetSubframes: 0,
            frameRate: FrameRate {
                framesPerSecond: 0,
                flags: 0,
            },
            samplesToNextClock: 0,
        };
        let bend_param = plugin.midi_param(ControllerNumbers_::kPitchBend as i16);
        let mod_param = plugin.midi_param(ControllerNumbers_::kCtrlModWheel as i16);
        let plugin = Arc::new(plugin);
        let shared = Shared::new(
            tag,
            info.kind,
            latency,
            scales.iter().map(|s| s.0).collect(),
        );
        let _ = plugin.handler.shared.set(shared.clone());
        let registration = live::register(
            shared.clone(),
            Box::new(Vst3Control {
                plugin: plugin.clone(),
                scales: scales.clone(),
                sample_rate: sample_rate as f64,
                #[cfg(feature = "editor")]
                name: info.name,
                #[cfg(feature = "editor")]
                editor: None,
            }),
        );
        Ok(Processor {
            _registration: registration,
            shared,
            plugin,
            info,
            inputs: Buses::new(&ins, super::plugin::sidechain_bus(&ins)),
            outputs: Buses::new(&outs, None),
            events: EventList::new(MAX_EVENTS, false),
            out_events: EventList::new(0, true),
            changes: ParamChanges::new(MAX_PARAM_CHANGES, false),
            out_changes: ParamChanges::new(MAX_PARAM_CHANGES, true),
            scales,
            context,
            held: [false; 128],
            bend_param,
            mod_param,
            position: None,
            sample_rate: sample_rate as f64,
            state: None,
            controller_state: None,
        })
    }

    #[cfg(test)]
    pub(crate) fn handler(&self) -> &super::host::Handler {
        &self.plugin.handler
    }

    fn set_data(&mut self, key: &str, value: &str) {
        if value.is_empty() {
            return;
        }
        let Some(bytes) = decode(value) else {
            eprintln!("{}: {key} is not base64", self.info.name);
            return;
        };
        let own = match key {
            STATE_KEY => &self.state,
            CONTROLLER_STATE_KEY => &self.controller_state,
            _ => return,
        };
        if own.as_ref() == Some(&bytes) {
            // Our own state coming back from the project (after `take_data`): nothing to load.
            return;
        }
        if key == CONTROLLER_STATE_KEY {
            // Applied with the component state; on its own it only updates the editor.
            if let Some(s) = &self.state {
                main_thread(|| self.plugin.load_state(s, Some(&bytes)));
            }
            self.controller_state = Some(bytes);
        } else if key == STATE_KEY {
            if main_thread(|| {
                self.plugin
                    .load_state(&bytes, self.controller_state.as_deref())
            }) {
                self.state = Some(bytes);
            } else {
                eprintln!("{}: could not restore the plugin state", self.info.name);
            }
        }
    }

    fn take_data(&mut self) -> Vec<(String, String)> {
        let Some((now, ctrl)) = main_thread(|| self.plugin.save_state()) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        if self.state.as_ref() != Some(&now) {
            out.push((STATE_KEY.to_string(), encode(&now)));
            self.state = Some(now);
        }
        if ctrl.is_some() && self.controller_state != ctrl {
            out.push((
                CONTROLLER_STATE_KEY.to_string(),
                encode(ctrl.as_deref().unwrap()),
            ));
            self.controller_state = ctrl;
        }
        out
    }

    fn set_param(&mut self, id: &str, value: f32) {
        let Ok(id) = id.parse::<ParamID>() else {
            return;
        };
        let Ok(i) = self.scales.binary_search_by_key(&id, |s| s.0) else {
            return;
        };
        self.changes.set(id, to_normal(self.scales[i].1, value));
    }

    fn note(&mut self, pitch: u8, velocity: f32, on: bool) {
        let pitch = pitch.min(127);
        self.held[pitch as usize] = on;
        let velocity = velocity.clamp(0.0, 1.0);
        let (kind, body) = if on {
            (
                EventTypes_::kNoteOnEvent,
                Event__type0 {
                    noteOn: NoteOnEvent {
                        channel: 0,
                        pitch: pitch as i16,
                        tuning: 0.0,
                        velocity,
                        length: 0,
                        noteId: -1,
                    },
                },
            )
        } else {
            (
                EventTypes_::kNoteOffEvent,
                Event__type0 {
                    noteOff: NoteOffEvent {
                        channel: 0,
                        pitch: pitch as i16,
                        velocity,
                        noteId: -1,
                        tuning: 0.0,
                    },
                },
            )
        };
        self.events.push(Event {
            busIndex: 0,
            sampleOffset: 0,
            ppqPosition: 0.0,
            flags: 0,
            r#type: kind as u16,
            __field0: body,
        });
    }

    fn all_notes_off(&mut self) {
        for k in 0..128u8 {
            if self.held[k as usize] {
                self.note(k, 0.0, false);
            }
        }
    }

    /// The pitch wheel (-1..1) as the value of the parameter the plugin maps it to.
    fn pitch_bend(&mut self, bend: f32) {
        if let (Some(id), true) = (self.bend_param, bend.is_finite()) {
            self.changes
                .set(id, ((bend.clamp(-1.0, 1.0) + 1.0) * 0.5) as f64);
        }
    }

    /// The mod wheel (0..1) as the value of the parameter the plugin maps it to.
    fn mod_wheel(&mut self, amount: f32) {
        if let (Some(id), true) = (self.mod_param, amount.is_finite()) {
            self.changes.set(id, amount.clamp(0.0, 1.0) as f64);
        }
    }

    /// Fills the process context for the coming block: playing at the position the engine
    /// gave, or stopped when it gave none.
    fn update_context(&mut self) {
        match self.position.take() {
            Some(beats) if beats.is_finite() => {
                self.context.state |= (StatesAndFlags_::kPlaying
                    | StatesAndFlags_::kProjectTimeMusicValid
                    | StatesAndFlags_::kBarPositionValid)
                    as u32;
                self.set_beats(beats);
                self.context.projectTimeSamples =
                    (beats * 60.0 / self.context.tempo * self.sample_rate).round() as i64;
            }
            _ => self.context.state &= !(StatesAndFlags_::kPlaying as u32),
        }
    }

    fn set_beats(&mut self, beats: f64) {
        let c = &mut self.context;
        // Quarter notes per bar.
        let bar = (c.timeSigNumerator.max(1) as f64 * 4.0 / c.timeSigDenominator.max(1) as f64)
            .max(f64::EPSILON);
        c.projectTimeMusic = beats;
        c.barPositionMusic = (beats / bar).floor() * bar;
    }

    /// Whether the plugin has a sidechain input bus.
    pub(crate) fn has_sidechain(&self) -> bool {
        !self.inputs.aux.is_empty()
    }

    /// Leaves the buffers alone while the plugin is parked for a restart. `key` feeds the
    /// sidechain bus (silent without one).
    fn run(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        add: bool,
        key: Option<(&[f32], &[f32])>,
    ) {
        let plugin = &self.plugin;
        if !self.shared.may_process(|| plugin.stop_processing()) {
            return;
        }
        if !self.plugin.is_processing() && !self.plugin.start_processing() {
            return;
        }
        // Edits made in the plugin's editor reach its controller only: pass them on.
        let changes = &self.changes;
        self.shared.edits.take_forward(|id, v| changes.set(id, v));
        let frames = left.len().min(right.len());
        self.update_context();
        let mut at = 0;
        while at < frames {
            let n = (frames - at).min(MAX_FRAMES);
            let key = key.map(|(l, r)| (key_part(l, at, n), key_part(r, at, n)));
            self.run_chunk(&mut left[at..at + n], &mut right[at..at + n], add, key);
            at += n;
        }
    }

    fn run_chunk(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        add: bool,
        key: Option<(&[f32], &[f32])>,
    ) {
        let n = left.len();
        self.inputs.clear(n);
        if let Some((kl, kr)) = key {
            // SAFETY: as below; a key shorter than the block leaves the rest silent.
            fill_bus(&self.inputs.aux, kl, kr, n);
        }
        // SAFETY (here and below): channel pointers address `MAX_FRAMES` samples each and
        // `n <= MAX_FRAMES`; input channels are distinct, so one is written at a time.
        if self.inputs.main.len() == 1 {
            let l = unsafe { std::slice::from_raw_parts_mut(self.inputs.main[0], n) };
            for (o, (a, b)) in l.iter_mut().zip(left.iter().zip(right.iter())) {
                *o = 0.5 * (a + b);
            }
        } else if self.inputs.main.len() >= 2 {
            unsafe { std::slice::from_raw_parts_mut(self.inputs.main[0], n) }.copy_from_slice(left);
            unsafe { std::slice::from_raw_parts_mut(self.inputs.main[1], n) }
                .copy_from_slice(right);
        }
        self.outputs.clear(n);
        let ptr_of = |e: &ComWrapper<EventList>| {
            e.as_com_ref::<IEventList>()
                .map_or(ptr::null_mut(), |r| r.as_ptr())
        };
        let changes_of = |c: &ComWrapper<ParamChanges>| {
            c.as_com_ref::<IParameterChanges>()
                .map_or(ptr::null_mut(), |r| r.as_ptr())
        };
        let mut data = ProcessData {
            processMode: ProcessModes_::kRealtime as i32,
            symbolicSampleSize: SymbolicSampleSizes_::kSample32 as i32,
            numSamples: n as i32,
            numInputs: self.inputs.buffers.len() as i32,
            numOutputs: self.outputs.buffers.len() as i32,
            inputs: self.inputs.buffers.as_mut_ptr(),
            outputs: self.outputs.buffers.as_mut_ptr(),
            inputParameterChanges: changes_of(&self.changes),
            outputParameterChanges: changes_of(&self.out_changes),
            inputEvents: ptr_of(&self.events),
            outputEvents: ptr_of(&self.out_events),
            processContext: &mut self.context,
        };
        let r = unsafe { self.plugin.processor.process(&mut data) };
        self.events.clear();
        self.changes.clear();
        // Values the processor changed itself (its own automation, a gesture from its UI that
        // reached the processor first) are reported like editor edits.
        let edits = &self.shared.edits;
        self.out_changes.drain(|id, v| edits.record(id, v, false));
        self.context.projectTimeSamples += n as i64;
        self.context.continousTimeSamples += n as i64;
        if self.context.state & StatesAndFlags_::kPlaying as u32 != 0 {
            let beats = self.context.projectTimeMusic
                + n as f64 * self.context.tempo / 60.0 / self.context.sampleRate;
            self.set_beats(beats);
        }
        if r != kResultOk {
            return;
        }
        let (Some(l), Some(r)) = (self.outputs.main_channel(0), self.outputs.main_channel(1))
        else {
            return;
        };
        let (l, r) = unsafe {
            (
                std::slice::from_raw_parts(l, n),
                std::slice::from_raw_parts(r, n),
            )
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
}

pub(crate) struct Vst3Instrument(pub Processor);

impl Instrument for Vst3Instrument {
    fn latency(&self) -> usize {
        self.0.shared.latency.load(Ordering::Relaxed)
    }
    fn info(&self) -> &'static DeviceInfo {
        self.0.info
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
    fn pitch_bend(&mut self, bend: f32) {
        self.0.pitch_bend(bend);
    }
    fn mod_wheel(&mut self, amount: f32) {
        self.0.mod_wheel(amount);
    }
    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.0.run(left, right, true, None);
    }
    fn set_data(&mut self, key: &str, value: &str) {
        self.0.set_data(key, value);
    }
    fn set_tempo(&mut self, bpm: f32) {
        if bpm > 0.0 {
            self.0.context.tempo = bpm as f64;
        }
    }
    fn set_position(&mut self, beats: Option<f64>) {
        // The plugin's own sequencer or arpeggiator follows the song; `run_chunk` advances the
        // position through the block.
        self.0.position = beats;
    }
    fn take_data(&mut self) -> Vec<(String, String)> {
        self.0.take_data()
    }
}

pub(crate) struct Vst3Effect(pub Processor);

impl Effect for Vst3Effect {
    fn info(&self) -> &'static DeviceInfo {
        self.0.info
    }
    fn set_param(&mut self, id: &str, value: f32) {
        self.0.set_param(id, value);
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.0.run(left, right, false, None);
    }
    fn accepts_sidechain(&self) -> bool {
        self.0.has_sidechain()
    }
    fn process_sidechain(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        key_left: &[f32],
        key_right: &[f32],
    ) {
        self.0.run(left, right, false, Some((key_left, key_right)));
    }
    fn reset(&mut self) {
        // VST3 has no reset: stopping and restarting processing clears a plugin's tails.
        if self.0.plugin.is_processing() {
            unsafe { self.0.plugin.processor.setProcessing(0) };
            self.0.plugin.start_processing();
        }
    }
    fn latency(&self) -> usize {
        self.0.shared.latency.load(Ordering::Relaxed)
    }
    fn set_tempo(&mut self, bpm: f32) {
        if bpm > 0.0 {
            self.0.context.tempo = bpm as f64;
        }
    }
    fn set_position(&mut self, beats: f64) {
        self.0.position = Some(beats);
    }
    fn set_data(&mut self, key: &str, value: &str) {
        self.0.set_data(key, value);
    }
    fn take_data(&mut self) -> Vec<(String, String)> {
        self.0.take_data()
    }
}
