//! The MIDI monitor: the most recent messages from every connected input, raw and decoded, for
//! the UI's MIDI monitor panel (`GET /api/io/midi/monitor`).
//!
//! [`MidiMonitor::record`] runs in the MIDI callback (under `Live`'s lock, which the callback
//! already takes) and does not allocate: messages go into a ring preallocated at start, with
//! the port as an index into a table filled when ports connect. Decoding happens on read.
//!
//! Live input itself only acts on what [`crate::MidiMessage`] parses; the monitor's [`Decoded`]
//! also names the messages that lumps together as `Other` (pressure, program change, system).

use serde::Serialize;
use std::time::Instant;

/// How many messages the monitor keeps.
pub const MONITOR_LEN: usize = 256;
/// Bytes kept per message; longer ones (SysEx) keep their start and their full length.
pub const MONITOR_BYTES: usize = 16;

#[derive(Clone, Copy)]
struct Slot {
    seq: u64,
    at_us: u64,
    port: u16,
    len: u32,
    bytes: [u8; MONITOR_BYTES],
}

const EMPTY: Slot = Slot {
    seq: 0,
    at_us: 0,
    port: 0,
    len: 0,
    bytes: [0; MONITOR_BYTES],
};

/// A ring of the last [`MONITOR_LEN`] incoming MIDI messages.
pub struct MidiMonitor {
    start: Instant,
    slots: Box<[Slot]>,
    /// The sequence number the next message gets (the first is 1).
    next: u64,
    ports: Vec<String>,
}

impl Default for MidiMonitor {
    fn default() -> Self {
        Self::new()
    }
}

/// One monitored message, as the API sends it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MonitoredMessage {
    pub seq: u64,
    /// Milliseconds since the studio started.
    pub at_ms: f64,
    pub port: String,
    /// The message's bytes (at most [`MONITOR_BYTES`]; see `length`).
    pub bytes: Vec<u8>,
    /// The message's full length in bytes.
    pub length: u32,
    #[serde(flatten)]
    pub decoded: Decoded,
}

/// `GET /api/io/midi/monitor` reply: messages after `since`, oldest first, and the `since` to
/// ask with next time. `dropped` counts messages after `since` the ring no longer holds.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MonitorPage {
    pub messages: Vec<MonitoredMessage>,
    pub next: u64,
    pub dropped: u64,
}

/// A MIDI message decoded for display. Channels are 1..16.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Decoded {
    /// Velocity 0 is still shown as a note-on (as sent), the live input treats it as a note-off.
    NoteOn {
        channel: u8,
        note: u8,
        velocity: u8,
    },
    NoteOff {
        channel: u8,
        note: u8,
        velocity: u8,
    },
    PolyPressure {
        channel: u8,
        note: u8,
        value: u8,
    },
    ControlChange {
        channel: u8,
        cc: u8,
        value: u8,
    },
    ProgramChange {
        channel: u8,
        program: u8,
    },
    ChannelPressure {
        channel: u8,
        value: u8,
    },
    /// -8192..8191.
    PitchBend {
        channel: u8,
        value: i16,
    },
    Sysex,
    TimeCode {
        value: u8,
    },
    SongPosition {
        /// MIDI beats (sixteenth notes) from the start.
        value: u16,
    },
    SongSelect {
        value: u8,
    },
    TuneRequest,
    Clock,
    Start,
    Continue,
    Stop,
    ActiveSensing,
    Reset,
    /// Truncated, a stray data byte, or an undefined status.
    Unknown,
}

