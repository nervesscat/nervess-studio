//! Mackie Control Universal (MCU) protocol: decode what a control surface sends, encode the
//! feedback it shows (motor faders, LEDs, V-pot rings, meters, LCD and timecode display), and
//! answer its connection handshake. Pure bytes in, bytes out: no ports, no state.

use serde::Serialize;

/// Sysex header of every MCU message, before the unit id.
pub const SYSEX_HEADER: [u8; 4] = [0xf0, 0x00, 0x00, 0x66];
/// Strip index of the master fader.
pub const MASTER: u8 = 8;
/// Characters on the 2 x 56 main LCD.
pub const LCD_LEN: usize = 112;
/// Characters per strip on one LCD line.
pub const STRIP_CHARS: usize = 7;

/// Which box a sysex message is for: the main unit or an 8-fader extender.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum McuUnit {
    Main,
    Extender,
}

impl McuUnit {
    pub fn id(self) -> u8 {
        match self {
            Self::Main => 0x14,
            Self::Extender => 0x15,
        }
    }

    pub fn from_id(id: u8) -> Option<Self> {
        match id {
            0x14 => Some(Self::Main),
            0x15 => Some(Self::Extender),
            _ => None,
        }
    }
}

/// An MCU button, by what it is. Strip buttons carry the strip (0..7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum McuButton {
    RecArm(u8),
    Solo(u8),
    Mute(u8),
    Select(u8),
    VPotPush(u8),
    Track,
    Send,
    Pan,
    Plugin,
    Eq,
    Instrument,
    BankLeft,
    BankRight,
    ChannelLeft,
    ChannelRight,
    Flip,
    GlobalView,
    NameValue,
    SmpteBeats,
    /// F1..F8 as 0..7.
    F(u8),
    MidiTracks,
    Inputs,
    AudioTracks,
    AudioInstruments,
    Aux,
    Buses,
    Outputs,
    User,
    Shift,
    Option,
    Control,
    Alt,
    Read,
    Write,
    Trim,
    Touch,
    Latch,
    Group,
    Save,
    Undo,
    Cancel,
    Enter,
    Marker,
    Nudge,
    Cycle,
    Drop,
    Replace,
    Click,
    GlobalSolo,
    Rewind,
    FastForward,
    Stop,
    Play,
    Record,
    Up,
    Down,
    Left,
    Right,
    Zoom,
    Scrub,
    UserA,
    UserB,
    /// LED only: the SMPTE indicator.
    SmpteLed,
    /// LED only: the Beats indicator.
    BeatsLed,
    /// LED only: "rude solo" (some track is soloed).
    RudeSoloLed,
    Relay,
    /// A note this map does not name.
    Other(u8),
}

const NAMED: &[(u8, McuButton)] = {
    use McuButton::*;
    &[
        (0x28, Track),
        (0x29, Send),
        (0x2a, Pan),
        (0x2b, Plugin),
        (0x2c, Eq),
        (0x2d, Instrument),
        (0x2e, BankLeft),
        (0x2f, BankRight),
        (0x30, ChannelLeft),
        (0x31, ChannelRight),
        (0x32, Flip),
        (0x33, GlobalView),
        (0x34, NameValue),
        (0x35, SmpteBeats),
        (0x36, F(0)),
        (0x37, F(1)),
        (0x38, F(2)),
        (0x39, F(3)),
        (0x3a, F(4)),
        (0x3b, F(5)),
        (0x3c, F(6)),
        (0x3d, F(7)),
        (0x3e, MidiTracks),
        (0x3f, Inputs),
        (0x40, AudioTracks),
        (0x41, AudioInstruments),
        (0x42, Aux),
        (0x43, Buses),
        (0x44, Outputs),
        (0x45, User),
        (0x46, Shift),
        (0x47, Option),
        (0x48, Control),
        (0x49, Alt),
        (0x4a, Read),
        (0x4b, Write),
        (0x4c, Trim),
        (0x4d, Touch),
        (0x4e, Latch),
        (0x4f, Group),
        (0x50, Save),
        (0x51, Undo),
        (0x52, Cancel),
        (0x53, Enter),
        (0x54, Marker),
        (0x55, Nudge),
        (0x56, Cycle),
        (0x57, Drop),
        (0x58, Replace),
        (0x59, Click),
        (0x5a, GlobalSolo),
        (0x5b, Rewind),
        (0x5c, FastForward),
        (0x5d, Stop),
        (0x5e, Play),
        (0x5f, Record),
        (0x60, Up),
        (0x61, Down),
        (0x62, Left),
        (0x63, Right),
        (0x64, Zoom),
        (0x65, Scrub),
        (0x66, UserA),
        (0x67, UserB),
        (0x71, SmpteLed),
        (0x72, BeatsLed),
        (0x73, RudeSoloLed),
        (0x76, Relay),
    ]
};

