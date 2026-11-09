//! Live input and recording: MIDI from hardware controllers played on the armed tracks, MIDI and
//! audio recording (overdub/replace, count-in, loop takes, punch in/out, quantise-on-record),
//! capture MIDI (the last phrase played while not recording, kept after the fact), the
//! metronome, and MIDI learn.
//!
//! - [`live::Live`] is the hub the studio holds. It never edits the project: what it wants done
//!   comes back as `studio_core::Command`s for the session.
//! - Ports are behind traits ([`midi::MidiInputs`], [`audio::AudioInputs`]): real ones with the
//!   `hardware` feature ([`hardware`]), in-memory ones in [`fake`] for tests.
//! - Audio-thread parts: [`audio::InputTap`] (input callback), [`hook::LiveAudio`] (the engine's
//!   live hook: metronome and monitoring). Neither allocates, locks or blocks.

pub mod audio;
pub mod capture;
pub mod clock_out;
pub mod controllers;
pub mod fake;
#[cfg(feature = "hardware")]
pub mod hardware;
pub mod hook;
pub mod hui;
pub mod input_route;
pub mod learn;
pub mod live;
pub mod mackie;
pub mod metronome;
pub mod midi;
pub mod midi_out;
pub mod monitor;
pub mod quantize;
pub mod recorder;
pub mod step;
pub mod sync;

#[cfg(test)]
mod controller_tests;
#[cfg(test)]
mod hui_tests;
#[cfg(test)]
mod mcu_tests;
#[cfg(test)]
mod tests;

pub use audio::{AudioInputInfo, AudioInputs, InputChannels};
pub use live::{
    AudioInputChoice, Clock, ClockReading, ControllerStatus, ControllersStatus, IoStatus, Live,
    LiveConfig, LiveEvent, NoNotes, NoteSink, RecordLatency, RecordStart, RecordState, Recorded,
};
pub use midi::{MidiInputs, MidiMessage, MidiPortInfo};
pub use midi_out::{MidiOutputs, OutputPump};
pub use monitor::{Decoded, MidiMonitor, MonitorPage, MonitoredMessage};
pub use quantize::Quantize;
pub use recorder::{MonitorMode, RecordSettings, MAX_OFFSET_MS, MAX_PRE_ROLL_BARS};
pub use step::StepInput;

use std::fmt;

#[derive(Debug, Clone, PartialEq)]
pub enum IoError {
    NoSuchPort(String),
    Device(String),
    Invalid(String),
}

impl fmt::Display for IoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoSuchPort(p) => write!(f, "no input named {p:?}"),
            Self::Device(e) => write!(f, "input device: {e}"),
            Self::Invalid(e) => f.write_str(e),
        }
    }
}

impl std::error::Error for IoError {}

/// The ports this build has: real hardware with the `hardware` feature, none without.
pub fn system_ports() -> (Box<dyn MidiInputs>, Box<dyn AudioInputs>, bool) {
    #[cfg(feature = "hardware")]
    {
        (
            Box::new(hardware::MidirInputs),
            Box::new(hardware::CpalInputs),
            true,
        )
    }
    #[cfg(not(feature = "hardware"))]
    {
        (Box::new(midi::NoMidi), Box::new(audio::NoAudio), false)
    }
}

/// The MIDI outputs this build has: midir with the `hardware` feature, none without.
pub fn system_outputs() -> Box<dyn MidiOutputs> {
    #[cfg(feature = "hardware")]
    {
        Box::new(hardware::MidirOutputs)
    }
    #[cfg(not(feature = "hardware"))]
    {
        Box::new(midi_out::NoMidiOut)
    }
}
