//! Live input in the studio (`studio-io`): the [`Io`] the state holds, the clock it reads the
//! transport through, and [`run`], which carries out what live input asks for (mapped
//! controllers, MIDI learn) and keeps the sockets up to date.
//!
//! Lock order: the studio lock may be held while calling into `Live`; `Live` itself only takes
//! the transport (through [`ServerClock`]), never the studio.

use crate::state::AppState;
use crate::transport::{Timing, Transport};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use studio_core::{Actor, Project, Source};
use studio_io::{Clock, ClockReading, Live, LiveConfig, LiveEvent, NoNotes};

/// Reads the server's transport for live input. Holds its own copy of the timing so it never
/// needs the studio lock.
pub struct ServerClock {
    transport: Arc<Mutex<Transport>>,
    timing: Mutex<Timing>,
}

impl Clock for ServerClock {
    fn now(&self) -> ClockReading {
        let timing = *self.timing.lock().unwrap();
        let s = self.transport.lock().unwrap().status(timing);
        ClockReading {
            playing: s.playing,
            counting_in: s.counting_in,
            position_beats: s.position_beats,
        }
    }
}

pub struct Io {
    pub live: Live,
    clock: Arc<ServerClock>,
    events: Mutex<Option<Receiver<LiveEvent>>>,
}

impl Io {
    /// Live input on this build's ports (none without the `hardware` feature).
    pub fn new(transport: Arc<Mutex<Transport>>, data_dir: &Path) -> Self {
        let (midi, audio, hardware) = studio_io::system_ports();
        Self::with_ports(transport, data_dir, midi, audio, hardware)
    }

    pub fn with_ports(
        transport: Arc<Mutex<Transport>>,
        data_dir: &Path,
        midi: Box<dyn studio_io::MidiInputs>,
        audio: Box<dyn studio_io::AudioInputs>,
        hardware: bool,
    ) -> Self {
        let clock = Arc::new(ServerClock {
            transport,
            timing: Mutex::new(Timing::of(&Project::default())),
        });
        let (live, events) = Live::new(LiveConfig {
            midi,
            audio,
            // The wall-clock transport makes no sound; the realtime engine plugs in here.
            notes: Box::new(NoNotes),
            clock: clock.clone(),
            devices: Box::new(studio_engine::device_info),
            recordings_dir: data_dir.join("recordings"),
            hardware,
        });
        Self {
            live,
            clock,
            events: Mutex::new(Some(events)),
        }
    }

    /// Follows the project (call with every change).
    pub fn set_project(&self, p: &Project) {
        *self.clock.timing.lock().unwrap() = Timing::of(p);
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