impl McuButton {
    /// The button for a note number. Fader-touch notes (0x68..0x70) are not buttons; they decode
    /// as [`McuInput::FaderTouch`].
    pub fn from_note(note: u8) -> Self {
        let strip = note & 7;
        match note {
            0x00..=0x07 => Self::RecArm(strip),
            0x08..=0x0f => Self::Solo(strip),
            0x10..=0x17 => Self::Mute(strip),
            0x18..=0x1f => Self::Select(strip),
            0x20..=0x27 => Self::VPotPush(strip),
            _ => NAMED
                .iter()
                .find(|(n, _)| *n == note)
                .map_or(Self::Other(note), |(_, b)| *b),
        }
    }

    /// The note number this button sends and lights on.
    pub fn note(self) -> u8 {
        match self {
            Self::RecArm(s) => s & 7,
            Self::Solo(s) => 0x08 + (s & 7),
            Self::Mute(s) => 0x10 + (s & 7),
            Self::Select(s) => 0x18 + (s & 7),
            Self::VPotPush(s) => 0x20 + (s & 7),
            Self::F(n) => 0x36 + (n & 7),
            Self::Other(n) => n & 0x7f,
            b => NAMED.iter().find(|(_, x)| *x == b).map_or(0, |(n, _)| *n),
        }
    }
}

/// The connection and display sysex messages (header `F0 00 00 66 <unit>`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum McuSysex {
    /// Host asks "is a surface there?" (0x00).
    DeviceQuery,
    /// Surface introduces itself with its serial and a challenge (0x01).
    HostConnectionQuery { serial: [u8; 7], challenge: [u8; 4] },
    /// Host answers the challenge (0x02).
    HostConnectionReply { serial: [u8; 7], response: [u8; 4] },
    /// Surface accepted the reply (0x03).
    HostConnectionConfirm { serial: [u8; 7] },
    /// Surface rejected the reply (0x04).
    HostConnectionError { serial: [u8; 7] },
    /// LCD text at a character offset (0x12).
    Lcd { offset: u8, text: String },
    /// Surface goes offline (0x0F).
    GoOffline,
    /// Any other command byte, with its payload.
    Other { command: u8, data: Vec<u8> },
}

/// What a surface sends, decoded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum McuInput {
    /// Strip 0..7, or [`MASTER`]; value 0..=16383.
    Fader {
        strip: u8,
        value: u16,
    },
    FaderTouch {
        strip: u8,
        touched: bool,
    },
    /// Positive is clockwise.
    VPot {
        strip: u8,
        delta: i8,
    },
    Jog {
        delta: i8,
    },
    Button {
        button: McuButton,
        pressed: bool,
    },
    Sysex {
        unit: McuUnit,
        message: McuSysex,
    },
}

