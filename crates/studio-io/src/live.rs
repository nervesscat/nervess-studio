//! [`Live`]: the studio's live input. It owns the MIDI and audio input ports, plays incoming
//! notes on the armed tracks' instruments straight away, turns mapped controllers into commands,
//! runs MIDI learn, and records.
//!
//! Live never edits the project itself: every change it wants (a mapped knob moved, a learned
//! mapping, a finished recording) comes back as a [`Command`] for the studio to run through its
//! session, so undo and the action log see it like any other edit. Controller moves arrive on
//! the event channel ([`LiveEvent`]); recordings are returned by [`Live::stop_recording`].
//!
//! Threads: MIDI callbacks run on the backend's thread and lock Live briefly; the audio input
//! callback never locks (it only feeds rings); the engine's live hook ([`Live::audio_hook`])
//! runs on the audio thread and reads atomics. Do not call into Live while holding a lock its
//! [`Clock`] or [`NoteSink`] takes.

use crate::audio::{
    self, AudioInputInfo, AudioInputs, AudioRecording, AudioStream, Input, InputChannels,
    InputMonitor,
};
use crate::capture::{self, CaptureBuffer};
use crate::controllers::feedback::{self, Feedback, TransportLights};
use crate::controllers::hui::HuiSurface;
use crate::controllers::mcu::McuSurface;
use crate::controllers::{self, Library, Outcome, Protocol, Surface, SurfaceView, TransportAction};
use crate::hook::{live_audio, LiveAudioControl};
use crate::input_route::{InputRoute, Routed};
use crate::learn::{self, DeviceLookup};
use crate::metronome::ClickControl;
use crate::midi::{MidiConnection, MidiInputs, MidiMessage, MidiPortInfo};
use crate::midi_out::{MidiOutputs, MidiSender, NoMidiOut};
use crate::monitor::{MidiMonitor, MonitorPage};
use crate::recorder::{MidiRecorder, MonitorMode, RecordSettings, MAX_PRE_ROLL_BARS};
use crate::step::{StepInput, Stepper};
use crate::IoError;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use studio_core::{Beats, ClipContent, Command, Id, MappingTarget, Project, TrackKind};
use studio_engine::LiveHook;

/// Device self-descriptions by kind.
pub type Devices = Box<dyn Fn(&str) -> Option<&'static studio_device::DeviceInfo> + Send>;

/// Plays live notes on a track's instrument now (the realtime engine's controller).
pub trait NoteSink: Send {
    fn note_on(&mut self, track: Id, pitch: u8, velocity: f32);
    fn note_off(&mut self, track: Id, pitch: u8);
}

/// No sound: notes are still recorded.
pub struct NoNotes;

impl NoteSink for NoNotes {
    fn note_on(&mut self, _: Id, _: u8, _: f32) {}
    fn note_off(&mut self, _: Id, _: u8) {}
}

/// Where the transport is now, as precisely as the studio knows it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct ClockReading {
    pub playing: bool,
    pub counting_in: bool,
    pub position_beats: Beats,
}

/// The transport, read from any thread (MIDI callbacks time notes with it).
pub trait Clock: Send + Sync {
    fn now(&self) -> ClockReading;

    /// Seconds on a monotonic clock, for timing notes played while the transport is stopped
    /// (capture MIDI). Tests override it.
    fn seconds(&self) -> f64 {
        static EPOCH: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
        EPOCH
            .get_or_init(std::time::Instant::now)
            .elapsed()
            .as_secs_f64()
    }
}

/// Something Live wants the studio to do.
#[derive(Debug, Clone, PartialEq)]
pub enum LiveEvent {
    /// A mapped controller moved: run `command` as a step of `gesture`
    /// (`Session::execute_gesture`), so one sweep is one undo step.
    Control { command: Command, gesture: String },
    /// MIDI learn caught a controller: run `command` (an `AddMidiMapping`).
    Learned { command: Command },
    /// Step input wrote a note or chord: run `command` (an `AddNotes`).
    Step { command: Command },
    /// Incoming MIDI, for activity lights.
    Midi { port: String, message: MidiMessage },
    /// A controller's transport or editing button: the studio carries it out.
    Transport(TransportAction),
    /// The status changed (a port came or went, a recording started or stopped).
    Status,
    /// The clock master's MIDI Time Code: the transport follows it (`set_timecode_follow`).
    Timecode { event: crate::sync::TimecodeEvent },
    /// The clock master started, stopped or moved its locator; `bpm` is its tempo as heard
    /// (once known). The studio's transport follows.
    Sync {
        event: crate::sync::ClockEvent,
        bpm: Option<f64>,
    },
}

/// The clock master the studio follows.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ClockInStatus {
    pub port: String,
    pub running: bool,
    /// The master's MIDI Time Code is followed instead of its clock (`set_timecode_follow`).
    pub timecode: bool,
    pub bpm: Option<f64>,
    pub beat: f64,
}

/// The selected recording input.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct AudioInputChoice {
    pub device: String,
    pub first_channel: u16,
    pub stereo: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordState {
    Idle,
    CountIn,
    Recording,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MidiPortStatus {
    pub id: String,
    pub name: String,
    pub connected: bool,
    /// What it lets through (filter, remap, transpose, thru).
    pub route: InputRoute,
}

/// Everything the UI shows about live input.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct IoStatus {
    /// Built with real ports (the `hardware` feature).
    pub hardware: bool,
    pub midi_inputs: Vec<MidiPortStatus>,
    pub audio_inputs: Vec<AudioInputInfo>,
    pub audio_input: Option<AudioInputChoice>,
    pub monitoring: bool,
    /// Linear peaks of the selected input since the last status.
    pub input_peak: [f32; 2],
    pub settings: RecordSettings,
    pub state: RecordState,
    pub record_start: Option<Beats>,
    pub learn: Option<MappingTarget>,
    /// Step input, while on: the clip, the cursor and the step.
    pub step_input: Option<StepInput>,
    /// Notes in the last phrase played while not recording: what `capture` would take.
    pub capture_notes: usize,
    /// The MIDI output the studio sends its clock to.
    pub clock_out: Option<String>,
    /// The MIDI Time Code rate the studio sends with its clock ("24", "25", "29.97", "30").
    pub clock_out_mtc: Option<String>,
    /// The MIDI input the studio follows as clock master, and what it hears from it.
    pub clock_in: Option<ClockInStatus>,
    /// The latency audio recordings compensate.
    pub latency: RecordLatency,
}

/// One connected controller.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ControllerStatus {
    pub port: String,
    /// The script it uses (`None`: plain MIDI).
    pub script: Option<String>,
    /// Whether the script was chosen by hand rather than detected.
    pub assigned: bool,
    /// How its keys and pads respond.
    pub velocity: controllers::VelocityCurve,
    pub view: Option<SurfaceView>,
}

/// The connected controllers and what they control.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ControllersStatus {
    pub focus: controllers::Focus,
    pub controllers: Vec<ControllerStatus>,
}

/// What a started recording needs from the transport.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct RecordStart {
    pub start: Beats,
    /// Beats of count-in to run before playing (0 when the transport was already playing).
    pub count_in_beats: Beats,
    /// Whether the transport was already playing (punching in on the fly).
    pub was_playing: bool,
    /// Pre-roll: the caller starts the transport here (before `start`) instead of counting in.
    pub play_from: Option<Beats>,
}

/// A finished recording: the commands that land it, and a summary for the action log.
#[derive(Debug, Clone, PartialEq)]
pub struct Recorded {
    pub commands: Vec<Command>,
    pub detail: serde_json::Value,
}

