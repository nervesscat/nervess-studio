//! Controller scripts: what a keyboard's or pad controller's knobs, faders, pads and buttons
//! send, declared as data (JSON, no code). A script turns the controller's raw messages into
//! [`SurfaceAction`]s ("knob 3 moved", "play pressed"); what an action does in the studio (the
//! focused device's parameter, a track's volume, the transport) is decided elsewhere.
//!
//! Channels in scripts are 1-16 as printed on hardware; [`MidiMessage`] channels are 0-15.

use crate::midi::MidiMessage;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// How a controller speaks: plain MIDI CCs and notes (described by a script), or one of the
/// control-surface protocols (handled by their own codecs).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Protocol {
    #[default]
    Midi,
    Mackie,
    Hui,
}

/// How a knob reports a turn.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EncoderMode {
    /// 0..127, the knob's position.
    #[default]
    Absolute,
    /// Endless encoder, 64 = no change, 65 = +1, 63 = -1 (Arturia "relative 1", Akai).
    RelativeOffset,
    /// Endless encoder, two's complement: 1 = +1, 127 = -1.
    RelativeTwos,
    /// Endless encoder, sign bit: 1 = +1, 65 = -1 (Mackie V-pots, Arturia "relative 3").
    RelativeSigned,
}

impl EncoderMode {
    pub fn decode(self, value: u8) -> ControlValue {
        let v = value & 0x7f;
        match self {
            Self::Absolute => ControlValue::Absolute(v),
            Self::RelativeOffset => ControlValue::Relative(v as i8 - 64),
            Self::RelativeTwos => {
                ControlValue::Relative(if v >= 64 { v as i8 - 64 - 64 } else { v as i8 })
            }
            Self::RelativeSigned => ControlValue::Relative(if v & 0x40 != 0 {
                -((v & 0x3f) as i8)
            } else {
                v as i8
            }),
        }
    }
}

/// A row of like controls (knobs, faders, strip buttons) on consecutive positions: control `i`
/// sends `cc[i]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ControlBank {
    pub cc: Vec<u8>,
    /// 1-16; any channel when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<u8>,
    #[serde(default, skip_serializing_if = "is_default")]
    pub mode: EncoderMode,
}

/// Drum pads: pad `i` plays `notes[i]` on `channel`. Pads on the keys' channel would be
/// indistinguishable from keys, so the channel is required.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PadBank {
    pub notes: Vec<u8>,
    /// 1-16.
    pub channel: u8,
}

/// What one button sends: a CC (pressed at 64 and above) or a note.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trigger {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cc: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<u8>,
    /// 1-16; any channel when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<u8>,
}

/// The buttons a script can name. Strip buttons (solo, mute, arm, select per channel) are banks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Button {
    Play,
    Stop,
    Record,
    Loop,
    Rewind,
    Forward,
    Metronome,
    Undo,
    Redo,
    TrackPrev,
    TrackNext,
    DevicePrev,
    DeviceNext,
    PagePrev,
    PageNext,
    BankPrev,
    BankNext,
    MarkerSet,
    MarkerPrev,
    MarkerNext,
}

/// Which per-strip button row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StripButton {
    Solo,
    Mute,
    Arm,
    Select,
}

/// A knob or fader move.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum ControlValue {
    /// The control's position, 0..127.
    Absolute(u8),
    /// Steps turned (an endless encoder).
    Relative(i8),
}

/// What a controller did, in its own terms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum SurfaceAction {
    Knob {
        index: usize,
        value: ControlValue,
    },
    Fader {
        index: usize,
        value: ControlValue,
    },
    /// A pad hit (`velocity` > 0) or released (0).
    Pad {
        index: usize,
        velocity: u8,
    },
    Button {
        button: Button,
        pressed: bool,
    },
    Strip {
        row: StripButton,
        index: usize,
        pressed: bool,
    },
}

