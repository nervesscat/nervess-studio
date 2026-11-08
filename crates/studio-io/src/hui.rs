//! Mackie HUI protocol: decode what a HUI surface sends (faders, V-pots, jog, zone/port
//! switches, ping) and encode its feedback (faders, LEDs, 4-character scribble strips).
//! Pure bytes: the only state is [`HuiDecoder`]'s latched fader high bytes and zone.

use serde::Serialize;

/// A HUI switch, named by its zone and port in the standard HUI map. Strip switches carry the
/// strip (0..7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HuiButton {
    // Strip zones 0x00..0x07.
    FaderTouch(u8),
    Select(u8),
    Mute(u8),
    Solo(u8),
    Auto(u8),
    VSel(u8),
    Insert(u8),
    RecArm(u8),
    // 0x08 keyboard shortcuts.
    Ctrl,
    Shift,
    EditMode,
    Undo,
    Alt,
    Option,
    EditTool,
    Save,
    // 0x09 window.
    MixWindow,
    EditWindow,
    TransportWindow,
    MemLocWindow,
    StatusWindow,
    AltWindow,
    // 0x0A channel selection.
    ChannelLeft,
    BankLeft,
    ChannelRight,
    BankRight,
    // 0x0B assignment.
    Output,
    Input,
    Pan,
    SendE,
    SendD,
    SendC,
    SendB,
    SendA,
    // 0x0D cursor.
    Down,
    Left,
    Mode,
    Right,
    Up,
    Scrub,
    Shuttle,
    // 0x0E transport main.
    Talkback,
    Rewind,
    FastForward,
    Stop,
    Play,
    Record,
    // 0x0F transport.
    ReturnToZero,
    End,
    Online,
    Loop,
    QuickPunch,
    // 0x10 punch.
    Audition,
    Pre,
    In,
    Out,
    Post,
    // 0x17 automation mode.
    AutoTrim,
    AutoLatch,
    AutoRead,
    AutoOff,
    AutoWrite,
    AutoTouch,
    /// A switch this map does not name.
    Other {
        zone: u8,
        port: u8,
    },
}

const ZONES: &[(u8, &[HuiButton])] = {
    use HuiButton::*;
    &[
        (
            0x08,
            &[Ctrl, Shift, EditMode, Undo, Alt, Option, EditTool, Save],
        ),
        (
            0x09,
            &[
                MixWindow,
                EditWindow,
                TransportWindow,
                MemLocWindow,
                StatusWindow,
                AltWindow,
            ],
        ),
        (0x0a, &[ChannelLeft, BankLeft, ChannelRight, BankRight]),
        (
            0x0b,
            &[Output, Input, Pan, SendE, SendD, SendC, SendB, SendA],
        ),
        (0x0d, &[Down, Left, Mode, Right, Up, Scrub, Shuttle]),
        (0x0e, &[Talkback, Rewind, FastForward, Stop, Play, Record]),
        (0x0f, &[ReturnToZero, End, Online, Loop, QuickPunch]),
        (0x10, &[Audition, Pre, In, Out, Post]),
        (
            0x17,
            &[AutoTrim, AutoLatch, AutoRead, AutoOff, AutoWrite, AutoTouch],
        ),
    ]
};

impl HuiButton {
    pub fn from_zone_port(zone: u8, port: u8) -> Self {
        let s = zone;
        match (zone, port) {
            (0x00..=0x07, 0) => Self::FaderTouch(s),
            (0x00..=0x07, 1) => Self::Select(s),
            (0x00..=0x07, 2) => Self::Mute(s),
            (0x00..=0x07, 3) => Self::Solo(s),
            (0x00..=0x07, 4) => Self::Auto(s),
            (0x00..=0x07, 5) => Self::VSel(s),
            (0x00..=0x07, 6) => Self::Insert(s),
            (0x00..=0x07, 7) => Self::RecArm(s),
            _ => ZONES
                .iter()
                .find(|(z, _)| *z == zone)
                .and_then(|(_, ports)| ports.get(port as usize).copied())
                .unwrap_or(Self::Other { zone, port }),
        }
    }

    /// The (zone, port) this switch is at.
    pub fn zone_port(self) -> (u8, u8) {
        match self {
            Self::FaderTouch(s) => (s & 7, 0),
            Self::Select(s) => (s & 7, 1),
            Self::Mute(s) => (s & 7, 2),
            Self::Solo(s) => (s & 7, 3),
            Self::Auto(s) => (s & 7, 4),
            Self::VSel(s) => (s & 7, 5),
            Self::Insert(s) => (s & 7, 6),
            Self::RecArm(s) => (s & 7, 7),
            Self::Other { zone, port } => (zone, port),
            b => ZONES
                .iter()
                .find_map(|(z, ports)| Some((*z, ports.iter().position(|x| *x == b)? as u8)))
                .unwrap_or((0x7f, 0x7f)),
        }
    }
}

/// What a HUI surface sends, decoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HuiInput {
    /// Strip 0..7, value 0..=16383.
    Fader {
        strip: u8,
        value: u16,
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
        button: HuiButton,
        pressed: bool,
    },
    /// The host's ping (`90 00 00`); answer with [`ping_reply`].
    Ping,
    /// The surface's answer to a ping (`90 00 7F`): it is still there.
    PingReply,
}

/// Turns a HUI byte stream into [`HuiInput`]s. Faders and switches come as two CCs each, so
/// the first half is latched here.
#[derive(Debug, Clone, Default)]
pub struct HuiDecoder {
    fader_hi: [u8; 8],
    zone: Option<u8>,
}