struct Recording {
    start: Beats,
    midi: Option<MidiRecorder>,
    audio: Option<(AudioRecording, Vec<Id>)>,
}

struct OpenInput {
    choice: AudioInputChoice,
    input: Input,
    /// Kept open while selected; dropped outside the lock.
    stream: Box<dyn AudioStream>,
}

struct Inner {
    midi: Box<dyn MidiInputs>,
    audio: Box<dyn AudioInputs>,
    notes: Box<dyn NoteSink>,
    clock: Arc<dyn Clock>,
    devices: Devices,
    tx: Sender<LiveEvent>,
    hardware: bool,
    ports: Vec<MidiPortInfo>,
    connections: Vec<(MidiPortInfo, Box<dyn MidiConnection>)>,
    /// Ports that were connected when they went away: they connect again when they come back.
    unplugged: Vec<String>,
    audio_devices: Vec<AudioInputInfo>,
    input: Option<OpenInput>,
    /// The monitor ring of the open input, until a hook takes it.
    pending_monitor: Option<rtrb::Consumer<f32>>,
    hook: Option<LiveAudioControl>,
    /// The MIDI output that gets the studio's clock, if any.
    clock_port: Option<String>,
    /// The MIDI Time Code rate sent with it, if any.
    clock_mtc: Option<crate::sync::MtcRate>,
    /// The MIDI input whose clock the transport follows, if any.
    clock_in: Option<String>,
    /// Follow the master's MIDI Time Code rather than its clock.
    timecode_follow: bool,
    timecode: crate::sync::TimecodeFollower,
    follower: crate::sync::ClockFollower,
    click: ClickControl,
    monitoring: bool,
    project: Arc<Project>,
    /// The track live notes go to when none is armed (the last one the UI played on).
    focus: Option<Id>,
    /// Sounding notes and the tracks they went to, so the note-off follows them.
    held: Vec<(u8, Vec<Id>)>,
    sustain: bool,
    sustained: Vec<u8>,
    last_cc: HashMap<(u8, u8), u8>,
    learn: Option<MappingTarget>,
    /// Controller scripts, the connected controllers by port id, and what they control.
    library: Library,
    surfaces: HashMap<String, Surface>,
    /// Mackie Control surfaces, by port id.
    mcus: HashMap<String, McuSurface>,
    /// HUI surfaces, by port id.
    huis: HashMap<String, HuiSurface>,
    /// Scripts chosen by hand, by port id (`None`: no script, plain MIDI).
    assigned: HashMap<String, Option<String>>,
    /// Soft takeover chosen by hand, by port id (else pickup, or jump for motorised faders).
    takeovers: HashMap<String, controllers::Takeover>,
    /// Velocity curves chosen by hand, by port id (else the script's).
    velocity: HashMap<String, controllers::VelocityCurve>,
    surface_focus: controllers::Focus,
    step: Option<Stepper>,
    /// Outputs back to the connected controllers, by input port id, with what they show.
    outputs: Box<dyn MidiOutputs>,
    feedback: HashMap<String, (Box<dyn MidiSender>, Feedback)>,
    settings: RecordSettings,
    recording: Option<Recording>,
    /// Notes played while not recording, for capture MIDI.
    heard: CaptureBuffer,
    recordings_dir: PathBuf,
    peaks: [f32; 2],
    /// The last messages from every input, for the MIDI monitor.
    monitor: MidiMonitor,
    /// Each input's filter, remap and thru (inputs without one pass everything).
    routes: BTreeMap<String, InputRoute>,
    /// The thru lanes of inputs that echo to an output port.
    thru: BTreeMap<String, studio_device::midi_out::MidiOut>,
    /// The output engine's monitor and sample rate, for its latency.
    output: Option<(studio_engine::Monitor, u32)>,
}

/// The latency audio recordings compensate, as the devices report it (`None`: not reported).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct RecordLatency {
    pub input_ms: Option<f64>,
    pub output_ms: Option<f64>,
    /// What a recording is moved earlier by: input plus output.
    pub compensation_ms: f64,
}

/// The studio's live input. Cheap to clone; every clone is the same input.
#[derive(Clone)]
pub struct Live(Arc<Mutex<Inner>>);

/// What `Live::new` needs.
pub struct LiveConfig {
    pub midi: Box<dyn MidiInputs>,
    pub audio: Box<dyn AudioInputs>,
    pub notes: Box<dyn NoteSink>,
    pub clock: Arc<dyn Clock>,
    /// Device self-descriptions by kind, for mapping ranges (`studio_engine::device_info`).
    pub devices: Devices,
    /// Where recorded WAV files go.
    pub recordings_dir: PathBuf,
    /// Whether the ports are real hardware.
    pub hardware: bool,
}