/// Decodes one complete MIDI message from a surface.
pub fn decode(bytes: &[u8]) -> Option<McuInput> {
    let (&status, data) = bytes.split_first()?;
    if status == 0xf0 {
        let (unit, message) = decode_sysex(bytes)?;
        return Some(McuInput::Sysex { unit, message });
    }
    let d = |i: usize| data.get(i).copied().filter(|b| b & 0x80 == 0);
    let channel = status & 0x0f;
    match status & 0xf0 {
        0xe0 if channel <= MASTER => Some(McuInput::Fader {
            strip: channel,
            value: (d(1)? as u16) << 7 | d(0)? as u16,
        }),
        0x90 | 0x80 if channel == 0 => {
            let note = d(0)?;
            let pressed = status & 0xf0 == 0x90 && d(1)? != 0;
            Some(match note {
                0x68..=0x70 => McuInput::FaderTouch {
                    strip: note - 0x68,
                    touched: pressed,
                },
                _ => McuInput::Button {
                    button: McuButton::from_note(note),
                    pressed,
                },
            })
        }
        0xb0 if channel == 0 => match (d(0)?, d(1)?) {
            (cc @ 0x10..=0x17, v) => Some(McuInput::VPot {
                strip: cc - 0x10,
                delta: relative(v),
            }),
            (0x3c, v) => Some(McuInput::Jog { delta: relative(v) }),
            _ => None,
        },
        _ => None,
    }
}

/// Sign-magnitude relative value: bit 6 set is counter-clockwise.
fn relative(v: u8) -> i8 {
    let mag = (v & 0x3f) as i8;
    if v & 0x40 != 0 {
        -mag
    } else {
        mag
    }
}

/// Decodes an MCU sysex message (with its `F0`/`F7`).
pub fn decode_sysex(bytes: &[u8]) -> Option<(McuUnit, McuSysex)> {
    let body = bytes.strip_prefix(&SYSEX_HEADER)?.strip_suffix(&[0xf7])?;
    let (&id, rest) = body.split_first()?;
    let unit = McuUnit::from_id(id)?;
    let (&command, data) = rest.split_first()?;
    let serial = || data.get(..7)?.try_into().ok();
    let four = || data.get(7..11)?.try_into().ok();
    let message = match command {
        0x00 => McuSysex::DeviceQuery,
        0x01 => McuSysex::HostConnectionQuery {
            serial: serial()?,
            challenge: four()?,
        },
        0x02 => McuSysex::HostConnectionReply {
            serial: serial()?,
            response: four()?,
        },
        0x03 => McuSysex::HostConnectionConfirm { serial: serial()? },
        0x04 => McuSysex::HostConnectionError { serial: serial()? },
        0x0f => McuSysex::GoOffline,
        0x12 => {
            let (&offset, text) = data.split_first()?;
            McuSysex::Lcd {
                offset,
                text: text.iter().map(|&b| b as char).collect(),
            }
        }
        _ => McuSysex::Other {
            command,
            data: data.to_vec(),
        },
    };
    Some((unit, message))
}

/// The host's answer to a surface's challenge (Mackie's documented response formula).
pub fn challenge_response(c: [u8; 4]) -> [u8; 4] {
    let [l1, l2, l3, l4] = c.map(i32::from);
    [
        l1 + (l2 ^ 0x0a) - l4,
        (l3 >> 4) ^ (l1 + l4),
        (l4 - (l3 << 2)) ^ (l1 | l2),
        l2 - l3 + (0xf0 ^ (l4 << 4)),
    ]
    .map(|r| (r & 0x7f) as u8)
}

/// What the host sends back for a handshake message, if anything: the challenge reply to a
/// [`McuSysex::HostConnectionQuery`].
pub fn handshake_reply(unit: McuUnit, message: &McuSysex) -> Option<Vec<u8>> {
    match message {
        McuSysex::HostConnectionQuery { serial, challenge } => {
            let mut data = serial.to_vec();
            data.extend(challenge_response(*challenge));
            Some(sysex(unit, 0x02, &data))
        }
        _ => None,
    }
}

/// The host's "is a surface there?" query.
pub fn device_query(unit: McuUnit) -> Vec<u8> {
    sysex(unit, 0x00, &[])
}

fn sysex(unit: McuUnit, command: u8, data: &[u8]) -> Vec<u8> {
    let mut out = SYSEX_HEADER.to_vec();
    out.extend([unit.id(), command]);
    out.extend(data);
    out.push(0xf7);
    out
}