impl HuiDecoder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Feeds one complete MIDI message; returns an input once one is complete.
    pub fn decode(&mut self, bytes: &[u8]) -> Option<HuiInput> {
        match *bytes {
            [0x90, 0x00, 0x00] => Some(HuiInput::Ping),
            [0x90, 0x00, 0x7f] => Some(HuiInput::PingReply),
            [0xb0, cc, v] if cc & 0x80 == 0 && v & 0x80 == 0 => match cc {
                0x00..=0x07 => {
                    self.fader_hi[cc as usize] = v;
                    None
                }
                0x20..=0x27 => {
                    let strip = cc - 0x20;
                    Some(HuiInput::Fader {
                        strip,
                        value: (self.fader_hi[strip as usize] as u16) << 7 | v as u16,
                    })
                }
                0x40..=0x47 => Some(HuiInput::VPot {
                    strip: cc - 0x40,
                    delta: relative(v),
                }),
                0x0d => Some(HuiInput::Jog { delta: relative(v) }),
                0x0f => {
                    self.zone = Some(v);
                    None
                }
                0x2f => Some(HuiInput::Button {
                    button: HuiButton::from_zone_port(self.zone?, v & 0x0f),
                    pressed: v & 0x40 != 0,
                }),
                _ => None,
            },
            _ => None,
        }
    }
}

fn relative(v: u8) -> i8 {
    v as i8 - 0x40
}

/// The host's ping; a surface answers `90 00 7F`.
pub fn ping() -> [u8; 3] {
    [0x90, 0x00, 0x00]
}

/// A surface's answer to [`ping`].
pub fn ping_reply() -> [u8; 3] {
    [0x90, 0x00, 0x7f]
}

/// Moves a motor fader: strip 0..7, value 0..=16383.
pub fn fader(strip: u8, value: u16) -> [u8; 6] {
    let s = strip & 7;
    let v = value.min(16383);
    [0xb0, s, (v >> 7) as u8, 0xb0, 0x20 + s, (v & 0x7f) as u8]
}

/// Lights or clears a switch's LED.
pub fn led(button: HuiButton, on: bool) -> [u8; 6] {
    let (zone, port) = button.zone_port();
    [0xb0, 0x0c, zone, 0xb0, 0x2c, port | (on as u8) << 6]
}

/// A strip's 4-character name display, padded or cut to 4; non-ASCII shows as `?`.
pub fn scribble_strip(strip: u8, text: &str) -> Vec<u8> {
    let mut out = vec![0xf0, 0x00, 0x00, 0x66, 0x05, 0x00, 0x10, strip & 7];
    out.extend(text.chars().chain(std::iter::repeat(' ')).take(4).map(|c| {
        if c == ' ' || c.is_ascii_graphic() {
            c as u8
        } else {
            b'?'
        }
    }));
    out.push(0xf7);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn faders_vpots_and_ping() {
        let mut d = HuiDecoder::new();
        // Strip 2 moved: high byte, then low byte.
        assert_eq!(d.decode(&[0xb0, 0x02, 0x40]), None);
        assert_eq!(
            d.decode(&[0xb0, 0x22, 0x05]),
            Some(HuiInput::Fader {
                strip: 2,
                value: 8197
            })
        );
        assert_eq!(
            d.decode(&[0xb0, 0x43, 0x42]),
            Some(HuiInput::VPot { strip: 3, delta: 2 })
        );
        assert_eq!(
            d.decode(&[0xb0, 0x43, 0x3d]),
            Some(HuiInput::VPot {
                strip: 3,
                delta: -3
            })
        );
        assert_eq!(d.decode(&[0x90, 0x00, 0x7f]), Some(HuiInput::PingReply));
        // A fader round trip through the encoder.
        let b = fader(5, 12345);
        assert_eq!(d.decode(&b[..3]), None);
        assert_eq!(
            d.decode(&b[3..]),
            Some(HuiInput::Fader {
                strip: 5,
                value: 12345
            })
        );
    }

    #[test]
    fn transport_and_strip_switches() {
        let mut d = HuiDecoder::new();
        let mut switch = |zone, port| {
            assert_eq!(d.decode(&[0xb0, 0x0f, zone]), None);
            d.decode(&[0xb0, 0x2f, port])
        };
        let button = |button, pressed| Some(HuiInput::Button { button, pressed });
        assert_eq!(switch(0x0e, 0x44), button(HuiButton::Play, true));
        assert_eq!(switch(0x0e, 0x03), button(HuiButton::Stop, false));
        assert_eq!(switch(0x0e, 0x45), button(HuiButton::Record, true));
        assert_eq!(switch(0x0e, 0x41), button(HuiButton::Rewind, true));
        assert_eq!(switch(0x0e, 0x42), button(HuiButton::FastForward, true));
        assert_eq!(switch(0x0f, 0x43), button(HuiButton::Loop, true));
        assert_eq!(switch(0x04, 0x42), button(HuiButton::Mute(4), true));
        assert_eq!(
            led(HuiButton::Solo(1), true),
            [0xb0, 0x0c, 0x01, 0xb0, 0x2c, 0x43]
        );
        for b in [HuiButton::Play, HuiButton::AutoTouch, HuiButton::RecArm(7)] {
            let (z, p) = b.zone_port();
            assert_eq!(HuiButton::from_zone_port(z, p), b);
        }
    }

    #[test]
    fn scribble_strip_pads_and_truncates() {
        let head = [0xf0, 0x00, 0x00, 0x66, 0x05, 0x00, 0x10, 0x03];
        assert_eq!(
            scribble_strip(3, "Kick Drum")[..],
            [&head[..], b"Kick", &[0xf7]].concat()
        );
        assert_eq!(
            scribble_strip(3, "Hi")[..],
            [&head[..], b"Hi  ", &[0xf7]].concat()
        );
    }
}