impl Live {
    /// Creates the live input and the channel its [`LiveEvent`]s arrive on.
    pub fn new(cfg: LiveConfig) -> (Self, Receiver<LiveEvent>) {
        let (tx, rx) = channel();
        let live = Self(Arc::new(Mutex::new(Inner {
            midi: cfg.midi,
            audio: cfg.audio,
            notes: cfg.notes,
            clock: cfg.clock,
            devices: cfg.devices,
            tx,
            hardware: cfg.hardware,
            ports: Vec::new(),
            connections: Vec::new(),
            unplugged: Vec::new(),
            audio_devices: Vec::new(),
            input: None,
            pending_monitor: None,
            hook: None,
            clock_port: None,
            clock_mtc: None,
            clock_in: None,
            timecode_follow: false,
            timecode: crate::sync::TimecodeFollower::new(),
            follower: crate::sync::ClockFollower::new(),
            click: ClickControl::default(),
            monitoring: false,
            project: Arc::new(Project::default()),
            focus: None,
            held: Vec::new(),
            sustain: false,
            sustained: Vec::new(),
            last_cc: HashMap::new(),
            learn: None,
            library: Library::default(),
            surfaces: HashMap::new(),
            mcus: HashMap::new(),
            huis: HashMap::new(),
            assigned: HashMap::new(),
            velocity: HashMap::new(),
            takeovers: HashMap::new(),
            surface_focus: controllers::Focus::default(),
            step: None,
            outputs: Box::new(NoMidiOut),
            feedback: HashMap::new(),
            settings: RecordSettings::default(),
            recording: None,
            heard: CaptureBuffer::default(),
            recordings_dir: cfg.recordings_dir,
            peaks: [0.0; 2],
            monitor: MidiMonitor::new(),
            routes: BTreeMap::new(),
            thru: BTreeMap::new(),
            output: None,
        })));
        let _ = live.rescan();
        (live, rx)
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        // A panic while holding the lock leaves plain data behind; carry on with it.
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Replaces the note sink (when the realtime engine starts or stops).
    pub fn set_note_sink(&self, notes: Box<dyn NoteSink>) {
        let old = {
            let mut i = self.lock();
            i.release_all();
            std::mem::replace(&mut i.notes, notes)
        };
        drop(old);
    }

    /// Follows the project: armed tracks, mappings, metronome. Call after every change.
    pub fn set_project(&self, project: &Project) {
        let mut i = self.lock();
        i.click.set(&project.metronome);
        if let Some(target) = &i.learn {
            if !target.exists(project) {
                i.learn = None;
            }
        }
        i.surface_focus.follow(project);
        // The monitoring mode follows the armed tracks on the next `tick`.
        if let Some(s) = &i.step {
            if project.clip(s.input.clip).is_none() {
                i.step = None;
            }
        }
        i.project = Arc::new(project.clone());
        i.send_feedback();
    }

    /// Where controller feedback (LEDs, motorised faders) goes; opens the outputs of the
    /// controllers already connected.
    pub fn set_midi_outputs(&self, outputs: Box<dyn MidiOutputs>) {
        let mut i = self.lock();
        i.outputs = outputs;
        i.feedback.clear();
        let ports: Vec<MidiPortInfo> = i.connections.iter().map(|(p, _)| p.clone()).collect();
        for p in ports {
            i.open_feedback(&p);
        }
        i.send_feedback();
    }

    /// Brings the controllers' lights up to date with the transport (call a few times a second).
    pub fn refresh_feedback(&self) {
        self.lock().send_feedback();
    }

    /// The engine's live hook (metronome, input monitoring) for an engine at `sample_rate`.
    /// Install it with `Controller::set_hook`; a new one replaces the old one's control.
    pub fn audio_hook(&self, sample_rate: f32) -> Box<dyn LiveHook> {
        let mut i = self.lock();
        let (hook, mut control) = live_audio(sample_rate, i.click.clone());
        if let Some(ring) = i.pending_monitor.take() {
            control.set_monitor(Some(InputMonitor::new(ring)));
        }
        control.set_monitor_gain(if i.monitoring { 1.0 } else { 0.0 });
        control.clock.set_port(i.clock_port.as_deref());
        control.clock.set_mtc(i.clock_mtc);
        i.hook = Some(control);
        Box::new(hook)
    }

    /// Follows the MIDI clock, Start / Stop / Continue and Song Position from input `port` (a
    /// drum machine or sequencer as master), or stops following (`None`).
    pub fn set_clock_in(&self, port: Option<String>) {
        let mut i = self.lock();
        i.follower = crate::sync::ClockFollower::new();
        i.clock_in = port;
        let _ = i.tx.send(LiveEvent::Status);
    }

    /// Sends MIDI clock (and Start / Stop / Song Position) to the output port `port`, or stops
    /// sending it (`None`).
    pub fn set_clock_out(&self, port: Option<String>) {
        let mut i = self.lock();
        if let Some(h) = i.hook.as_ref() {
            h.clock.set_port(port.as_deref());
        }
        i.clock_port = port;
    }

    /// Sends MIDI Time Code at `rate` with the clock, or stops it (`None`). Only while the clock
    /// goes out (`set_clock_out`).
    pub fn set_clock_out_mtc(&self, rate: Option<crate::sync::MtcRate>) {
        let mut i = self.lock();
        if let Some(h) = i.hook.as_ref() {
            h.clock.set_mtc(rate);
        }
        i.clock_mtc = rate;
    }

    /// Follows the clock master's MIDI Time Code (quarter frames and full frames) instead of its
    /// MIDI clock, so the transport runs where the master's timecode says. Needs a clock input
    /// (`set_clock_in`).
    pub fn set_timecode_follow(&self, on: bool) {
        let mut i = self.lock();
        i.timecode = crate::sync::TimecodeFollower::new();
        i.timecode_follow = on;
        let _ = i.tx.send(LiveEvent::Status);
    }

    /// Notices that the master's timecode has stopped (called on the server's tick).
    pub fn poll_timecode(&self) {
        let mut i = self.lock();
        if !i.timecode_follow || i.clock_in.is_none() {
            return;
        }
        if let Some(event) = i.timecode.poll(crate::sync::monotonic_micros()) {
            let _ = i.tx.send(LiveEvent::Timecode { event });
        }
    }

    /// Lists the ports again (devices plugged in or out), MIDI and audio.
    pub fn rescan(&self) -> Result<(), IoError> {
        self.rescan_midi()?;
        let mut i = self.lock();
        let audio = i.audio.devices()?;
        i.audio_devices = audio;
        Ok(())
    }

    /// Lists the MIDI ports again; cheap enough to call every few seconds. A connected
    /// controller that went away is closed (its sounding notes released) and remembered; when
    /// it comes back it is connected again, as it was.
    pub fn rescan_midi(&self) -> Result<(), IoError> {
        let (gone, back) = {
            let mut i = self.lock();
            let ports = i.midi.ports()?;
            let listed = |id: &str| ports.iter().any(|p| p.id == id);
            let mut gone = Vec::new();
            let mut at = 0;
            while at < i.connections.len() {
                if listed(&i.connections[at].0.id) {
                    at += 1;
                } else {
                    let (info, conn) = i.connections.remove(at);
                    i.unplugged.push(info.id);
                    gone.push(conn);
                }
            }
            if !gone.is_empty() {
                i.release_all();
            }
            let back: Vec<String> = i
                .unplugged
                .iter()
                .filter(|id| listed(id))
                .cloned()
                .collect();
            i.unplugged.retain(|id| !listed(id));
            let changed = i.ports != ports || !gone.is_empty();
            i.ports = ports;
            if changed {
                let _ = i.tx.send(LiveEvent::Status);
            }
            (gone, back)
        };
        // Closing a port can wait for its callback thread, which may be waiting for the lock.
        drop(gone);
        for id in back {
            self.connect_midi(&id)?;
        }
        Ok(())
    }

    /// Opens MIDI input `port`; its notes and controllers start arriving.
    pub fn connect_midi(&self, port: &str) -> Result<(), IoError> {
        let weak: Weak<Mutex<Inner>> = Arc::downgrade(&self.0);
        let mut i = self.lock();
        if i.connections.iter().any(|(p, _)| p.id == port) {
            return Ok(());
        }
        let info = i
            .ports
            .iter()
            .find(|p| p.id == port)
            .cloned()
            .ok_or_else(|| IoError::NoSuchPort(port.into()))?;
        let id = info.id.clone();
        let slot = i.monitor.port_index(&id);
        let conn = i.midi.connect(
            port,
            Box::new(move |micros, bytes| {
                if let Some(inner) = weak.upgrade() {
                    Live(inner).on_midi_bytes(&id, slot, micros, bytes);
                }
            }),
        )?;
        i.attach_surface(&info);
        i.open_feedback(&info);
        i.connections.push((info, conn));
        i.send_feedback();
        let _ = i.tx.send(LiveEvent::Status);
        Ok(())
    }

    pub fn disconnect_midi(&self, port: &str) {
        let conn = {
            let mut i = self.lock();
            i.unplugged.retain(|id| id != port);
            let at = i.connections.iter().position(|(p, _)| p.id == port);
            let conn = at.map(|at| i.connections.remove(at));
            i.surfaces.remove(port);
            i.mcus.remove(port);
            i.huis.remove(port);
            i.feedback.remove(port);
            let _ = i.tx.send(LiveEvent::Status);
            conn
        };
        // Closing a port can wait for its callback thread, which may be waiting for the lock.
        drop(conn);
    }

    /// Selects (or with `None` closes) the audio input recordings and monitoring use.
    pub fn set_audio_input(&self, choice: Option<AudioInputChoice>) -> Result<(), IoError> {
        let old = {
            let mut i = self.lock();
            let old = i.input.take();
            if let Some(c) = choice {
                let info = i
                    .audio_devices
                    .iter()
                    .find(|d| d.id == c.device)
                    .cloned()
                    .ok_or_else(|| IoError::NoSuchPort(c.device.clone()))?;
                let channels = InputChannels {
                    first: c.first_channel.min(info.channels.saturating_sub(1)),
                    stereo: c.stereo && info.channels > 1,
                };
                let (mut tap, input, monitor) = audio::input(info.sample_rate, channels);
                let stream = i
                    .audio
                    .open(&c.device, Box::new(move |data, ch| tap.process(data, ch)))?;
                let mut input = input;
                input.sample_rate = stream.sample_rate();
                match i.hook.as_mut() {
                    Some(h) => h.set_monitor(Some(InputMonitor::new(monitor))),
                    None => i.pending_monitor = Some(monitor),
                }
                i.input = Some(OpenInput {
                    choice: AudioInputChoice {
                        device: c.device,
                        first_channel: channels.first,
                        stereo: channels.stereo,
                    },
                    input,
                    stream,
                });
            } else if let Some(h) = i.hook.as_mut() {
                h.set_monitor(None);
            }
            let _ = i.tx.send(LiveEvent::Status);
            old
        };
        drop(old);
        Ok(())
    }

    /// Hear the selected input live (through the engine's hook): monitoring `On` or `Off`.
    pub fn set_monitoring(&self, on: bool) {
        let mut s = self.settings();
        s.monitor = if on {
            MonitorMode::On
        } else {
            MonitorMode::Off
        };
        self.set_settings(s);
    }

    pub fn settings(&self) -> RecordSettings {
        self.lock().settings
    }

    pub fn set_settings(&self, settings: RecordSettings) {
        let mut i = self.lock();
        i.settings = settings;
        // Off and On apply now; Auto (which reads the transport) on the next `tick`.
        if settings.monitor != MonitorMode::Auto {
            i.follow_monitoring();
        }
        let _ = i.tx.send(LiveEvent::Status);
    }

    /// Turns step input on (notes and chords played while not recording land in `clip`, a MIDI
    /// clip, at the cursor, which then moves on by a step) or off with `None`.
    pub fn set_step_input(&self, input: Option<StepInput>) -> Result<(), IoError> {
        let mut i = self.lock();
        if let Some(s) = &input {
            if !s.valid() {
                return Err(IoError::Invalid(
                    "step input needs a cursor >= 0, a step > 0 and a gate in 0..4".into(),
                ));
            }
            let midi = i
                .project
                .clip(s.clip)
                .is_some_and(|c| matches!(c.content, ClipContent::Midi { .. }));
            if !midi {
                return Err(IoError::Invalid(
                    "step input writes into a MIDI clip".into(),
                ));
            }
        }
        i.step = input.map(Stepper::new);
        let _ = i.tx.send(LiveEvent::Status);
        Ok(())
    }

    /// Moves the step input cursor by `steps` (1 = a rest, -1 = back a step).
    pub fn step_advance(&self, steps: i32) -> Result<(), IoError> {
        let mut i = self.lock();
        let s = i
            .step
            .as_mut()
            .ok_or_else(|| IoError::Invalid("step input is off".into()))?;
        s.advance(steps);
        let _ = i.tx.send(LiveEvent::Status);
        Ok(())
    }

    /// Arms MIDI learn: the next controller moved is mapped to `target`.
    pub fn learn(&self, target: Option<MappingTarget>) -> Result<(), IoError> {
        let mut i = self.lock();
        if let Some(t) = &target {
            if !t.exists(&i.project) {
                return Err(IoError::Invalid("that target does not exist".into()));
            }
        }
        i.learn = target;
        let _ = i.tx.send(LiveEvent::Status);
        Ok(())
    }

    /// Adds the user's controller scripts (`*.json` in `dir`); returns what could not be read.
    /// Connected controllers pick their scripts again.
    pub fn load_controller_scripts(&self, dir: &std::path::Path) -> Vec<String> {
        let mut i = self.lock();
        let errors = i.library.load_dir(dir);
        i.reattach_surfaces();
        errors
    }

    /// Adds (or replaces, by id) a controller script and saves it as `<id>.json` in `dir`, so
    /// it is there next time; connected controllers pick their scripts again.
    pub fn save_controller_script(
        &self,
        dir: &std::path::Path,
        script: controllers::ControllerProfile,
    ) -> Result<(), IoError> {
        script.validate().map_err(IoError::Invalid)?;
        let file: String = script
            .id
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '.' || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let json =
            serde_json::to_string_pretty(&script).map_err(|e| IoError::Invalid(e.to_string()))?;
        std::fs::create_dir_all(dir)
            .and_then(|_| std::fs::write(dir.join(format!("{file}.json")), json))
            .map_err(|e| IoError::Device(e.to_string()))?;
        let mut i = self.lock();
        i.library.add(script);
        i.reattach_surfaces();
        let _ = i.tx.send(LiveEvent::Status);
        Ok(())
    }

    /// A controller script by id, in full (to edit it).
    pub fn controller_script(&self, id: &str) -> Option<controllers::ControllerProfile> {
        self.lock().library.get(id).cloned()
    }

    /// The controller scripts known.
    pub fn controller_scripts(&self) -> Vec<controllers::ProfileSummary> {
        self.lock().library.summaries()
    }

    /// Chooses the script for a port by hand: `Some(Some(id))` that script, `Some(None)` none
    /// (plain MIDI), `None` back to detecting it by name.
    pub fn assign_controller(
        &self,
        port: &str,
        script: Option<Option<String>>,
    ) -> Result<(), IoError> {
        let mut i = self.lock();
        if let Some(Some(id)) = &script {
            if i.library.get(id).is_none() {
                return Err(IoError::Invalid(format!("no controller script {id:?}")));
            }
        }
        match script {
            Some(s) => i.assigned.insert(port.into(), s),
            None => i.assigned.remove(port),
        };
        i.reattach_surfaces();
        let _ = i.tx.send(LiveEvent::Status);
        Ok(())
    }

    /// Chooses what a port's knobs and faders do when they sit away from the value they control:
    /// `Some` that, `None` the default (pickup; jump for motorised faders).
    pub fn set_takeover(&self, port: &str, takeover: Option<controllers::Takeover>) {
        let mut i = self.lock();
        match takeover {
            Some(t) => i.takeovers.insert(port.into(), t),
            None => i.takeovers.remove(port),
        };
        i.reattach_surfaces();
        let _ = i.tx.send(LiveEvent::Status);
    }

    /// Chooses how a port's keys and pads respond: `Some` that curve, `None` the script's.
    pub fn set_velocity_curve(&self, port: &str, curve: Option<controllers::VelocityCurve>) {
        let mut i = self.lock();
        match curve {
            Some(c) => i.velocity.insert(port.into(), c),
            None => i.velocity.remove(port),
        };
        let _ = i.tx.send(LiveEvent::Status);
    }

    /// Points the controllers' knobs at a device (the UI's selection) or a track's first one.
    pub fn set_focus(&self, track: Option<Id>, device: Option<Id>) {
        let mut i = self.lock();
        let project = i.project.clone();
        i.surface_focus.select(&project, track, device);
        if let Some(t) = i.surface_focus.track {
            i.focus = Some(t);
        }
        i.send_feedback();
    }

    /// The connected controllers: port, script, and what they control now.
    pub fn controllers(&self) -> ControllersStatus {
        let i = self.lock();
        let lookup = i.lookup();
        let mut surfaces: Vec<ControllerStatus> = i
            .connections
            .iter()
            .map(|(p, _)| {
                let s = i.surfaces.get(&p.id);
                let mcu = i
                    .mcus
                    .get(&p.id)
                    .map(|m| m.profile.id.clone())
                    .or_else(|| i.huis.get(&p.id).map(|h| h.profile.id.clone()));
                ControllerStatus {
                    port: p.id.clone(),
                    script: s.map(|s| s.profile.id.clone()).or(mcu),
                    assigned: i.assigned.contains_key(&p.id),
                    velocity: i.velocity_curve(&p.id),
                    view: s.map(|s| s.view(&i.surface_focus, &i.project, &lookup)),
                }
            })
            .collect();
        surfaces.sort_by(|a, b| a.port.cmp(&b.port));
        ControllersStatus {
            focus: i.surface_focus.clone(),
            controllers: surfaces,
        }
    }

    /// A live note from the UI (the computer keyboard as piano). With `track` it plays there
    /// (and that track becomes where notes go while none is armed).
    pub fn note(&self, pitch: u8, velocity: f32, on: bool, track: Option<Id>) {
        let mut i = self.lock();
        if track.is_some() {
            i.focus = track;
        }
        if on {
            i.note_on(pitch.min(127), velocity, track);
        } else {
            i.note_off(pitch.min(127));
        }
    }

    /// Releases every live note (focus lost, transport panic).
    pub fn release_all(&self) {
        self.lock().release_all();
    }

    /// Handles one incoming MIDI message, as a MIDI callback does (without the monitor).
    pub fn on_midi(&self, port: &str, msg: MidiMessage) {
        self.lock().on_midi(port, msg);
    }

    /// What a port's callback does with its bytes: keeps them for the monitor (`slot` from
    /// `MidiMonitor::port_index`) and acts on what parses, under one lock.
    fn on_midi_bytes(&self, port: &str, slot: u16, micros: u64, bytes: &[u8]) {
        let mut i = self.lock();
        let status = bytes.first().copied().unwrap_or(0);
        // Clock and transport messages: to the clock follower when this port is the master;
        // otherwise they play nothing. Clock ticks (24 a beat) stay out of the monitor.
        // Timecode from the master, when the transport follows it: quarter frames (not shown in
        // the monitor, they come four to a frame) and full frames.
        let timecode =
            status == crate::sync::QUARTER_FRAME || (status == 0xf0 && bytes.get(1) == Some(&0x7f));
        if timecode && i.timecode_follow && i.clock_in.as_deref() == Some(port) {
            if status == 0xf0 {
                i.monitor.record(slot, bytes);
            }
            if let Some(event) = i.timecode.feed(crate::sync::monotonic_micros(), bytes) {
                let _ = i.tx.send(LiveEvent::Timecode { event });
            }
            return;
        }
        if matches!(status, 0xf8 | 0xfa | 0xfb | 0xfc | 0xf2) {
            if status != 0xf8 {
                i.monitor.record(slot, bytes);
            }
            if i.clock_in.as_deref() == Some(port) && !i.timecode_follow {
                if let Some(event) = i.follower.feed(micros, bytes) {
                    let bpm = i.follower.bpm_display();
                    let _ = i.tx.send(LiveEvent::Sync { event, bpm });
                }
            }
            return;
        }
        // The monitor shows what arrived; the route decides what plays.
        i.monitor.record(slot, bytes);
        // Mackie Control surfaces get the bytes whole (sysex included).
        if i.mcus.contains_key(port) {
            i.mcu(port, bytes);
            return;
        }
        if i.huis.contains_key(port) {
            i.hui(port, bytes);
            return;
        }
        let mut buf = [0u8; 3];
        let mut changed = None;
        if let Some(r) = i.routes.get(port) {
            match r.apply(bytes, &mut buf) {
                None => return,
                Some(Routed::Same(_)) => {}
                Some(Routed::Changed(b)) => changed = Some(b.len()),
            }
        }
        let bytes: &[u8] = match changed {
            Some(n) => &buf[..n],
            None => bytes,
        };
        if let Some(lane) = i.thru.get_mut(port) {
            lane.send_anywhere(std::time::Instant::now(), bytes);
        }
        if let Some(msg) = MidiMessage::parse(bytes) {
            i.on_midi(port, msg);
        }
    }

    /// Sets what input `port` lets through: channels, kinds, remap, transpose, thru. The plain
    /// route (the default) passes everything.
    pub fn set_input_route(&self, port: &str, route: InputRoute) -> Result<(), IoError> {
        route.validate().map_err(IoError::Invalid)?;
        let mut i = self.lock();
        match route.thru.as_deref().filter(|t| !t.is_empty()) {
            Some(out) => {
                let lane = i.thru.entry(port.to_string()).or_default();
                lane.set_port(out);
            }
            None => {
                i.thru.remove(port);
            }
        }
        if route.is_plain() {
            i.routes.remove(port);
        } else {
            i.routes.insert(port.to_string(), route);
        }
        let _ = i.tx.send(LiveEvent::Status);
        Ok(())
    }

    /// The MIDI monitor: messages from every connected input after sequence number `since`.
    pub fn midi_monitor(&self, since: u64) -> MonitorPage {
        self.lock().monitor.since(since)
    }

    /// Starts recording on every armed track: instrument tracks record MIDI, audio tracks the
    /// selected audio input. The caller then starts the transport, after
    /// [`RecordStart::count_in_beats`] of count-in.
    pub fn start_recording(&self) -> Result<RecordStart, IoError> {
        let mut i = self.lock();
        if i.recording.is_some() {
            return Err(IoError::Invalid("already recording".into()));
        }
        let p = i.project.clone();
        let armed = |kind| -> Vec<Id> {
            p.tracks
                .iter()
                .filter(|t| t.armed && t.kind == kind)
                .map(|t| t.id)
                .collect()
        };
        let (midi_tracks, audio_tracks) = (armed(TrackKind::Instrument), armed(TrackKind::Audio));
        if midi_tracks.is_empty() && audio_tracks.is_empty() {
            return Err(IoError::Invalid("arm a track to record on".into()));
        }
        if midi_tracks.is_empty() && i.input.is_none() {
            return Err(IoError::Invalid(
                "select an audio input to record audio".into(),
            ));
        }
        let now = i.clock.now();
        let was_playing = now.playing;
        let start = now.position_beats.max(0.0);
        let (num, den) = p.time_signature;
        let bar = num.max(1) as f64 * 4.0 / den.max(1) as f64;
        let pre_roll = i.settings.pre_roll_bars.min(MAX_PRE_ROLL_BARS) as f64 * bar;
        let play_from =
            (!was_playing && pre_roll > 0.0 && start > 0.0).then(|| (start - pre_roll).max(0.0));
        let count_in_beats = if !was_playing && play_from.is_none() && i.settings.count_in {
            p.metronome.count_in_bars as f64 * bar
        } else {
            0.0
        };
        let settings = i.settings;
        let loop_region = p.loop_region;
        let midi = (!midi_tracks.is_empty())
            .then(|| MidiRecorder::new(midi_tracks, start, settings, loop_region));
        let mut audio = None;
        if !audio_tracks.is_empty() {
            if let Some(open) = &i.input {
                let stamp = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis())
                    .unwrap_or(0);
                let name = p
                    .track(audio_tracks[0])
                    .map(|t| file_stem(&t.name))
                    .unwrap_or_default();
                // Two recordings in one millisecond (two studios, tests) must not share a file.
                static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
                let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let mut path = i.recordings_dir.join(format!("{name}-{stamp}.wav"));
                if seq > 0 || path.exists() {
                    path = i.recordings_dir.join(format!("{name}-{stamp}-{seq}.wav"));
                }
                let mut rec = AudioRecording::start(
                    &open.input,
                    audio_tracks[0],
                    &path,
                    start,
                    play_from.unwrap_or(start - count_in_beats),
                    p.tempo_bpm,
                    settings,
                    loop_region,
                )?;
                let ms = i.latency().compensation_ms;
                rec.set_latency((ms * open.input.sample_rate as f64 / 1000.0).round() as u64);
                audio = Some((rec, audio_tracks));
            }
        }
        i.recording = Some(Recording { start, midi, audio });
        i.send_feedback();
        i.click.set_recording(true);
        i.follow_monitoring();
        let _ = i.tx.send(LiveEvent::Status);
        Ok(RecordStart {
            start,
            count_in_beats,
            was_playing,
            play_from,
        })
    }