/// Moves a motor fader: strip 0..7 or [`MASTER`], value 0..=16383.
pub fn fader(strip: u8, value: u16) -> [u8; 3] {
    let v = value.min(16383);
    [0xe0 | strip.min(MASTER), (v & 0x7f) as u8, (v >> 7) as u8]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LedState {
    Off,
    On,
    Blink,
}

/// Lights a button's LED.
pub fn led(button: McuButton, state: LedState) -> [u8; 3] {
    let velocity = match state {
        LedState::Off => 0,
        LedState::On => 0x7f,
        LedState::Blink => 1,
    };
    [0x90, button.note(), velocity]
}

/// How a V-pot's LED ring shows its value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RingMode {
    /// One dot.
    Single,
    /// From the centre out, for pan and EQ gain.
    BoostCut,
    /// Filled from the left, for levels.
    Wrap,
    /// Symmetric from the centre, for width and Q.
    Spread,
}

/// Sets a V-pot's LED ring: value 0 (off) ..= 11.
pub fn vpot_ring(strip: u8, mode: RingMode, value: u8, center_led: bool) -> [u8; 3] {
    let mode = mode as u8;
    [
        0xb0,
        0x30 + (strip & 7),
        (center_led as u8) << 6 | mode << 4 | value.min(11),
    ]
}

/// Sets a strip's level meter: 0..=13 (0x0E lights the clip LED; the meter decays by itself).
pub fn meter(strip: u8, level: u8) -> [u8; 2] {
    [0xd0, (strip & 7) << 4 | level.min(13)]
}

/// Writes text on the main unit's LCD at a character offset (0..112; line 2 starts at 56).
pub fn lcd(offset: u8, text: &str) -> Vec<u8> {
    lcd_on(McuUnit::Main, offset, text)
}

/// [`lcd`] for a given unit. Text past the end of the display is dropped; non-ASCII shows as `?`.
pub fn lcd_on(unit: McuUnit, offset: u8, text: &str) -> Vec<u8> {
    let offset = offset.min(LCD_LEN as u8 - 1);
    let mut data = vec![offset];
    data.extend(text.chars().take(LCD_LEN - offset as usize).map(|c| {
        if c == ' ' || c.is_ascii_graphic() {
            c as u8
        } else {
            b'?'
        }
    }));
    sysex(unit, 0x12, &data)
}

/// One strip's name or value on the LCD: line 0 (top) or 1, padded or cut to 7 characters.
pub fn scribble_strip(strip: u8, line: u8, text: &str) -> Vec<u8> {
    let offset = (strip & 7) as usize * STRIP_CHARS + (line & 1) as usize * (LCD_LEN / 2);
    let cell: String = text
        .chars()
        .chain(std::iter::repeat(' '))
        .take(STRIP_CHARS)
        .collect();
    lcd(offset as u8, &cell)
}

/// One digit of the timecode/beats display. Position 0 is the rightmost of the ten; `dot` lights
/// its decimal point. Letters, digits and a few signs show; anything else is blank.
pub fn timecode_digit(position: u8, ch: char, dot: bool) -> [u8; 3] {
    let c = ch.to_ascii_uppercase();
    let code = match c {
        '@'..='_' => c as u8 - 0x40,
        ' '..='?' => c as u8,
        _ => b' ',
    };
    [0xb0, 0x40 + position.min(9), code | (dot as u8) << 6]
}

/// A fader position as 0.0..=1.0.
pub fn fader_to_unit(value: u16) -> f32 {
    value.min(16383) as f32 / 16383.0
}