impl Decoded {
    /// Decodes one complete message (running status is resolved by the port backends).
    pub fn decode(bytes: &[u8]) -> Self {
        let Some((&status, data)) = bytes.split_first() else {
            return Self::Unknown;
        };
        let channel = (status & 0x0f) + 1;
        let d = |i: usize| data.get(i).copied().filter(|b| b & 0x80 == 0);
        let decoded = match status {
            0x80..=0x8f => d(0).zip(d(1)).map(|(note, velocity)| Self::NoteOff {
                channel,
                note,
                velocity,
            }),
            0x90..=0x9f => d(0).zip(d(1)).map(|(note, velocity)| Self::NoteOn {
                channel,
                note,
                velocity,
            }),
            0xa0..=0xaf => d(0).zip(d(1)).map(|(note, value)| Self::PolyPressure {
                channel,
                note,
                value,
            }),
            0xb0..=0xbf => {
                d(0).zip(d(1))
                    .map(|(cc, value)| Self::ControlChange { channel, cc, value })
            }
            0xc0..=0xcf => d(0).map(|program| Self::ProgramChange { channel, program }),
            0xd0..=0xdf => d(0).map(|value| Self::ChannelPressure { channel, value }),
            0xe0..=0xef => d(0).zip(d(1)).map(|(lo, hi)| Self::PitchBend {
                channel,
                value: ((hi as i16) << 7 | lo as i16) - 8192,
            }),
            0xf0 => Some(Self::Sysex),
            0xf1 => d(0).map(|value| Self::TimeCode { value }),
            0xf2 => d(0).zip(d(1)).map(|(lo, hi)| Self::SongPosition {
                value: (hi as u16) << 7 | lo as u16,
            }),
            0xf3 => d(0).map(|value| Self::SongSelect { value }),
            0xf6 => Some(Self::TuneRequest),
            0xf8 => Some(Self::Clock),
            0xfa => Some(Self::Start),
            0xfb => Some(Self::Continue),
            0xfc => Some(Self::Stop),
            0xfe => Some(Self::ActiveSensing),
            0xff => Some(Self::Reset),
            _ => None,
        };
        decoded.unwrap_or(Self::Unknown)
    }
}

impl MidiMonitor {
    pub fn new() -> Self {
        Self {
            start: Instant::now(),
            slots: vec![EMPTY; MONITOR_LEN].into_boxed_slice(),
            next: 1,
            ports: Vec::new(),
        }
    }

    /// The index [`record`](Self::record) takes for port `id`. Call when the port connects (it
    /// may allocate); the same id always gets the same index.
    pub fn port_index(&mut self, id: &str) -> u16 {
        match self.ports.iter().position(|p| p == id) {
            Some(i) => i as u16,
            None => {
                self.ports.push(id.into());
                (self.ports.len() - 1) as u16
            }
        }
    }

    /// Keeps one incoming message. Never allocates.
    pub fn record(&mut self, port: u16, bytes: &[u8]) {
        let seq = self.next;
        self.next += 1;
        let slot = &mut self.slots[(seq % MONITOR_LEN as u64) as usize];
        let n = bytes.len().min(MONITOR_BYTES);
        slot.seq = seq;
        slot.at_us = self.start.elapsed().as_micros() as u64;
        slot.port = port;
        slot.len = bytes.len().min(u32::MAX as usize) as u32;
        slot.bytes[..n].copy_from_slice(&bytes[..n]);
    }