    /// Call every few milliseconds: applies the monitoring mode (armed tracks, transport) and,
    /// while recording, writes captured audio and notices loop wraps.
    pub fn tick(&self) -> Result<(), IoError> {
        let mut i = self.lock();
        i.follow_monitoring();
        let now = i.clock.now();
        if let Some(open) = i.input.as_ref() {
            let p = open.input.take_peaks();
            i.peaks = [i.peaks[0].max(p[0]), i.peaks[1].max(p[1])];
        }
        let Inner {
            recording, input, ..
        } = &mut *i;
        if let Some(rec) = recording.as_mut() {
            if let Some(m) = rec.midi.as_mut() {
                if !now.counting_in {
                    m.observe(now.position_beats);
                }
            }
            if let (Some((a, _)), Some(open)) = (rec.audio.as_mut(), input.as_mut()) {
                a.drain(&mut open.input)?;
            }
        }
        Ok(())
    }

    /// Whether the ports are real hardware (worth rescanning for plugged-in devices).
    pub fn is_hardware(&self) -> bool {
        self.lock().hardware
    }

    /// Whether a recording is running (counting in or recording).
    pub fn is_recording(&self) -> bool {
        self.lock().recording.is_some()
    }

    /// Stops the recording at the transport position now and returns what it recorded (empty if
    /// nothing was played). The caller runs the commands as one batch and stops the transport.
    pub fn stop_recording(&self) -> Result<Recorded, IoError> {
        let mut i = self.lock();
        let rec = i.recording.take();
        i.send_feedback();
        let Some(rec) = rec else {
            return Ok(Recorded {
                commands: Vec::new(),
                detail: serde_json::Value::Null,
            });
        };
        i.click.set_recording(false);
        i.follow_monitoring();
        let _ = i.tx.send(LiveEvent::Status);
        let now = i.clock.now();
        let end = if now.counting_in {
            rec.start
        } else {
            now.position_beats
        };
        let mut commands = Vec::new();
        let mut midi_detail = serde_json::Value::Null;
        if let Some(m) = rec.midi {
            midi_detail = serde_json::json!({
                "tracks": m.tracks(),
                "notes": m.note_count(),
                "passes": m.passes(),
            });
            commands.extend(m.finish(end));
        }
        let mut audio_detail = serde_json::Value::Null;
        if let Some((a, tracks)) = rec.audio {
            let open = i
                .input
                .as_mut()
                .ok_or_else(|| IoError::Invalid("the audio input closed".into()))?;
            let device = open.choice.device.clone();
            if let Some(cmd) = a.finish(&mut open.input)? {
                if let Command::RecordAudio { source, .. } = &cmd {
                    audio_detail = serde_json::json!({
                        "tracks": tracks, "file": source, "input": device,
                    });
                }
                for &t in &tracks {
                    let mut c = cmd.clone();
                    if let Command::RecordAudio { track, .. } = &mut c {
                        *track = t;
                    }
                    commands.push(c);
                }
            }
        }
        let s = i.settings;
        let detail = serde_json::json!({
            "start": rec.start,
            "end": end,
            "mode": s.mode,
            "quantize": s.quantize,
            "punch": s.punch(),
            "loop": i.project.loop_region,
            "tempo_bpm": i.project.tempo_bpm,
            "midi": midi_detail,
            "audio": audio_detail,
        });
        Ok(Recorded { commands, detail })
    }