/// 0.0..=1.0 as a fader position.
pub fn unit_to_fader(t: f32) -> u16 {
    (t.clamp(0.0, 1.0) * 16383.0).round() as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_a_fader_move_touch_and_vpot_turns() {
        // Strip 3 to 0x2000 (14-bit mid), as the surface sends it: E3 lsb msb.
        assert_eq!(
            decode(&[0xe3, 0x00, 0x40]),
            Some(McuInput::Fader {
                strip: 3,
                value: 8192
            })
        );
        assert_eq!(
            decode(&[0x90, 0x70, 0x7f]),
            Some(McuInput::FaderTouch {
                strip: MASTER,
                touched: true
            })
        );
        assert_eq!(
            decode(&[0xb0, 0x12, 0x03]),
            Some(McuInput::VPot { strip: 2, delta: 3 })
        );
        assert_eq!(
            decode(&[0xb0, 0x12, 0x41]),
            Some(McuInput::VPot {
                strip: 2,
                delta: -1
            })
        );
        assert_eq!(
            decode(&[0xb0, 0x3c, 0x45]),
            Some(McuInput::Jog { delta: -5 })
        );
    }

    #[test]
    fn transport_and_strip_buttons() {
        let press = |n| decode(&[0x90, n, 0x7f]);
        let button = |button, pressed| Some(McuInput::Button { button, pressed });
        assert_eq!(press(0x5e), button(McuButton::Play, true));
        assert_eq!(press(0x5f), button(McuButton::Record, true));
        assert_eq!(press(0x13), button(McuButton::Mute(3), true));
        assert_eq!(decode(&[0x90, 0x5d, 0x00]), button(McuButton::Stop, false));
        assert_eq!(press(0x7a), button(McuButton::Other(0x7a), true));
        for n in (0..0x68).chain(0x71..0x80) {
            assert_eq!(McuButton::from_note(n).note(), n, "note {n:#x}");
        }
        assert_eq!(led(McuButton::Play, LedState::Blink), [0x90, 0x5e, 0x01]);
    }

    #[test]
    fn fader_and_lcd_round_trip() {
        for v in [0, 1, 8192, 16383] {
            assert_eq!(
                decode(&fader(MASTER, v)),
                Some(McuInput::Fader { strip: 8, value: v })
            );
        }
        assert_eq!(unit_to_fader(fader_to_unit(12345)), 12345);
        let bytes = lcd(56, "Hello");
        assert_eq!(bytes[..6], [0xf0, 0x00, 0x00, 0x66, 0x14, 0x12]);
        assert_eq!(
            decode_sysex(&bytes),
            Some((
                McuUnit::Main,
                McuSysex::Lcd {
                    offset: 56,
                    text: "Hello".into()
                }
            ))
        );
    }

    #[test]
    fn scribble_strips_pad_and_truncate() {
        let text = |b: Vec<u8>| match decode_sysex(&b) {
            Some((_, McuSysex::Lcd { offset, text })) => (offset, text),
            other => panic!("{other:?}"),
        };
        assert_eq!(text(scribble_strip(2, 1, "Bass")), (70, "Bass   ".into()));
        assert_eq!(
            text(scribble_strip(7, 0, "Synth Lead")),
            (49, "Synth L".into())
        );
    }

    #[test]
    fn answers_the_connection_challenge() {
        // A surface's host connection query: serial then challenge.
        let query = [
            0xf0, 0x00, 0x00, 0x66, 0x14, 0x01, 0x4e, 0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x01,
            0x02, 0x03, 0x04, 0xf7,
        ];
        let Some(McuInput::Sysex { unit, message }) = decode(&query) else {
            panic!()
        };
        let reply = handshake_reply(unit, &message).unwrap();
        let Some((_, McuSysex::HostConnectionReply { serial, response })) = decode_sysex(&reply)
        else {
            panic!("{reply:x?}")
        };
        assert_eq!(serial, *b"N123456");
        assert_eq!(response, challenge_response([1, 2, 3, 4]));
        assert!(response.iter().all(|b| b & 0x80 == 0));
        assert_eq!(
            device_query(McuUnit::Extender),
            [0xf0, 0, 0, 0x66, 0x15, 0x00, 0xf7]
        );
    }

    #[test]
    fn feedback_bytes() {
        assert_eq!(
            vpot_ring(1, RingMode::BoostCut, 6, true),
            [0xb0, 0x31, 0x56]
        );
        assert_eq!(meter(5, 20), [0xd0, 0x5d]);
        assert_eq!(timecode_digit(0, '7', true), [0xb0, 0x40, 0x77]);
        assert_eq!(timecode_digit(9, 'a', false), [0xb0, 0x49, 0x01]);
    }
}
