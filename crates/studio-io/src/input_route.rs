//! What each MIDI input lets through, before live input plays it: a channel filter, message
//! kinds to drop, a channel remap (a keyboard stuck on channel 3 plays like channel 1), a
//! transpose for notes, and MIDI thru to an output port (play a hardware synth from the
//! controller, filtered and remapped the same way). Applied in the port's callback without
//! allocating.

use serde::{Deserialize, Serialize};

/// Kinds of message a route can drop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageKind {
    /// Note on and off.
    Notes,
    /// Control changes (sustain, mod wheel and every other CC).
    Cc,
    PitchBend,
    /// Channel and poly aftertouch.
    Pressure,
    Program,
    /// Clock, transport, sysex and the rest of the system messages.
    System,
}

impl MessageKind {
    pub fn of(status: u8) -> Self {
        match status & 0xf0 {
            0x80 | 0x90 => Self::Notes,
            0xb0 => Self::Cc,
            0xe0 => Self::PitchBend,
            0xa0 | 0xd0 => Self::Pressure,
            0xc0 => Self::Program,
            _ => Self::System,
        }
    }
}

/// One input's routing. The default lets everything through unchanged.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct InputRoute {
    /// The channels (1-16) let in; empty lets every channel in.
    pub channels: Vec<u8>,
    /// Kinds of message dropped.
    pub block: Vec<MessageKind>,
    /// Moves every channel message to this channel (1-16); `None` keeps the channel.
    pub channel: Option<u8>,
    /// Semitones added to notes (and poly aftertouch keys), -48..48.
    pub transpose: i8,
    /// The output port this input is echoed to, after the filter and remap; `None`: no thru.
    pub thru: Option<String>,
}

impl InputRoute {
    /// Whether the route changes nothing (messages go through as they came).
    pub fn is_plain(&self) -> bool {
        *self == Self::default()
    }

    /// Whether the settings are in range.
    pub fn validate(&self) -> Result<(), String> {
        if let Some(c) = self.channels.iter().find(|c| !(1..=16).contains(*c)) {
            return Err(format!("channel {c}: channels are 1-16"));
        }
        if let Some(c) = self.channel.filter(|c| !(1..=16).contains(c)) {
            return Err(format!("remap to channel {c}: channels are 1-16"));
        }
        if !(-48..=48).contains(&self.transpose) {
            return Err(format!("transpose {}: -48..48", self.transpose));
        }
        Ok(())
    }

    /// The message as it leaves the route into `out`, or `None` when it is dropped. `bytes` is
    /// one complete message; system messages pass through unchanged unless blocked (sysex
    /// longer than `out` is passed as is through [`Routed::Same`]).
    pub fn apply<'a>(&self, bytes: &'a [u8], out: &'a mut [u8; 3]) -> Option<Routed<'a>> {
        let &status = bytes.first()?;
        let kind = MessageKind::of(status);
        if self.block.contains(&kind) {
            return None;
        }
        if status >= 0xf0 {
            return Some(Routed::Same(bytes));
        }
        let ch = status & 0x0f;
        if !self.channels.is_empty() && !self.channels.contains(&(ch + 1)) {
            return None;
        }
        let n = bytes.len().min(3);
        out[..n].copy_from_slice(&bytes[..n]);
        if let Some(to) = self.channel {
            out[0] = (status & 0xf0) | (to - 1);
        }
        if self.transpose != 0 && matches!(status & 0xf0, 0x80 | 0x90 | 0xa0) && n >= 2 {
            let key = out[1] as i16 + self.transpose as i16;
            if !(0..=127).contains(&key) {
                // Off the keyboard: the note is not played (and its off is dropped the same).
                return None;
            }
            out[1] = key as u8;
        }
        Some(Routed::Changed(&out[..n]))
    }
}

/// A message after its route.
#[derive(Debug, PartialEq, Eq)]
pub enum Routed<'a> {
    /// Passed through as it came.
    Same(&'a [u8]),
    /// Remapped or transposed (or a copy of a channel message).
    Changed(&'a [u8]),
}

impl Routed<'_> {
    pub fn bytes(&self) -> &[u8] {
        match self {
            Routed::Same(b) | Routed::Changed(b) => b,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(r: &InputRoute, bytes: &[u8]) -> Option<Vec<u8>> {
        let mut out = [0u8; 3];
        r.apply(bytes, &mut out).map(|m| m.bytes().to_vec())
    }

    #[test]
    fn the_default_route_changes_nothing() {
        let r = InputRoute::default();
        assert!(r.is_plain());
        for m in [
            &[0x92, 60, 100][..],
            &[0xb0, 64, 127],
            &[0xf8],
            &[0xe5, 0, 64],
        ] {
            assert_eq!(run(&r, m).as_deref(), Some(m));
        }
    }

    #[test]
    fn channels_filter_and_remap() {
        let r = InputRoute {
            channels: vec![3, 4],
            channel: Some(1),
            ..Default::default()
        };
        assert_eq!(run(&r, &[0x92, 60, 100]), Some(vec![0x90, 60, 100]));
        assert_eq!(run(&r, &[0xb3, 1, 64]), Some(vec![0xb0, 1, 64]));
        assert_eq!(run(&r, &[0x90, 60, 100]), None, "channel 1 is not let in");
        // System messages have no channel: they pass.
        assert_eq!(run(&r, &[0xf8]), Some(vec![0xf8]));
    }

    #[test]
    fn kinds_are_blocked() {
        let r = InputRoute {
            block: vec![MessageKind::Pressure, MessageKind::System, MessageKind::Cc],
            ..Default::default()
        };
        assert_eq!(run(&r, &[0xd0, 90]), None);
        assert_eq!(run(&r, &[0xa0, 60, 90]), None);
        assert_eq!(run(&r, &[0xf8]), None);
        assert_eq!(run(&r, &[0xb0, 74, 10]), None);
        assert!(run(&r, &[0x90, 60, 1]).is_some());
        assert!(run(&r, &[0xe0, 0, 64]).is_some());
    }

    #[test]
    fn transpose_moves_notes_and_drops_what_falls_off() {
        let r = InputRoute {
            transpose: 12,
            ..Default::default()
        };
        assert_eq!(run(&r, &[0x90, 60, 100]), Some(vec![0x90, 72, 100]));
        assert_eq!(run(&r, &[0x80, 60, 0]), Some(vec![0x80, 72, 0]));
        assert_eq!(run(&r, &[0x90, 120, 100]), None);
        assert_eq!(
            run(&r, &[0xb0, 60, 1]),
            Some(vec![0xb0, 60, 1]),
            "a CC number is not a key"
        );
    }

    #[test]
    fn bad_settings_are_refused() {
        let bad = |r: InputRoute| r.validate().is_err();
        assert!(bad(InputRoute {
            channels: vec![0],
            ..Default::default()
        }));
        assert!(bad(InputRoute {
            channel: Some(17),
            ..Default::default()
        }));
        assert!(bad(InputRoute {
            transpose: 60,
            ..Default::default()
        }));
        assert!(InputRoute::default().validate().is_ok());
    }
}