    /// Capture MIDI: turns the last phrase played while not recording into a clip, as one
    /// `RecordMidi` per target track (run them as one batch: one undo step). The target is
    /// `track` if given, else the armed instrument tracks, else the track last played on.
    /// Played along with the transport, notes keep their beats; played while stopped, the
    /// first lands on `start` (default: the playhead, on the nearest beat) and the rest follow
    /// at the tempo. The record settings' mode and quantise apply. `Ok(None)` when nothing
    /// was played; what is captured leaves the buffer.
    pub fn capture(
        &self,
        track: Option<Id>,
        start: Option<Beats>,
    ) -> Result<Option<Recorded>, IoError> {
        let mut i = self.lock();
        if i.recording.is_some() {
            return Err(IoError::Invalid(
                "recording now: stop the recording first".into(),
            ));
        }
        if let Some(s) = start {
            if !(s.is_finite() && s >= 0.0) {
                return Err(IoError::Invalid("start must be a beat >= 0".into()));
            }
        }
        let tracks = match track {
            Some(t) => match i.project.track(t) {
                Some(tr) if tr.kind == TrackKind::Instrument => vec![t],
                Some(tr) => {
                    return Err(IoError::Invalid(format!(
                        "{} is not an instrument track",
                        tr.name
                    )))
                }
                None => return Err(IoError::Invalid(format!("no track {t}"))),
            },
            None => i.armed_instruments(),
        };
        if tracks.is_empty() {
            return Err(IoError::Invalid(
                "play something on an instrument track first, then capture it".into(),
            ));
        }
        let now = i.clock.now();
        let seconds = i.clock.seconds();
        if i.heard.phrase_len(seconds) == 0 {
            return Ok(None);
        }
        let anchor = start.unwrap_or_else(|| now.position_beats.max(0.0).round());
        let phrase = i.heard.take_phrase(seconds, transport_beat(now));
        let s = i.settings;
        let Some(placed) = capture::place(&phrase, &i.project, anchor, s.quantize) else {
            return Ok(None);
        };
        let _ = i.tx.send(LiveEvent::Status);
        let commands = tracks
            .iter()
            .map(|&track| Command::RecordMidi {
                track,
                start: placed.start,
                length: placed.length,
                mode: s.mode,
                takes: vec![placed.notes.clone()],
            })
            .collect();
        let detail = serde_json::json!({
            "capture": true,
            "start": placed.start,
            "end": placed.start + placed.length,
            "placed": if placed.at_transport_beats { "transport_beats" } else { "tempo" },
            "mode": s.mode,
            "quantize": s.quantize,
            "tempo_bpm": i.project.tempo_bpm,
            "midi": {
                "tracks": tracks,
                "notes": placed.notes.len(),
                "passes": 1,
            },
        });
        Ok(Some(Recorded { commands, detail }))
    }

