//! Live input in the studio (`studio-io`): the [`Io`] the state holds, the clock and note sink
//! it reaches the engine through, and [`run`], which carries out what live input asks for
//! (mapped controllers, MIDI learn) and keeps the sockets up to date.
//!
//! Lock order: `studio`, then `Live`'s own lock, then `audio`. `Live` reads the transport and
//! plays notes through [`ServerClock`] and [`ServerNotes`], which take only the audio lock;
//! nothing calls into `Live` while holding the audio lock.

use crate::state::{AppState, Shared};
use crate::transport::Audio;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use studio_core::{Actor, Id, Project, Source};
use studio_io::{Clock, ClockReading, Live, LiveConfig, LiveEvent, NoteSink};

/// Reads the engine's transport for live input.
pub struct ServerClock {
    audio: Arc<Shared<Audio>>,
}

impl Clock for ServerClock {
    fn now(&self) -> ClockReading {
        let s = self.audio.lock().unwrap().status();
        ClockReading {
            playing: s.playing,
            counting_in: s.counting_in,
            position_beats: s.position_beats,
        }
    }
}

/// Plays live notes on the engine, straight away.
pub struct ServerNotes {
    audio: Arc<Shared<Audio>>,
}

impl NoteSink for ServerNotes {
    fn note_on(&mut self, track: Id, pitch: u8, velocity: f32) {
        self.audio.lock().unwrap().note_on(track, pitch, velocity);
    }
    fn note_off(&mut self, track: Id, pitch: u8) {
        self.audio.lock().unwrap().note_off(track, pitch);
    }
}

pub struct Io {
    pub live: Live,
    /// Sends what external instruments play to the MIDI output ports.
    pub midi_out: studio_io::OutputPump,
    events: Mutex<Option<Receiver<LiveEvent>>>,
    /// Where the user's controller scripts are kept.
    pub scripts_dir: std::path::PathBuf,
}

impl Io {
    /// Live input on this build's ports (none without the `hardware` feature).
    pub fn new(audio: Arc<Shared<Audio>>, data_dir: &Path) -> Self {
        let (midi, audio_in, hardware) = studio_io::system_ports();
        let mut io = Self::with_ports(audio, data_dir, midi, audio_in, hardware);
        io.midi_out = studio_io::OutputPump::start(studio_io::system_outputs());
        io.live.set_midi_outputs(studio_io::system_outputs());
        io
    }

    /// Live input on given ports (tests use fakes). Installs the metronome and input monitoring
    /// on the engine's audio thread.
    pub fn with_ports(
        audio: Arc<Shared<Audio>>,
        data_dir: &Path,
        midi: Box<dyn studio_io::MidiInputs>,
        audio_in: Box<dyn studio_io::AudioInputs>,
        hardware: bool,
    ) -> Self {
        let (live, events) = Live::new(LiveConfig {
            midi,
            audio: audio_in,
            notes: Box::new(ServerNotes {
                audio: audio.clone(),
            }),
            clock: Arc::new(ServerClock {
                audio: audio.clone(),
            }),
            devices: Box::new(studio_engine::device_info),
            recordings_dir: data_dir.join("recordings"),
            hardware,
        });
        let scripts_dir = data_dir.join("controllers");
        for e in live.load_controller_scripts(&scripts_dir) {
            eprintln!("controller script: {e}");
        }
        let io = Self {
            scripts_dir,
            live,
            midi_out: studio_io::OutputPump::start(Box::new(studio_io::midi_out::NoMidiOut)),
            events: Mutex::new(Some(events)),
        };
        io.install_hook(&audio);
        io
    }

    /// Puts the metronome and input monitoring on the engine's audio thread; again after the
    /// output is reopened (a new engine starts without them).
    pub fn install_hook(&self, audio: &Shared<Audio>) {
        // The inputs follow the output's audio API (it may have changed with this open).
        let _ = self.live.rescan();
        let (rate, monitor) = {
            let a = audio.lock().unwrap();
            (a.sample_rate(), a.monitor())
        };
        self.live.set_output(monitor, rate);
        let hook = self.live.audio_hook(rate as f32);
        audio.lock().unwrap().set_hook(Some(hook));
    }

    /// Follows the project (call with every change).
    pub fn set_project(&self, p: &Project) {
        self.live.set_project(p);
    }

    /// The `{type:"io"}` socket message.
    pub fn status_msg(&self) -> Value {
        let mut v = serde_json::to_value(self.live.status()).unwrap_or(Value::Null);
        v["type"] = json!("io");
        v
    }