    /// The messages after sequence number `since` that the ring still holds, oldest first.
    pub fn since(&self, since: u64) -> MonitorPage {
        let oldest = self.next.saturating_sub(MONITOR_LEN as u64).max(1);
        let after = since.saturating_add(1);
        let from = after.max(oldest);
        let messages = (from..self.next)
            .map(|seq| {
                let s = &self.slots[(seq % MONITOR_LEN as u64) as usize];
                let bytes = s.bytes[..(s.len as usize).min(MONITOR_BYTES)].to_vec();
                MonitoredMessage {
                    seq: s.seq,
                    at_ms: s.at_us as f64 / 1000.0,
                    port: self.ports.get(s.port as usize).cloned().unwrap_or_default(),
                    decoded: Decoded::decode(&bytes),
                    bytes,
                    length: s.len,
                }
            })
            .collect();
        MonitorPage {
            messages,
            next: self.next - 1,
            dropped: from - after.min(from),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_channel_and_system_messages() {
        use Decoded::*;
        let cases: &[(&[u8], Decoded)] = &[
            (
                &[0x93, 60, 100],
                NoteOn {
                    channel: 4,
                    note: 60,
                    velocity: 100,
                },
            ),
            (
                &[0x80, 61, 64],
                NoteOff {
                    channel: 1,
                    note: 61,
                    velocity: 64,
                },
            ),
            (
                &[0xa1, 60, 9],
                PolyPressure {
                    channel: 2,
                    note: 60,
                    value: 9,
                },
            ),
            (
                &[0xbf, 74, 127],
                ControlChange {
                    channel: 16,
                    cc: 74,
                    value: 127,
                },
            ),
            (
                &[0xc0, 5],
                ProgramChange {
                    channel: 1,
                    program: 5,
                },
            ),
            (
                &[0xd2, 33],
                ChannelPressure {
                    channel: 3,
                    value: 33,
                },
            ),
            (
                &[0xe0, 0, 64],
                PitchBend {
                    channel: 1,
                    value: 0,
                },
            ),
            (
                &[0xe0, 0x7f, 0x7f],
                PitchBend {
                    channel: 1,
                    value: 8191,
                },
            ),
            (&[0xf0, 0x7e, 0x7f, 0x06, 0x01, 0xf7], Sysex),
            (&[0xf2, 0, 1], SongPosition { value: 128 }),
            (&[0xf8], Clock),
            (&[0xfc], Stop),
            (&[0x90, 60], Unknown),
            (&[60, 1], Unknown),
            (&[0xf4], Unknown),
            (&[], Unknown),
        ];
        for (bytes, want) in cases {
            assert_eq!(Decoded::decode(bytes), *want, "{bytes:02x?}");
        }
    }

    #[test]
    fn keeps_the_last_messages_in_order_and_counts_what_it_lost() {
        let mut m = MidiMonitor::new();
        let keys = m.port_index("Keys");
        let pads = m.port_index("Pads");
        assert_eq!(m.port_index("Keys"), keys);
        assert_eq!(m.since(0).messages, vec![]);
        m.record(keys, &[0x90, 60, 100]);
        m.record(pads, &[0xc0, 3]);
        let page = m.since(0);
        assert_eq!(page.next, 2);
        assert_eq!(page.dropped, 0);
        assert_eq!(page.messages[0].port, "Keys");
        assert_eq!(page.messages[1].port, "Pads");
        assert_eq!(page.messages[1].bytes, vec![0xc0, 3]);
        assert!(page.messages[0].at_ms <= page.messages[1].at_ms);
        assert_eq!(m.since(1).messages.len(), 1);
        assert_eq!(m.since(2).messages.len(), 0);

        // A long SysEx keeps its start and its length.
        let sysex: Vec<u8> = [0xf0].into_iter().chain(0..40).chain([0xf7]).collect();
        m.record(keys, &sysex);
        let last = m.since(2).messages.remove(0);
        assert_eq!(last.length, 42);
        assert_eq!(last.bytes, sysex[..MONITOR_BYTES]);
        assert_eq!(last.decoded, Decoded::Sysex);

        for v in 0..300u32 {
            m.record(keys, &[0xb0, 1, (v % 128) as u8]);
        }
        let page = m.since(0);
        assert_eq!(page.messages.len(), MONITOR_LEN);
        assert_eq!(page.next, 303);
        assert_eq!(page.dropped, 303 - MONITOR_LEN as u64);
        assert_eq!(page.messages.last().unwrap().seq, 303);
        assert!(page.messages.windows(2).all(|w| w[1].seq == w[0].seq + 1));
        let v = serde_json::to_value(&page.messages[0]).unwrap();
        assert_eq!(v["kind"], "control_change");
        assert_eq!(v["channel"], 1);
        assert_eq!(v["cc"], 1);
    }
}