    /// How many notes [`Live::capture`] would take now.
    pub fn capture_notes(&self) -> usize {
        let i = self.lock();
        i.heard.phrase_len(i.clock.seconds())
    }

    pub fn status(&self) -> IoStatus {
        let mut i = self.lock();
        let peaks = std::mem::take(&mut i.peaks);
        let peaks = match i.input.as_ref() {
            Some(o) => {
                let p = o.input.take_peaks();
                [peaks[0].max(p[0]), peaks[1].max(p[1])]
            }
            None => [0.0; 2],
        };
        let now = i.clock.now();
        let state = match (&i.recording, now.counting_in) {
            (None, _) => RecordState::Idle,
            (Some(_), true) => RecordState::CountIn,
            (Some(_), false) => RecordState::Recording,
        };
        IoStatus {
            hardware: i.hardware,
            midi_inputs: i
                .ports
                .iter()
                .map(|p| MidiPortStatus {
                    id: p.id.clone(),
                    name: p.name.clone(),
                    connected: i.connections.iter().any(|(c, _)| c.id == p.id),
                    route: i.routes.get(&p.id).cloned().unwrap_or_default(),
                })
                .collect(),
            audio_inputs: i.audio_devices.clone(),
            audio_input: i.input.as_ref().map(|o| o.choice.clone()),
            monitoring: i.monitoring,
            input_peak: peaks,
            settings: i.settings,
            state,
            record_start: i.recording.as_ref().map(|r| r.start),
            learn: i.learn.clone(),
            step_input: i.step.as_ref().map(|s| s.input),
            capture_notes: i.heard.phrase_len(i.clock.seconds()),
            clock_out: i.clock_port.clone(),
            clock_out_mtc: i.clock_mtc.map(|r| r.name().to_string()),
            clock_in: i.clock_in.clone().map(|port| ClockInStatus {
                port,
                running: if i.timecode_follow {
                    i.timecode.running()
                } else {
                    i.follower.running()
                },
                timecode: i.timecode_follow,
                bpm: i.follower.bpm_display(),
                beat: i.follower.beat(),
            }),
            latency: i.latency(),
        }
    }