    /// The `{type:"controllers"}` socket message: the scripts, the focus and the connected
    /// controllers (as `GET /api/io/controllers`).
    pub fn controllers_msg(&self) -> Value {
        let mut v = serde_json::to_value(self.live.controllers()).unwrap_or(Value::Null);
        v["scripts"] = serde_json::to_value(self.live.controller_scripts()).unwrap_or(Value::Null);
        v["type"] = json!("controllers");
        v
    }

    /// Takes the event channel (once); [`run`] does.
    pub fn take_events(&self) -> Option<Receiver<LiveEvent>> {
        self.events.lock().unwrap().take()
    }
}

/// Carries out one live event; returns whether the IO status should be sent.
pub fn handle(st: &AppState, e: LiveEvent) -> bool {
    let me = Actor::human();
    match e {
        LiveEvent::Control { command, gesture } => {
            let ok = st
                .studio
                .lock()
                .unwrap()
                .session
                .execute_gesture(&me, Source::Ui, command, &gesture)
                .is_ok();
            if ok {
                st.changed();
            }
            false
        }
        LiveEvent::Learned { command } | LiveEvent::Step { command } => {
            let ok = st
                .studio
                .lock()
                .unwrap()
                .session
                .execute(&me, Source::Ui, command)
                .is_ok();
            if ok {
                st.changed();
            }
            true
        }
        LiveEvent::Midi { port, message } => {
            let (kind, channel, number, value) = match message {
                studio_io::MidiMessage::NoteOn {
                    channel,
                    pitch,
                    velocity,
                } => ("note_on", channel, pitch, velocity),
                studio_io::MidiMessage::NoteOff { channel, pitch } => {
                    ("note_off", channel, pitch, 0)
                }
                studio_io::MidiMessage::ControlChange { channel, cc, value } => {
                    ("cc", channel, cc, value)
                }
                _ => return false,
            };
            st.broadcast(&json!({
                "type": "midi_in", "port": port, "kind": kind,
                "channel": channel, "number": number, "value": value,
            }));
            false
        }
        LiveEvent::Transport(action) => {
            crate::surface::transport(st, action);
            true
        }
        LiveEvent::Status => true,
        LiveEvent::Sync { event, bpm } => {
            follow_clock(st, event, bpm);
            true
        }
        LiveEvent::Timecode { event } => follow_timecode(st, event),
    }
}

/// The transport follows the clock master: it starts where the master starts (taking the
/// master's tempo when it differs by more than half a BPM), stops when it stops, and moves
/// where it locates.
fn follow_clock(st: &AppState, event: studio_io::sync::ClockEvent, bpm: Option<f64>) {
    use studio_io::sync::ClockEvent;
    let me = Actor::human();
    let note = |what: &str, detail: Value| {
        st.studio
            .lock()
            .unwrap()
            .session
            .note_event(&me, Source::Ui, what, detail);
    };
    let t = match event {
        ClockEvent::Started { beat } => {
            if let Some(bpm) = bpm.filter(|b| (20.0..=999.0).contains(b)) {
                let mut studio = st.studio.lock().unwrap();
                if (studio.session.project().tempo_bpm - bpm).abs() > 0.5 {
                    let ok = studio
                        .session
                        .execute(&me, Source::Ui, studio_core::Command::SetTempo { bpm })
                        .is_ok();
                    drop(studio);
                    if ok {
                        st.changed();
                    }
                }
            }
            let mut audio = st.audio.lock().unwrap();
            audio.seek(beat);
            let t = audio.play();
            drop(audio);
            note(
                "play",
                json!({ "position_beats": beat, "from": "midi_clock" }),
            );
            t
        }
        ClockEvent::Stopped { beat } => {
            let t = st.audio.lock().unwrap().stop();
            note(
                "stop",
                json!({ "position_beats": beat, "from": "midi_clock" }),
            );
            t
        }
        ClockEvent::Located { beat } => st.audio.lock().unwrap().seek(beat),
    };
    st.broadcast(&crate::transport::transport_msg(t));
}