/// A controller script.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ControllerProfile {
    /// `vendor.model`, unique; user scripts with a built-in's id replace it.
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub vendor: String,
    /// What the script assumes about the controller's own settings, for the settings page.
    #[serde(default)]
    pub notes: String,
    /// Port-name patterns that pick this script: every word of a pattern must appear in the
    /// name, ignoring case. The longest matching pattern among all scripts wins.
    #[serde(default, rename = "match")]
    pub matches: Vec<String>,
    /// Port names containing any of these (ignoring case) never pick this script (a
    /// controller's DAW port next to its MIDI port).
    #[serde(default)]
    pub exclude: Vec<String>,
    #[serde(default)]
    pub protocol: Protocol,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub knobs: Option<ControlBank>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub faders: Option<ControlBank>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pads: Option<PadBank>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub solo: Option<ControlBank>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mute: Option<ControlBank>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arm: Option<ControlBank>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub select: Option<ControlBank>,
    #[serde(default)]
    pub buttons: BTreeMap<Button, Trigger>,
    /// Whether the buttons light when sent their own message back (LED feedback).
    #[serde(default)]
    pub leds: bool,
    /// Whether the faders are motorised (they follow the project, no pickup needed).
    #[serde(default)]
    pub motorized: bool,
    /// Strips before this unit's first: 8 for a Mackie Control extender beside a main unit.
    #[serde(default, skip_serializing_if = "is_default")]
    pub strip_offset: usize,
    /// How the keys and pads respond (linear unless the script says otherwise).
    #[serde(default, skip_serializing_if = "is_default")]
    pub velocity: super::velocity::VelocityCurve,
}

fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}

fn on_channel(want: Option<u8>, channel: u8) -> bool {
    want.is_none_or(|c| c == channel + 1)
}

fn words(s: &str) -> impl Iterator<Item = String> + '_ {
    s.split_whitespace().map(str::to_lowercase)
}

impl ControllerProfile {
    /// Parses and checks a script.
    pub fn from_json(json: &str) -> Result<Self, String> {
        let p: Self = serde_json::from_str(json).map_err(|e| e.to_string())?;
        p.validate()?;
        Ok(p)
    }

    /// The knob/fader/strip banks with their rows, for lookups and checks.
    fn banks(&self) -> impl Iterator<Item = (&'static str, &ControlBank)> {
        [
            ("knobs", &self.knobs),
            ("faders", &self.faders),
            ("solo", &self.solo),
            ("mute", &self.mute),
            ("arm", &self.arm),
            ("select", &self.select),
        ]
        .into_iter()
        .filter_map(|(n, b)| b.as_ref().map(|b| (n, b)))
    }

    /// Ranges in bounds, and no message claimed twice.
    pub fn validate(&self) -> Result<(), String> {
        if self.id.trim().is_empty() || self.name.trim().is_empty() {
            return Err("a controller script needs an id and a name".into());
        }
        let channel_ok = |c: Option<u8>| c.is_none_or(|c| (1..=16).contains(&c));
        // (is_note, number, channel) of everything claimed.
        let mut claimed: Vec<(bool, u8, Option<u8>, String)> = Vec::new();
        let mut claim = |note: bool, n: u8, ch: Option<u8>, what: String| {
            if n > 127 {
                return Err(format!("{what}: {n} is not a MIDI number (0-127)"));
            }
            if !channel_ok(ch) {
                return Err(format!("{what}: channels are 1-16"));
            }
            let overlaps = |a: Option<u8>, b: Option<u8>| a.is_none() || b.is_none() || a == b;
            if let Some(other) = claimed
                .iter()
                .find(|c| c.0 == note && c.1 == n && overlaps(c.2, ch))
            {
                return Err(format!("{what} sends the same message as {}", other.3));
            }
            claimed.push((note, n, ch, what));
            Ok(())
        };
        for (row, b) in self.banks() {
            for (i, &cc) in b.cc.iter().enumerate() {
                claim(false, cc, b.channel, format!("{row} {}", i + 1))?;
            }
        }
        if let Some(p) = &self.pads {
            for (i, &n) in p.notes.iter().enumerate() {
                claim(true, n, Some(p.channel), format!("pad {}", i + 1))?;
            }
        }
        for (button, t) in &self.buttons {
            let what = format!("button {button:?}");
            match (t.cc, t.note) {
                (Some(cc), None) => claim(false, cc, t.channel, what)?,
                (None, Some(n)) => claim(true, n, t.channel, what)?,
                _ => return Err(format!("{what} needs exactly one of cc or note")),
            }
        }
        Ok(())
    }

    /// How well the port name picks this script: the length of its longest matching pattern,
    /// or `None`.
    pub fn match_score(&self, port: &str) -> Option<usize> {
        let name = port.to_lowercase();
        if self
            .exclude
            .iter()
            .any(|x| !x.trim().is_empty() && name.contains(&x.to_lowercase()))
        {
            return None;
        }
        self.matches
            .iter()
            .filter(|m| {
                let mut w = words(m).peekable();
                w.peek().is_some() && w.all(|w| name.contains(&w))
            })
            .map(|m| m.len())
            .max()
    }