    /// The output engine whose latency recordings add to the input's (again after it reopens).
    pub fn set_output(&self, monitor: studio_engine::Monitor, sample_rate: u32) {
        self.lock().output = Some((monitor, sample_rate.max(1)));
    }
}

impl Inner {
    /// The transport position a live note was played at: now, less the MIDI latency
    /// compensation (the player heard the music that much late).
    fn played_at_beat(&self, pos: Beats) -> Beats {
        let off = self.settings.midi_offset_seconds();
        if off == 0.0 {
            return pos;
        }
        let p = &self.project;
        p.seconds_to_beats(p.beats_to_seconds(pos) - off)
    }

    /// Whether the selected input should be heard now, by the monitoring mode.
    fn hears_input(&self) -> bool {
        match self.settings.monitor {
            MonitorMode::Off => false,
            MonitorMode::On => true,
            MonitorMode::Auto => {
                let armed = self
                    .project
                    .tracks
                    .iter()
                    .any(|t| t.armed && t.kind == TrackKind::Audio);
                armed && (self.recording.is_some() || !self.clock.now().playing)
            }
        }
    }

    /// Applies the monitoring mode to the hook; says so when what is heard changes.
    fn follow_monitoring(&mut self) {
        let on = self.hears_input();
        if let Some(h) = &self.hook {
            h.set_monitor_gain(if on { 1.0 } else { 0.0 });
        }
        if on != self.monitoring {
            self.monitoring = on;
            let _ = self.tx.send(LiveEvent::Status);
        }
    }

    fn latency(&self) -> RecordLatency {
        let input_ms = self.input.as_ref().and_then(|o| {
            o.stream
                .latency_frames()
                .map(|f| f as f64 * 1000.0 / o.input.sample_rate.max(1) as f64)
        });
        let output_ms = self
            .output
            .as_ref()
            .and_then(|(m, rate)| m.output_latency_ms(*rate));
        RecordLatency {
            input_ms,
            output_ms,
            compensation_ms: input_ms.unwrap_or(0.0) + output_ms.unwrap_or(0.0),
        }
    }

    fn lookup(&self) -> impl Fn(&str) -> Option<&'static studio_device::DeviceInfo> + '_ {
        |k| (self.devices)(k)
    }

    /// The velocity curve of a port: chosen by hand, else its script's.
    fn velocity_curve(&self, port: &str) -> controllers::VelocityCurve {
        self.velocity.get(port).copied().unwrap_or_else(|| {
            self.surfaces
                .get(port)
                .map(|s| s.profile.velocity)
                .unwrap_or_default()
        })
    }

    /// Gives a newly connected port its controller script.
    fn attach_surface(&mut self, port: &MidiPortInfo) {
        if let Some((_, fb)) = self.feedback.get_mut(&port.id) {
            fb.clear();
        }
        let profile = match self.assigned.get(&port.id) {
            Some(Some(id)) => self.library.get(id),
            Some(None) => None,
            None => self.library.detect(&port.name),
        };
        self.surfaces.remove(&port.id);
        self.mcus.remove(&port.id);
        self.huis.remove(&port.id);
        match profile {
            Some(p) if p.protocol == Protocol::Hui => {
                self.huis
                    .insert(port.id.clone(), HuiSurface::new(p.clone()));
            }
            Some(p) if p.protocol == Protocol::Mackie => {
                self.mcus
                    .insert(port.id.clone(), McuSurface::new(p.clone()));
            }
            Some(p) => {
                let mut s = Surface::new(p.clone());
                if let Some(t) = self.takeovers.get(&port.id) {
                    s.takeover = *t;
                }
                self.surfaces.insert(port.id.clone(), s);
            }
            None => {}
        }
    }

    /// Opens the output back to the controller on input `port`, if it has one.
    fn open_feedback(&mut self, port: &MidiPortInfo) {
        self.feedback.remove(&port.id);
        let outs = self.outputs.ports().unwrap_or_default();
        let Some(id) = feedback::matching_output(&port.name, &outs) else {
            return;
        };
        if let Ok(out) = self.outputs.open(&id) {
            self.feedback
                .insert(port.id.clone(), (out, Feedback::default()));
        }
    }

    /// Sends each controller what changed on its lights and faders.
    fn send_feedback(&mut self) {
        if self.feedback.is_empty() {
            return;
        }
        let lights = TransportLights {
            playing: self.clock.now().playing,
            recording: self.recording.is_some(),
        };
        let devices = &self.devices;
        let lookup = |k: &str| devices(k);
        for (port, (out, fb)) in self.feedback.iter_mut() {
            if let Some(m) = self.mcus.get_mut(port) {
                for msg in m.feedback(&self.surface_focus, &self.project, lights, &lookup) {
                    let _ = out.send(&msg);
                }
                continue;
            }
            if let Some(h) = self.huis.get_mut(port) {
                for msg in h.feedback(&self.surface_focus, &self.project, lights, &lookup) {
                    let _ = out.send(&msg);
                }
                continue;
            }
            let Some(s) = self.surfaces.get(port) else {
                continue;
            };
            let now = feedback::state(&s.profile, &self.surface_focus, &self.project, lights);
            for m in fb.changes(now) {
                let _ = out.send(&m);
            }
        }
    }

    fn reattach_surfaces(&mut self) {
        let ports: Vec<MidiPortInfo> = self.connections.iter().map(|(p, _)| p.clone()).collect();
        for p in ports {
            self.attach_surface(&p);
        }
    }

    /// Lets the port's controller script handle `msg`; returns whether it did. MIDI learn and
    /// learned mappings come first: a mapped CC does what it was mapped to.
    fn surface(&mut self, port: &str, msg: MidiMessage) -> bool {
        if let MidiMessage::ControlChange { channel, cc, .. } = msg {
            let mapped = self
                .project
                .midi_mappings
                .iter()
                .any(|m| learn::matches(m, channel, cc));
            if self.learn.is_some() || mapped {
                return false;
            }
        }
        let Some(surface) = self.surfaces.get_mut(port) else {
            return false;
        };
        let Some(action) = surface.profile.interpret(&msg) else {
            return false;
        };
        let project = self.project.clone();
        let devices = &self.devices;
        let lookup = |k: &str| devices(k);
        let outcomes = surface.handle(action, &mut self.surface_focus, &project, &lookup);
        self.run_outcomes(outcomes);
        true
    }

    /// Carries out what a controller asked for.
    fn run_outcomes(&mut self, outcomes: Vec<Outcome>) {
        for o in outcomes {
            match o {
                Outcome::Command { command, gesture } => {
                    let _ = self.tx.send(LiveEvent::Control { command, gesture });
                }
                Outcome::Transport(t) => {
                    let _ = self.tx.send(LiveEvent::Transport(t));
                }
                Outcome::Note {
                    pitch, velocity: 0, ..
                } => self.note_off(pitch),
                Outcome::Note {
                    track,
                    pitch,
                    velocity,
                } => self.note_on(pitch, velocity as f32 / 127.0, Some(track)),
                Outcome::Focus => {
                    if let Some(t) = self.surface_focus.track {
                        self.focus = Some(t);
                    }
                    let _ = self.tx.send(LiveEvent::Status);
                    self.send_feedback();
                }
            }
        }
    }

