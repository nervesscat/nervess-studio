//! A CLAP plugin running as a studio device: preallocated event and audio buffers, notes and
//! parameter changes queued as events, and the device traits on top.
//!
//! Nothing here allocates after construction: the event queue has a fixed capacity (excess notes
//! are dropped, a repeated parameter overwrites its queued value) and the audio buffers are
//! sized for [`MAX_FRAMES`]; longer blocks are processed in pieces.

use super::plugin::{Plugin, Port};
use crate::live::{self, main_thread, Control, Registration, Shared};
use crate::sidechain::{fill_bus, key_part};
use crate::state::{decode, encode, STATE_KEY};
use clap_sys::audio_buffer::clap_audio_buffer;
use clap_sys::events::{
    clap_event_header, clap_event_midi, clap_event_note, clap_event_note_expression,
    clap_event_param_value, clap_event_transport, clap_input_events, clap_output_events,
    CLAP_CORE_EVENT_SPACE_ID, CLAP_EVENT_MIDI, CLAP_EVENT_NOTE_EXPRESSION, CLAP_EVENT_NOTE_OFF,
    CLAP_EVENT_NOTE_ON, CLAP_EVENT_PARAM_VALUE, CLAP_EVENT_TRANSPORT, CLAP_NOTE_EXPRESSION_TUNING,
    CLAP_TRANSPORT_HAS_BEATS_TIMELINE, CLAP_TRANSPORT_HAS_TEMPO, CLAP_TRANSPORT_HAS_TIME_SIGNATURE,
    CLAP_TRANSPORT_IS_PLAYING,
};
use clap_sys::ext::note_ports::{CLAP_NOTE_DIALECT_CLAP, CLAP_NOTE_DIALECT_MIDI};
use clap_sys::fixedpoint::CLAP_BEATTIME_FACTOR;
use clap_sys::id::clap_id;
use clap_sys::process::{clap_process, CLAP_PROCESS_ERROR};
use std::ffi::c_void;
use std::mem::size_of;
use std::ptr;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use studio_device::{DeviceInfo, Effect, Instrument};

/// Most frames handed to the plugin in one process call.
pub(crate) const MAX_FRAMES: usize = 1024;
/// Events queued between two blocks.
const MAX_EVENTS: usize = 2048;
/// Semitones of a full pitch-wheel throw, for plugins that take bends as tuning expressions.
const BEND_RANGE: f64 = 2.0;

#[repr(C)]
#[derive(Clone, Copy)]
union Event {
    header: clap_event_header,
    note: clap_event_note,
    midi: clap_event_midi,
    expression: clap_event_note_expression,
    param: clap_event_param_value,
}

fn header(size: usize, type_: u16) -> clap_event_header {
    clap_event_header {
        size: size as u32,
        time: 0,
        space_id: CLAP_CORE_EVENT_SPACE_ID,
        type_,
        flags: 0,
    }
}

struct Events {
    list: Vec<Event>,
}

impl Events {
    fn push(&mut self, e: Event) -> bool {
        if self.list.len() < self.list.capacity() {
            self.list.push(e);
            true
        } else {
            false
        }
    }

    fn set_param(&mut self, id: clap_id, cookie: *mut c_void, value: f64) {
        // A value already queued for the parameter is replaced: only the latest one matters.
        for e in &mut self.list {
            // SAFETY: every event starts with its header.
            if unsafe { e.header.type_ } == CLAP_EVENT_PARAM_VALUE
                && unsafe { e.param.param_id } == id
            {
                e.param.value = value;
                return;
            }
        }
        self.push(Event {
            param: clap_event_param_value {
                header: header(size_of::<clap_event_param_value>(), CLAP_EVENT_PARAM_VALUE),
                param_id: id,
                cookie,
                note_id: -1,
                port_index: -1,
                channel: -1,
                key: -1,
                value,
            },
        });
    }
}

unsafe extern "C" fn events_size(list: *const clap_input_events) -> u32 {
    let ev = &*((*list).ctx as *const Events);
    ev.list.len() as u32
}