    /// What `msg` means on this controller, or `None` when the script does not claim it (keys,
    /// pitch bend, mod wheel and sustain usually: they play as they always do).
    pub fn interpret(&self, msg: &MidiMessage) -> Option<SurfaceAction> {
        if self.protocol != Protocol::Midi {
            return None;
        }
        match *msg {
            MidiMessage::ControlChange { channel, cc, value } => {
                let in_bank = |b: &Option<ControlBank>| {
                    let b = b.as_ref()?;
                    if !on_channel(b.channel, channel) {
                        return None;
                    }
                    let i = b.cc.iter().position(|&c| c == cc)?;
                    Some((i, b.mode.decode(value)))
                };
                if let Some((index, value)) = in_bank(&self.knobs) {
                    return Some(SurfaceAction::Knob { index, value });
                }
                if let Some((index, value)) = in_bank(&self.faders) {
                    return Some(SurfaceAction::Fader { index, value });
                }
                for (row, bank) in [
                    (StripButton::Solo, &self.solo),
                    (StripButton::Mute, &self.mute),
                    (StripButton::Arm, &self.arm),
                    (StripButton::Select, &self.select),
                ] {
                    if let Some((index, _)) = in_bank(bank) {
                        return Some(SurfaceAction::Strip {
                            row,
                            index,
                            pressed: value >= 64,
                        });
                    }
                }
                self.button(|t| t.cc == Some(cc) && on_channel(t.channel, channel))
                    .map(|button| SurfaceAction::Button {
                        button,
                        pressed: value >= 64,
                    })
            }
            MidiMessage::NoteOn {
                channel,
                pitch,
                velocity,
            } => self.note(channel, pitch, velocity),
            MidiMessage::NoteOff { channel, pitch } => self.note(channel, pitch, 0),
            _ => None,
        }
    }

    fn button(&self, f: impl Fn(&Trigger) -> bool) -> Option<Button> {
        self.buttons.iter().find(|(_, t)| f(t)).map(|(b, _)| *b)
    }

    fn note(&self, channel: u8, pitch: u8, velocity: u8) -> Option<SurfaceAction> {
        if let Some(p) = &self.pads {
            if p.channel == channel + 1 {
                if let Some(index) = p.notes.iter().position(|&n| n == pitch) {
                    return Some(SurfaceAction::Pad { index, velocity });
                }
            }
        }
        self.button(|t| t.note == Some(pitch) && on_channel(t.channel, channel))
            .map(|button| SurfaceAction::Button {
                button,
                pressed: velocity > 0,
            })
    }

    /// The MIDI that lights (or darkens) a button's LED, when the script says buttons light.
    pub fn led(&self, button: Button, on: bool) -> Option<[u8; 3]> {
        self.leds.then_some(())?;
        let t = self.buttons.get(&button)?;
        led_bytes(t.cc, t.note, t.channel, on)
    }

    /// The MIDI that lights a strip button's LED.
    pub fn strip_led(&self, row: StripButton, index: usize, on: bool) -> Option<[u8; 3]> {
        self.leds.then_some(())?;
        let bank = match row {
            StripButton::Solo => &self.solo,
            StripButton::Mute => &self.mute,
            StripButton::Arm => &self.arm,
            StripButton::Select => &self.select,
        };
        let b = bank.as_ref()?;
        led_bytes(b.cc.get(index).copied(), None, b.channel, on)
    }

    /// Counts of each kind of control, for listings.
    pub fn summary(&self) -> ProfileSummary {
        let n = |b: &Option<ControlBank>| b.as_ref().map_or(0, |b| b.cc.len());
        ProfileSummary {
            id: self.id.clone(),
            name: self.name.clone(),
            vendor: self.vendor.clone(),
            protocol: self.protocol,
            knobs: n(&self.knobs),
            faders: n(&self.faders),
            pads: self.pads.as_ref().map_or(0, |p| p.notes.len()),
            buttons: self.buttons.keys().copied().collect(),
            notes: self.notes.clone(),
        }
    }
}

fn led_bytes(cc: Option<u8>, note: Option<u8>, channel: Option<u8>, on: bool) -> Option<[u8; 3]> {
    let ch = channel.map_or(0, |c| c.saturating_sub(1)) & 0x0f;
    let v = if on { 127 } else { 0 };
    match (cc, note) {
        (Some(cc), _) => Some([0xb0 | ch, cc & 0x7f, v]),
        (None, Some(n)) => Some([0x90 | ch, n & 0x7f, v]),
        _ => None,
    }
}

/// A script in brief, for listings (the settings page, MCP).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ProfileSummary {
    pub id: String,
    pub name: String,
    pub vendor: String,
    pub protocol: Protocol,
    pub knobs: usize,
    pub faders: usize,
    pub pads: usize,
    pub buttons: Vec<Button>,
    pub notes: String,
}
