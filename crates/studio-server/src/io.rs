//! Live input in the studio (`studio-io`): the [`Io`] the state holds, the clock it reads the
//! transport through, and [`run`], which carries out what live input asks for (mapped
//! controllers, MIDI learn) and keeps the sockets up to date.
//!
//! Lock order: studio, then live, then audio. `Live` reads the transport lock-free from the
//! engine's monitor and sends live notes through the audio lock; it never takes the studio.

use crate::state::AppState;
use crate::transport::Audio;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use studio_core::{Actor, Id, Project, Source};
use studio_engine::realtime::Monitor;
use studio_io::{Clock, ClockReading, Live, LiveConfig, LiveEvent, NoteSink};

/// Reads the engine's transport for live input, without a lock.
pub struct EngineClock(Monitor);

impl Clock for EngineClock {
    fn now(&self) -> ClockReading {
        let t = self.0.transport();
        ClockReading {
            playing: t.playing,
            counting_in: t.counting_in,
            position_beats: t.position_beats,
        }
    }
}

/// Live notes go to the engine (lock order: live, then audio; the server never calls into live
/// while holding the audio lock).
struct EngineNotes(Arc<Mutex<Audio>>);

impl NoteSink for EngineNotes {
    fn note_on(&mut self, track: Id, pitch: u8, velocity: f32) {
        self.0.lock().unwrap().note_on(track, pitch, velocity);
    }

    fn note_off(&mut self, track: Id, pitch: u8) {
        self.0.lock().unwrap().note_off(track, pitch);
    }
}

pub struct Io {
    pub live: Live,
    events: Mutex<Option<Receiver<LiveEvent>>>,
}

impl Io {
    /// Live input on this build's ports (none without the `audio` feature), playing on the
    /// engine; installs the engine's live hook (metronome, input monitoring).
    pub fn new(audio: &Arc<Mutex<Audio>>, data_dir: &Path) -> Self {
        let (midi, ports, hardware) = studio_io::system_ports();
        Self::with_ports(audio, data_dir, midi, ports, hardware)
    }

    pub fn with_ports(
        audio: &Arc<Mutex<Audio>>,
        data_dir: &Path,
        midi: Box<dyn studio_io::MidiInputs>,
        inputs: Box<dyn studio_io::AudioInputs>,
        hardware: bool,
    ) -> Self {
        let (monitor, rate) = {
            let a = audio.lock().unwrap();
            (a.monitor(), a.info().sample_rate)
        };
        let (live, events) = Live::new(LiveConfig {
            midi,
            audio: inputs,
            notes: Box::new(EngineNotes(audio.clone())),
            clock: Arc::new(EngineClock(monitor)),
            devices: Box::new(studio_engine::device_info),
            recordings_dir: data_dir.join("recordings"),
            hardware,
        });
        let hook = live.audio_hook(rate as f32);
        audio.lock().unwrap().set_hook(Some(hook));
        Self {
            live,
            events: Mutex::new(Some(events)),
        }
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
        LiveEvent::Learned { command } => {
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
        LiveEvent::Status => true,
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
    loop {
        tick.tick().await;
        n += 1;
        let mut dirty = false;
        loop {
            match events.try_recv() {
                Ok(e) => dirty |= handle(&st, e),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return,
            }
        }
        if dirty {
            st.broadcast(&st.io.status_msg());
        }
        let recording = st.io.live.is_recording();
        if recording {
            if let Err(e) = st.io.live.tick() {
                eprintln!("recording: {e}");
            }
        }
        if n % 10 == 0 && (recording || st.io.live.status().monitoring) {
            st.broadcast(&st.io.status_msg());
        }
    }
}