unsafe extern "C" fn events_get(
    list: *const clap_input_events,
    index: u32,
) -> *const clap_event_header {
    let ev = &*((*list).ctx as *const Events);
    ev.list
        .get(index as usize)
        .map_or(ptr::null(), |e| &e.header as *const _)
}

/// Events the plugin sends back: parameter values it changed itself (from its editor) are
/// recorded for the control side; the rest (note ends, gestures) are dropped.
unsafe extern "C" fn events_push(
    list: *const clap_output_events,
    e: *const clap_event_header,
) -> bool {
    let (Some(list), Some(h)) = (list.as_ref(), e.as_ref()) else {
        return false;
    };
    if h.space_id == CLAP_CORE_EVENT_SPACE_ID
        && h.type_ == CLAP_EVENT_PARAM_VALUE
        && h.size as usize >= size_of::<clap_event_param_value>()
    {
        let p = &*(e as *const clap_event_param_value);
        if let Some(shared) = (list.ctx as *const Shared).as_ref() {
            shared.edits.record(p.param_id, p.value, false);
        }
    }
    true
}

/// One side's audio ports: a flat sample store, per-channel pointers into it, and the CLAP
/// buffers pointing at those.
struct Ports {
    _samples: Vec<f32>,
    _channels: Vec<*mut f32>,
    buffers: Vec<clap_audio_buffer>,
    /// The main port's channel pointers (empty when there is no port).
    main: Vec<*mut f32>,
    all: Vec<*mut f32>,
    /// The sidechain port's channel pointers: the first non-main port (empty without one).
    aux: Vec<*mut f32>,
}

impl Ports {
    fn new(ports: &[Port], sidechain: bool) -> Ports {
        let total: usize = ports.iter().map(|p| p.channels as usize).sum();
        let mut samples = vec![0.0f32; total * MAX_FRAMES];
        let base = samples.as_mut_ptr();
        let all: Vec<*mut f32> = (0..total)
            .map(|c| unsafe { base.add(c * MAX_FRAMES) })
            .collect();
        let mut channels = all.clone();
        let main_index = ports.iter().position(|p| p.main).unwrap_or(0);
        let mut buffers = Vec::with_capacity(ports.len());
        let aux_index = sidechain
            .then(|| ports.iter().position(|p| !p.main && p.channels > 0))
            .flatten();
        let mut main = Vec::new();
        let mut aux = Vec::new();
        let mut at = 0;
        for (i, p) in ports.iter().enumerate() {
            let n = p.channels as usize;
            if i == main_index {
                main = all[at..at + n].to_vec();
            }
            if Some(i) == aux_index {
                aux = all[at..at + n].to_vec();
            }
            buffers.push(clap_audio_buffer {
                data32: unsafe { channels.as_mut_ptr().add(at) },
                data64: ptr::null_mut(),
                channel_count: p.channels,
                latency: 0,
                constant_mask: 0,
            });
            at += n;
        }
        Ports {
            _samples: samples,
            _channels: channels,
            buffers,
            main,
            all,
            aux,
        }
    }

    fn clear(&mut self, frames: usize) {
        for c in &self.all {
            unsafe { std::slice::from_raw_parts_mut(*c, frames) }.fill(0.0);
        }
    }

    /// Channel `i` of the main port (its last channel when it has fewer: a mono port serves
    /// both sides).
    fn main_channel(&self, i: usize) -> Option<*mut f32> {
        self.main
            .get(i.min(self.main.len().saturating_sub(1)))
            .copied()
    }
}

/// The control side of a CLAP instance (see [`live`]).
struct ClapControl {
    plugin: Arc<Plugin>,
    sample_rate: f64,
    /// Parameter values as last read from the plugin, to tell which a rescan changed.
    values: Vec<(clap_id, f64)>,
    #[cfg(feature = "editor")]
    name: &'static str,
    #[cfg(feature = "editor")]
    editor: Option<super::gui::ClapEditor>,
}

#[cfg(feature = "editor")]
impl Drop for ClapControl {
    fn drop(&mut self) {
        if let Some(e) = self.editor.take() {
            main_thread(|| e.close(&self.plugin));
        }
    }
}