/// The transport follows the MIDI Time Code of its clock master: it plays from where the
/// master's timecode starts, locates where a full frame says, stops when the timecode stops,
/// and seeks back when it has drifted more than 100 ms from the timecode while it plays.
/// Returns whether the transport moved (so the status goes out).
fn follow_timecode(st: &AppState, event: studio_io::sync::TimecodeEvent) -> bool {
    use studio_io::sync::TimecodeEvent;
    let me = Actor::human();
    let beat_of = |seconds: f64| {
        st.studio
            .lock()
            .unwrap()
            .session
            .project()
            .seconds_to_beats(seconds)
    };
    let note = |what: &str, beat: f64| {
        st.studio.lock().unwrap().session.note_event(
            &me,
            Source::Ui,
            what,
            json!({ "position_beats": beat, "from": "midi_timecode" }),
        );
    };
    match event {
        TimecodeEvent::Started { seconds } => {
            let beat = beat_of(seconds);
            let mut audio = st.audio.lock().unwrap();
            audio.seek(beat);
            let t = audio.play();
            drop(audio);
            note("play", beat);
            st.broadcast(&crate::transport::transport_msg(t));
            true
        }
        TimecodeEvent::Stopped { seconds } => {
            let beat = beat_of(seconds);
            let t = st.audio.lock().unwrap().stop();
            note("stop", beat);
            st.broadcast(&crate::transport::transport_msg(t));
            true
        }
        TimecodeEvent::Located { seconds } => {
            let t = st.audio.lock().unwrap().seek(beat_of(seconds));
            st.broadcast(&crate::transport::transport_msg(t));
            true
        }
        TimecodeEvent::Position { seconds } => {
            // Only a drift needs a seek: the transport runs on its own clock in between. The
            // locks are taken one at a time.
            let status = st.audio.lock().unwrap().status();
            if !status.playing {
                return false;
            }
            let here = st
                .studio
                .lock()
                .unwrap()
                .session
                .project()
                .beats_to_seconds(status.position_beats);
            if (here - seconds).abs() <= 0.1 {
                return false;
            }
            let beat = beat_of(seconds);
            let t = st.audio.lock().unwrap().seek(beat);
            st.broadcast(&crate::transport::transport_msg(t));
            true
        }
    }
}

/// Runs live input: every 10 ms executes what it asked for, drives recordings (`tick`), and
/// pushes `{type:"io"}` on changes and ~10/s while recording or monitoring.
pub async fn run(st: AppState) {
    let Some(events) = st.io.take_events() else {
        return;
    };
    let mut tick = tokio::time::interval(Duration::from_millis(10));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut n = 0u64;
    let mut seen_playing = false;
    let mut rescan_error: Option<String> = None;
    let mut moved = false;
    loop {
        tick.tick().await;
        n += 1;
        let mut dirty = false;
        st.io.live.poll_timecode();
        loop {
            match events.try_recv() {
                Ok(e) => {
                    moved |= matches!(e, LiveEvent::Control { .. });
                    dirty |= handle(&st, e);
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return,
            }
        }
        if dirty {
            st.broadcast(&st.io.status_msg());
            st.broadcast(&st.io.controllers_msg());
            moved = false;
        }
        // What the knobs show follows controller moves, a few times a second.
        if moved && n % 20 == 0 {
            st.broadcast(&st.io.controllers_msg());
            moved = false;
        }
        // A take may outlast the last clip: the transport does not stop at the song's end then.
        // Asked before the audio lock is taken: nothing calls into `Live` while holding it.
        let take_running = st.io.live.is_recording();
        st.audio.lock().unwrap().set_run_past_end(take_running);
        if land_if_stopped(&st, &mut seen_playing) {
            st.broadcast(&st.io.status_msg());
        }
        let recording = st.io.live.is_recording();
        if let Err(e) = st.io.live.tick() {
            eprintln!("recording: {e}");
        }
        // Controllers plugged in or out show up within two seconds; one that comes back
        // connects again.
        // A machine without MIDI says so once, not every two seconds for as long as it runs.
        if n % 200 == 0 && st.io.live.is_hardware() {
            let failed = st.io.live.rescan_midi().err().map(|e| e.to_string());
            if failed.is_some() && failed != rescan_error {
                eprintln!("midi rescan: {}", failed.as_deref().unwrap_or_default());
            }
            rescan_error = failed;
        }
        if n % 10 == 0 {
            // Play and record lights follow the transport.
            st.io.live.refresh_feedback();
        }
        if n % 10 == 0 && (recording || st.io.live.status().monitoring) {
            st.broadcast(&st.io.status_msg());
        }
    }
}

/// Lands a recording whose transport stopped some other way than through `/api/io/record/stop`
/// or `/api/transport` (an agent's `stop`, the output going away): once the transport has been
/// seen running during the recording and then is not, the take is kept, as with a stop button.
/// `seen_playing` is the caller's memory between calls. Returns whether it landed one.
pub fn land_if_stopped(st: &AppState, seen_playing: &mut bool) -> bool {
    if !st.io.live.is_recording() {
        *seen_playing = false;
        return false;
    }
    let playing = st.audio.lock().unwrap().status().playing;
    if playing {
        *seen_playing = true;
        return false;
    }
    if !std::mem::take(seen_playing) {
        return false;
    }
    if let Err(e) = crate::routes::io::finish_recording(st) {
        eprintln!("recording: {e}");
    }
    true
}
