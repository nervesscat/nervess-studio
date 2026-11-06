//! MIDI input: messages, and the ports behind a trait so tests need no hardware.

use crate::IoError;
use serde::Serialize;

/// The MIDI messages live input cares about. Note-on with velocity 0 is a note-off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MidiMessage {
    NoteOn {
        channel: u8,
        pitch: u8,
        velocity: u8,
    },
    NoteOff {
        channel: u8,
        pitch: u8,
    },
    ControlChange {
        channel: u8,
        cc: u8,
        value: u8,
    },
    /// -8192..8191.
    PitchBend {
        channel: u8,
        value: i16,
    },
    /// Sustain and everything else go through `ControlChange`; this is the rest.
    Other,
}

impl MidiMessage {
    /// Parses one complete message (running status is resolved by the port backends).
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let (&status, data) = bytes.split_first()?;
        let channel = status & 0x0f;
        let d = |i: usize| data.get(i).copied().filter(|b| b & 0x80 == 0);
        Some(match status & 0xf0 {
            0x90 => match (d(0)?, d(1)?) {
                (pitch, 0) => Self::NoteOff { channel, pitch },
                (pitch, velocity) => Self::NoteOn {
                    channel,
                    pitch,
                    velocity,
                },
            },
            0x80 => Self::NoteOff {
                channel,
                pitch: d(0)?,
            },
            0xb0 => Self::ControlChange {
                channel,
                cc: d(0)?,
                value: d(1)?,
            },
            0xe0 => Self::PitchBend {
                channel,
                value: ((d(1)? as i16) << 7 | d(0)? as i16) - 8192,
            },
            0xa0 | 0xc0 | 0xd0 | 0xf0 => Self::Other,
            _ => return None,
        })
    }
}

/// A MIDI input port as the backend lists it. `id` is stable for as long as the device stays
/// plugged in (the port name, made unique).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MidiPortInfo {
    pub id: String,
    pub name: String,
}

/// Called on the backend's thread for every message: the time it arrived (microseconds, from
/// an arbitrary start) and its bytes.
pub type MidiCallback = Box<dyn FnMut(u64, &[u8]) + Send>;

/// An open input port; dropping it closes the port.
pub trait MidiConnection: Send {}

/// Where MIDI input ports come from: midir with the `hardware` feature, a fake in tests.
pub trait MidiInputs: Send {
    fn ports(&mut self) -> Result<Vec<MidiPortInfo>, IoError>;
    fn connect(
        &mut self,
        port: &str,
        on_message: MidiCallback,
    ) -> Result<Box<dyn MidiConnection>, IoError>;
}

/// No MIDI ports at all: a studio built without hardware support.
pub struct NoMidi;

impl MidiInputs for NoMidi {
    fn ports(&mut self) -> Result<Vec<MidiPortInfo>, IoError> {
        Ok(Vec::new())
    }

    fn connect(&mut self, port: &str, _: MidiCallback) -> Result<Box<dyn MidiConnection>, IoError> {
        Err(IoError::NoSuchPort(port.into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_notes_ccs_and_bends() {
        use MidiMessage::*;
        assert_eq!(
            MidiMessage::parse(&[0x93, 60, 100]),
            Some(NoteOn {
                channel: 3,
                pitch: 60,
                velocity: 100
            })
        );
        assert_eq!(
            MidiMessage::parse(&[0x90, 60, 0]),
            Some(NoteOff {
                channel: 0,
                pitch: 60
            })
        );
        assert_eq!(
            MidiMessage::parse(&[0x81, 61, 64]),
            Some(NoteOff {
                channel: 1,
                pitch: 61
            })
        );
        assert_eq!(
            MidiMessage::parse(&[0xb0, 74, 127]),
            Some(ControlChange {
                channel: 0,
                cc: 74,
                value: 127
            })
        );
        assert_eq!(
            MidiMessage::parse(&[0xe0, 0, 64]),
            Some(PitchBend {
                channel: 0,
                value: 0
            })
        );
        assert_eq!(MidiMessage::parse(&[0xf8]), Some(Other));
        assert_eq!(MidiMessage::parse(&[0x90, 60]), None, "truncated");
        assert_eq!(MidiMessage::parse(&[60, 1]), None, "no status byte");
        assert_eq!(MidiMessage::parse(&[]), None);
    }
}