impl Control for ClapControl {
    fn idle(&mut self, shared: &Shared) {
        let plugin = self.plugin.clone();
        let host = plugin.host();
        if host.callback.swap(false, Ordering::AcqRel) {
            self.plugin.on_main_thread();
        }
        if host.tail_changed.swap(false, Ordering::AcqRel) {
            let tail = match self.plugin.tail() {
                Some(u32::MAX) => usize::MAX,
                Some(t) => t as usize,
                None => 0,
            };
            shared.tail.store(tail, Ordering::Relaxed);
        }
        // Values the plugin changed itself (it loaded a state or a preset of its own) become
        // edits, so the project follows.
        if host.params_rescan.swap(false, Ordering::AcqRel) {
            for (id, last) in &mut self.values {
                if let Some(now) = self.plugin.param_value(*id) {
                    if now != *last {
                        *last = now;
                        shared.edits.record(*id, now, false);
                    }
                }
            }
        }
        #[cfg(feature = "editor")]
        {
            super::gui::run_loop(&self.plugin);
            if let Some(e) = &mut self.editor {
                if !e.idle(&self.plugin) {
                    self.close_editor();
                }
            }
        }
        if host.restart.swap(false, Ordering::AcqRel) {
            shared.restart.store(true, Ordering::Release);
        }
        shared.restart_if_parked(|| {
            self.plugin.deactivate();
            self.plugin
                .activate(self.sample_rate, MAX_FRAMES as u32)
                .ok()?;
            Some(self.plugin.latency() as usize)
        });
    }

    fn studio_value(&self, _id: u32, raw: f64) -> f32 {
        raw as f32
    }

    fn save(&mut self) -> Vec<(String, String)> {
        self.plugin
            .save_state()
            .map(|b| vec![(STATE_KEY.to_string(), encode(&b))])
            .unwrap_or_default()
    }

    #[cfg(feature = "editor")]
    fn has_editor(&self) -> bool {
        super::gui::has_editor(&self.plugin)
    }

    #[cfg(feature = "editor")]
    fn open_editor(&mut self) -> Result<(), String> {
        if self.editor.is_none() {
            self.editor = Some(super::gui::ClapEditor::open(&self.plugin, self.name)?);
        }
        Ok(())
    }

    #[cfg(feature = "editor")]
    fn close_editor(&mut self) {
        if let Some(e) = self.editor.take() {
            e.close(&self.plugin);
        }
    }

    #[cfg(feature = "editor")]
    fn editor_open(&self) -> bool {
        self.editor.is_some()
    }
}

pub(crate) struct Processor {
    /// First, so the control side lets go before the plugin is destroyed.
    _registration: Registration,
    shared: Arc<Shared>,
    plugin: Arc<Plugin>,
    info: &'static DeviceInfo,
    events: Box<Events>,
    inputs: Ports,
    outputs: Ports,
    /// Parameter cookies by id, sorted, for building value events.
    cookies: Vec<(clap_id, *mut c_void)>,
    transport: clap_event_transport,
    held: [bool; 128],
    /// Notes go as MIDI (the plugin takes no CLAP notes).
    midi: bool,
    /// The plugin takes MIDI at all: pitch bend and mod wheel go as MIDI then, else the bend
    /// becomes a tuning expression of each note.
    midi_ok: bool,
    /// The pitch wheel, -1..1.
    bend: f32,
    /// Where the transport is (beats) for the block about to run, when it plays.
    position: Option<f64>,
    sample_rate: f64,
    steady_time: i64,
    /// The state last loaded from or handed to the project, to report only changes.
    state: Option<Vec<u8>>,
}

// SAFETY: see `Plugin`; the raw pointers point into buffers this struct owns.
unsafe impl Send for Processor {}

impl Processor {
    /// Activates `plugin` at `sample_rate`, prepares its buffers and registers it with the
    /// control side under `tag`. Main thread.
    pub fn new(
        plugin: Plugin,
        info: &'static DeviceInfo,
        sample_rate: f32,
        effect: bool,
        tag: u64,
    ) -> Result<Processor, String> {
        main_thread(|| Self::new_main(plugin, info, sample_rate, effect, tag))
    }