    /// One message from a HUI surface.
    fn hui(&mut self, port: &str, bytes: &[u8]) {
        let project = self.project.clone();
        let devices = &self.devices;
        let lookup = |k: &str| devices(k);
        let Some(h) = self.huis.get_mut(port) else {
            return;
        };
        let outcomes = h.handle(bytes, &mut self.surface_focus, &project, &lookup);
        let focus_moved = outcomes.contains(&Outcome::Focus);
        self.run_outcomes(outcomes);
        if !focus_moved {
            self.send_feedback();
        }
    }

    /// One message from a Mackie Control surface.
    fn mcu(&mut self, port: &str, bytes: &[u8]) {
        let project = self.project.clone();
        let devices = &self.devices;
        let lookup = |k: &str| devices(k);
        let Some(m) = self.mcus.get_mut(port) else {
            return;
        };
        let (outcomes, replies) = m.handle(bytes, &mut self.surface_focus, &project, &lookup);
        if let Some((out, _)) = self.feedback.get_mut(port) {
            for r in replies {
                let _ = out.send(&r);
            }
        }
        let focus_moved = outcomes.contains(&Outcome::Focus);
        self.run_outcomes(outcomes);
        if !focus_moved {
            self.send_feedback();
        }
    }

    fn armed_instruments(&self) -> Vec<Id> {
        let armed: Vec<Id> = self
            .project
            .tracks
            .iter()
            .filter(|t| t.armed && t.kind == TrackKind::Instrument)
            .map(|t| t.id)
            .collect();
        if !armed.is_empty() {
            return armed;
        }
        self.focus
            .filter(|f| {
                self.project
                    .track(*f)
                    .is_some_and(|t| t.kind == TrackKind::Instrument)
            })
            .into_iter()
            .collect()
    }

    fn on_midi(&mut self, port: &str, msg: MidiMessage) {
        let msg = match msg {
            MidiMessage::NoteOn {
                channel,
                pitch,
                velocity,
            } => MidiMessage::NoteOn {
                channel,
                pitch,
                velocity: self.velocity_curve(port).apply(velocity),
            },
            other => other,
        };
        let _ = self.tx.send(LiveEvent::Midi {
            port: port.into(),
            message: msg,
        });
        // A control surface script may take the message (transport buttons, pads).
        if self.surface(port, msg) {
            return;
        }
        match msg {
            MidiMessage::NoteOn {
                pitch, velocity, ..
            } => self.note_on(pitch, velocity as f32 / 127.0, None),
            MidiMessage::NoteOff { pitch, .. } => self.note_off(pitch),
            MidiMessage::ControlChange { channel, cc, value } => self.control(channel, cc, value),
            _ => {}
        }
    }

    fn note_on(&mut self, pitch: u8, velocity: f32, track: Option<Id>) {
        let velocity = velocity.clamp(0.0, 1.0);
        let tracks = match track {
            Some(t) => vec![t],
            None => self.armed_instruments(),
        };
        // A pitch already sounding ends first.
        self.end_note(pitch);
        self.sustained.retain(|p| *p != pitch);
        for &t in &tracks {
            self.notes.note_on(t, pitch, velocity);
        }
        self.held.push((pitch, tracks));
        if self.recording.is_none() {
            if let Some(s) = self.step.as_mut() {
                s.note_on(pitch, velocity);
            }
        }
        let now = self.clock.now();
        let played = self.played_at_beat(now.position_beats);
        match self.recording.as_mut() {
            Some(r) => {
                if let Some(m) = r.midi.as_mut() {
                    m.note_on(pitch, velocity, played);
                }
            }
            None => {
                let at = self.clock.seconds();
                self.heard.note_on(pitch, velocity, at, transport_beat(now));
                // The count of notes to capture changed.
                let _ = self.tx.send(LiveEvent::Status);
            }
        }
    }

    fn note_off(&mut self, pitch: u8) {
        // Step input follows the keys, not the pedal.
        if let Some(command) = self.step.as_mut().and_then(|s| s.note_off(pitch)) {
            let _ = self.tx.send(LiveEvent::Step { command });
            let _ = self.tx.send(LiveEvent::Status);
        }
        if self.sustain {
            if self.held.iter().any(|h| h.0 == pitch) && !self.sustained.contains(&pitch) {
                self.sustained.push(pitch);
            }
            return;
        }
        self.end_note(pitch);
    }

    fn end_note(&mut self, pitch: u8) {
        if let Some(at) = self.held.iter().position(|h| h.0 == pitch) {
            let (pitch, tracks) = self.held.remove(at);
            for t in tracks {
                self.notes.note_off(t, pitch);
            }
            let now = self.clock.now();
            let played = self.played_at_beat(now.position_beats);
            match self.recording.as_mut() {
                Some(r) => {
                    if let Some(m) = r.midi.as_mut() {
                        m.note_off(pitch, played);
                    }
                }
                None => {
                    let at = self.clock.seconds();
                    self.heard.note_off(pitch, at, transport_beat(now));
                }
            }
        }
    }

    fn release_all(&mut self) {
        self.sustain = false;
        self.sustained.clear();
        let pitches: Vec<u8> = self.held.iter().map(|h| h.0).collect();
        for p in pitches {
            self.end_note(p);
        }
    }

    fn control(&mut self, channel: u8, cc: u8, value: u8) {
        // Channel mode messages (120..127) are not controls: never learnt or mapped. All Sound
        // Off, All Notes Off and the mode changes (which imply it) release every live note.
        if cc >= 120 {
            if cc == 120 || cc >= 123 {
                self.release_all();
            }
            return;
        }
        let last = self.last_cc.insert((channel, cc), value);
        if let Some(target) = self.learn.take() {
            let _ = self.tx.send(LiveEvent::Learned {
                command: learn::learned(target, channel, cc),
            });
            let _ = self.tx.send(LiveEvent::Status);
            return;
        }
        let project = self.project.clone();
        let mapped: Vec<_> = project
            .midi_mappings
            .iter()
            .filter(|m| learn::matches(m, channel, cc))
            .collect();
        if mapped.is_empty() {
            // Unmapped sustain pedal: hold notes.
            if cc == 64 {
                self.sustain = value >= 64;
                if !self.sustain {
                    for p in std::mem::take(&mut self.sustained) {
                        self.end_note(p);
                    }
                }
            }
            return;
        }
        let lookup = self.lookup();
        let devices: DeviceLookup = &lookup;
        let mut events = Vec::new();
        for m in mapped {
            if learn::is_toggle(&m.target, &project, devices) {
                // Buttons: flip on the press only.
                let pressed = value >= 64 && last.is_none_or(|l| l < 64);
                if !pressed {
                    continue;
                }
            }
            if let Some(command) = learn::command_for(m, value, &project, devices) {
                events.push(LiveEvent::Control {
                    command,
                    gesture: format!("midi-mapping:{}", m.id),
                });
            }
        }
        drop(lookup);
        for e in events {
            let _ = self.tx.send(e);
        }
    }
}

/// The beat a note was played at, when the transport was playing it.
fn transport_beat(now: ClockReading) -> Option<Beats> {
    (now.playing && !now.counting_in).then_some(now.position_beats)
}

/// A file-name-safe stem from a track name.
fn file_stem(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect();
    let s = s.trim_matches('-').to_lowercase();
    if s.is_empty() {
        "recording".into()
    } else {
        s.chars().take(40).collect()
    }
}