    fn new_main(
        plugin: Plugin,
        info: &'static DeviceInfo,
        sample_rate: f32,
        effect: bool,
        tag: u64,
    ) -> Result<Processor, String> {
        let ins = plugin.audio_ports(true, effect);
        let outs = plugin.audio_ports(false, effect);
        if outs.iter().all(|p| p.channels == 0) {
            return Err(format!("{} has no audio output", info.name));
        }
        let dialects = plugin.note_dialects();
        let midi = dialects & CLAP_NOTE_DIALECT_CLAP == 0 && dialects & CLAP_NOTE_DIALECT_MIDI != 0;
        let mut cookies: Vec<(clap_id, *mut c_void)> = info
            .params
            .iter()
            .filter_map(|p| p.id.parse().ok())
            .map(|id| (id, ptr::null_mut()))
            .collect();
        cookies.sort_by_key(|c| c.0);
        if plugin.host().pool_exec.load(Ordering::Acquire) != 0 {
            super::pool::start();
        }
        plugin.activate(sample_rate as f64, MAX_FRAMES as u32)?;
        let latency = plugin.latency() as usize;
        let plugin = Arc::new(plugin);
        let shared = Shared::new(
            tag,
            info.kind,
            latency,
            cookies.iter().map(|c| c.0).collect(),
        );
        let registration = live::register(
            shared.clone(),
            Box::new(ClapControl {
                values: cookies
                    .iter()
                    .map(|c| (c.0, plugin.param_value(c.0).unwrap_or(f64::NAN)))
                    .collect(),
                plugin: plugin.clone(),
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
            events: Box::new(Events {
                list: Vec::with_capacity(MAX_EVENTS),
            }),
            inputs: Ports::new(&ins, true),
            outputs: Ports::new(&outs, false),
            cookies,
            transport: clap_event_transport {
                header: header(size_of::<clap_event_transport>(), CLAP_EVENT_TRANSPORT),
                flags: CLAP_TRANSPORT_HAS_TEMPO | CLAP_TRANSPORT_HAS_TIME_SIGNATURE,
                song_pos_beats: 0,
                song_pos_seconds: 0,
                tempo: 120.0,
                tempo_inc: 0.0,
                loop_start_beats: 0,
                loop_end_beats: 0,
                loop_start_seconds: 0,
                loop_end_seconds: 0,
                bar_start: 0,
                bar_number: 0,
                tsig_num: 4,
                tsig_denom: 4,
            },
            held: [false; 128],
            midi,
            midi_ok: dialects & CLAP_NOTE_DIALECT_MIDI != 0,
            bend: 0.0,
            position: None,
            sample_rate: sample_rate as f64,
            steady_time: 0,
            state: None,
        })
    }

    fn set_data(&mut self, key: &str, value: &str) {
        if key != STATE_KEY || value.is_empty() {
            return;
        }
        match decode(value) {
            // Our own state coming back from the project (after `take_data`): nothing to load.
            Some(bytes) if self.state.as_ref() == Some(&bytes) => {}
            Some(bytes) if main_thread(|| self.plugin.load_state(&bytes)) => {
                self.state = Some(bytes)
            }
            _ => eprintln!("{}: could not restore the plugin state", self.info.name),
        }
    }

    fn take_data(&mut self) -> Vec<(String, String)> {
        match main_thread(|| self.plugin.save_state()) {
            Some(now) if self.state.as_ref() != Some(&now) => {
                let text = encode(&now);
                self.state = Some(now);
                vec![(STATE_KEY.to_string(), text)]
            }
            _ => Vec::new(),
        }
    }

    fn set_param(&mut self, id: &str, value: f32) {
        let Ok(id) = id.parse::<clap_id>() else {
            return;
        };
        let Ok(i) = self.cookies.binary_search_by_key(&id, |c| c.0) else {
            return;
        };
        let cookie = self.cookies[i].1;
        self.events.set_param(id, cookie, value as f64);
    }

    fn note(&mut self, pitch: u8, velocity: f32, on: bool) {
        let key = pitch.min(127);
        self.held[key as usize] = on;
        let e = if self.midi {
            let vel = (velocity.clamp(0.0, 1.0) * 127.0).round() as u8;
            Event {
                midi: clap_event_midi {
                    header: header(size_of::<clap_event_midi>(), CLAP_EVENT_MIDI),
                    port_index: 0,
                    data: [
                        if on { 0x90 } else { 0x80 },
                        key,
                        if on { vel.max(1) } else { 0 },
                    ],
                },
            }
        } else {
            Event {
                note: clap_event_note {
                    header: header(
                        size_of::<clap_event_note>(),
                        if on {
                            CLAP_EVENT_NOTE_ON
                        } else {
                            CLAP_EVENT_NOTE_OFF
                        },
                    ),
                    note_id: -1,
                    port_index: 0,
                    channel: 0,
                    key: key as i16,
                    velocity: velocity.clamp(0.0, 1.0) as f64,
                },
            }
        };
        self.events.push(e);
        if on && !self.midi_ok && self.bend != 0.0 {
            self.tuning(key);
        }
    }

    fn midi_event(&mut self, data: [u8; 3]) {
        self.events.push(Event {
            midi: clap_event_midi {
                header: header(size_of::<clap_event_midi>(), CLAP_EVENT_MIDI),
                port_index: 0,
                data,
            },
        });
    }

    /// The current bend as the tuning expression of the note on `key`.
    fn tuning(&mut self, key: u8) {
        self.events.push(Event {
            expression: clap_event_note_expression {
                header: header(
                    size_of::<clap_event_note_expression>(),
                    CLAP_EVENT_NOTE_EXPRESSION,
                ),
                expression_id: CLAP_NOTE_EXPRESSION_TUNING,
                note_id: -1,
                port_index: 0,
                channel: 0,
                key: key as i16,
                value: self.bend as f64 * BEND_RANGE,
            },
        });
    }

    fn pitch_bend(&mut self, bend: f32) {
        let bend = if bend.is_finite() {
            bend.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        if bend == self.bend {
            return;
        }
        self.bend = bend;
        if self.midi_ok {
            let v = (((bend + 1.0) * 8192.0).round() as i32).clamp(0, 16383) as u16;
            self.midi_event([0xE0, (v & 0x7F) as u8, (v >> 7) as u8]);
        } else {
            for k in 0..128u8 {
                if self.held[k as usize] {
                    self.tuning(k);
                }
            }
        }
    }

    fn mod_wheel(&mut self, amount: f32) {
        if self.midi_ok && amount.is_finite() {
            let v = (amount.clamp(0.0, 1.0) * 127.0).round() as u8;
            self.midi_event([0xB0, 1, v]);
        }
    }

    /// Fills the transport for the coming block: playing at the position the engine gave, or
    /// stopped when it gave none.
    fn update_transport(&mut self) {
        let t = &mut self.transport;
        match self.position.take() {
            Some(beats) if beats.is_finite() => {
                t.flags |= CLAP_TRANSPORT_HAS_BEATS_TIMELINE | CLAP_TRANSPORT_IS_PLAYING;
                set_beats(t, beats);
            }
            _ => t.flags &= !CLAP_TRANSPORT_IS_PLAYING,
        }
    }

    /// Moves a playing transport on by `frames` (between the pieces of a long block).
    fn advance_transport(&mut self, frames: usize) {
        let t = &mut self.transport;
        if t.flags & CLAP_TRANSPORT_IS_PLAYING != 0 {
            let beats = t.song_pos_beats as f64 / CLAP_BEATTIME_FACTOR as f64
                + frames as f64 / self.sample_rate * t.tempo / 60.0;
            set_beats(t, beats);
        }
    }

    fn all_notes_off(&mut self) {
        for k in 0..128u8 {
            if self.held[k as usize] {
                self.note(k, 0.0, false);
            }
        }
    }

    /// Runs the plugin over `left`/`right`: their samples are its main input; its main output is
    /// added to them (`add`) or replaces them.
    /// Returns false (leaving the buffers alone) while the plugin is parked for a restart.
    /// Whether the plugin has a sidechain input port.
    pub(crate) fn has_sidechain(&self) -> bool {
        !self.inputs.aux.is_empty()
    }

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
        let frames = left.len().min(right.len());
        self.update_transport();
        let mut at = 0;
        while at < frames {
            let n = (frames - at).min(MAX_FRAMES);
            if at > 0 {
                self.advance_transport(MAX_FRAMES);
            }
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
        let in_events = clap_input_events {
            ctx: (&*self.events as *const Events).cast_mut().cast(),
            size: Some(events_size),
            get: Some(events_get),
        };
        let out_events = clap_output_events {
            ctx: Arc::as_ptr(&self.shared).cast_mut().cast(),
            try_push: Some(events_push),
        };
        let process = clap_process {
            steady_time: self.steady_time,
            frames_count: n as u32,
            transport: &self.transport,
            audio_inputs: self.inputs.buffers.as_ptr(),
            audio_outputs: self.outputs.buffers.as_mut_ptr(),
            audio_inputs_count: self.inputs.buffers.len() as u32,
            audio_outputs_count: self.outputs.buffers.len() as u32,
            in_events: &in_events,
            out_events: &out_events,
        };
        let status = self.plugin.process(&process);
        self.events.list.clear();
        self.steady_time += n as i64;
        if status == CLAP_PROCESS_ERROR {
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
            for (o, s) in left.iter_mut().zip(l.iter()) {
                *o += s;
            }
            for (o, s) in right.iter_mut().zip(r.iter()) {
                *o += s;
            }
        } else {
            left.copy_from_slice(l);
            right.copy_from_slice(r);
        }
    }
}

/// Song position `beats` in a transport, with the bar it falls in (by its time signature).
fn set_beats(t: &mut clap_event_transport, beats: f64) {
    let beats = beats.max(0.0);
    let per_bar = t.tsig_num.max(1) as f64 * 4.0 / t.tsig_denom.max(1) as f64;
    let bar = (beats / per_bar).floor();
    t.song_pos_beats = (beats * CLAP_BEATTIME_FACTOR as f64) as i64;
    t.bar_number = bar as i32;
    t.bar_start = (bar * per_bar * CLAP_BEATTIME_FACTOR as f64) as i64;
}

pub(crate) struct ClapInstrument(pub Processor);

impl Instrument for ClapInstrument {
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
        let start = self.0.position;
        self.0.run(left, right, true, None);
        // The engine may render a block in several calls (at note events) but tells the
        // position once: the next call carries on from where this one ended.
        if let Some(beats) = start {
            let frames = left.len().min(right.len()) as f64;
            self.0.position =
                Some(beats + frames / self.0.sample_rate * self.0.transport.tempo / 60.0);
        }
    }
    fn set_position(&mut self, beats: Option<f64>) {
        self.0.position = beats;
    }
    fn set_data(&mut self, key: &str, value: &str) {
        self.0.set_data(key, value);
    }
    fn set_tempo(&mut self, bpm: f32) {
        if bpm > 0.0 {
            self.0.transport.tempo = bpm as f64;
        }
    }
    fn take_data(&mut self) -> Vec<(String, String)> {
        self.0.take_data()
    }
}

pub(crate) struct ClapEffect(pub Processor);

impl Effect for ClapEffect {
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
    fn set_position(&mut self, beats: f64) {
        self.0.position = Some(beats);
    }
    fn reset(&mut self) {
        if self.0.plugin.is_processing() {
            self.0.plugin.reset();
        }
    }
    fn latency(&self) -> usize {
        self.0.shared.latency.load(Ordering::Relaxed)
    }
    fn set_tempo(&mut self, bpm: f32) {
        if bpm > 0.0 {
            self.0.transport.tempo = bpm as f64;
        }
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
    use super::super::{describe_entry, fake};
    use super::*;
    use crate::leak_info;
    use std::path::Path;

    #[test]
    fn an_instrument_rendered_in_pieces_keeps_playing_through_the_block() {
        let desc = describe_entry(fake::entry(), Path::new("/fake.clap"))
            .unwrap()
            .remove(1);
        let plugin = Plugin::create(fake::entry(), &desc.id).unwrap();
        let p = Processor::new(plugin, leak_info(&desc), 48_000.0, true, 0).unwrap();
        let mut i = ClapInstrument(p);
        let (mut l, mut r) = (vec![0.0; 256], vec![0.0; 256]);
        i.set_position(Some(4.0));
        // Split at a note event, as the engine does: the second piece starts 96 frames on.
        i.render(&mut l[..96], &mut r[..96]);
        i.render(&mut l[96..], &mut r[96..]);
        let t = i.0.transport;
        assert_ne!(t.flags & CLAP_TRANSPORT_IS_PLAYING, 0);
        let beats = t.song_pos_beats as f64 / CLAP_BEATTIME_FACTOR as f64;
        assert!((beats - (4.0 + 96.0 / 24_000.0)).abs() < 1e-6, "{beats}");
        i.set_position(None);
        i.render(&mut l, &mut r);
        assert_eq!(i.0.transport.flags & CLAP_TRANSPORT_IS_PLAYING, 0);
    }

    #[test]
    fn transport_plays_where_the_engine_says_and_stops_when_it_says_nothing() {
        let desc = describe_entry(fake::entry(), Path::new("/fake.clap"))
            .unwrap()
            .remove(1);
        let plugin = Plugin::create(fake::entry(), &desc.id).unwrap();
        let mut p = Processor::new(plugin, leak_info(&desc), 48_000.0, true, 0).unwrap();
        let (mut l, mut r) = (vec![0.0; 64], vec![0.0; 64]);
        p.position = Some(9.5);
        p.run(&mut l, &mut r, false, None);
        let t = p.transport;
        assert_ne!(t.flags & CLAP_TRANSPORT_IS_PLAYING, 0);
        assert_eq!(t.song_pos_beats, (9.5 * CLAP_BEATTIME_FACTOR as f64) as i64);
        assert_eq!(t.bar_number, 2);
        assert_eq!(t.bar_start, 8 * CLAP_BEATTIME_FACTOR);

        // A block longer than the plugin's maximum moves the position on between pieces.
        let (mut l, mut r) = (vec![0.0; MAX_FRAMES + 10], vec![0.0; MAX_FRAMES + 10]);
        p.position = Some(0.0);
        p.run(&mut l, &mut r, false, None);
        let beats = p.transport.song_pos_beats as f64 / CLAP_BEATTIME_FACTOR as f64;
        let want = MAX_FRAMES as f64 / 48_000.0 * 2.0; // 120 bpm
        assert!((beats - want).abs() < 1e-6, "{beats}");

        let (mut l, mut r) = (vec![0.0; 64], vec![0.0; 64]);
        p.run(&mut l, &mut r, false, None);
        assert_eq!(p.transport.flags & CLAP_TRANSPORT_IS_PLAYING, 0);
    }

    #[test]
    fn bends_become_tuning_expressions_for_plugins_without_midi() {
        let desc = describe_entry(fake::entry(), Path::new("/fake.clap"))
            .unwrap()
            .remove(0);
        let plugin = Plugin::create(fake::entry(), &desc.id).unwrap();
        let mut p = Processor::new(plugin, leak_info(&desc), 48_000.0, false, 0).unwrap();
        assert!(!p.midi_ok, "the fake synth has no note ports");
        p.note(60, 1.0, true);
        p.note(64, 1.0, true);
        p.pitch_bend(0.5);
        p.pitch_bend(0.5);
        p.mod_wheel(1.0);
        let tunings: Vec<(i16, f64)> = p
            .events
            .list
            .iter()
            .filter(|e| unsafe { e.header.type_ } == CLAP_EVENT_NOTE_EXPRESSION)
            .map(|e| unsafe { (e.expression.key, e.expression.value) })
            .collect();
        assert_eq!(tunings, [(60, 1.0), (64, 1.0)], "once per held note");
        // A note started while bent starts bent.
        p.note(67, 1.0, true);
        let last = p.events.list.last().unwrap();
        assert_eq!(unsafe { last.expression.key }, 67);
        assert_eq!(
            p.events.list.len(),
            6,
            "3 notes, 3 tunings, no MIDI for the mod wheel"
        );
    }
}
