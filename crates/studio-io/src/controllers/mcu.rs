//! Mackie Control Universal surfaces (and the many controllers with an MCU mode: X-Touch,
//! Platform M, KeyLab's DAW port...), both ways, over the [`crate::mackie`] codec:
//!
//! - **In**: touch-sensitive motor faders work the bank's track volumes (14-bit, the ninth is
//!   the master); V-pots pan the tracks or, in Plugin mode, turn the focused device's
//!   parameters a page at a time; strip buttons solo, mute, arm and select; transport, cycle,
//!   click, undo and markers; bank and channel buttons move the bank, the arrows move the
//!   focus (up/down: track, left/right: page) and the jog wheel nudges the playhead.
//! - **Out**: fader positions (not while touched), LEDs, V-pot rings and the scribble strips
//!   (track names, pan or parameter names), sending only what changed. The handshake is
//!   answered.

use super::feedback::TransportLights;
use super::profile::{
    Button, ControlBank, ControlValue, ControllerProfile, StripButton, SurfaceAction,
};
use super::surface::{page_params, Focus, Outcome, Surface, TransportAction};
use crate::learn::{self, DeviceLookup};
use crate::mackie::{self, LedState, McuButton, McuInput, McuUnit, RingMode};
use std::collections::HashMap;
use studio_core::{Command, Project};

const STRIPS: usize = 8;

/// What the V-pots turn.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VPotMode {
    #[default]
    Pan,
    /// The focused device's parameters.
    Plugin,
}

/// One connected Mackie Control surface.
pub struct McuSurface {
    pub profile: ControllerProfile,
    pub mode: VPotMode,
    /// Strips before this unit's first (8 for an extender).
    offset: usize,
    unit: McuUnit,
    /// The plain surface the strips, pages and banks go through.
    inner: Surface,
    touched: [bool; STRIPS + 1],
    /// What each display element shows, to send only changes.
    shown: HashMap<(u8, u8), Vec<u8>>,
}

impl McuSurface {
    pub fn new(profile: ControllerProfile) -> Self {
        let bank = |cc: Vec<u8>| {
            Some(ControlBank {
                cc,
                channel: None,
                mode: Default::default(),
            })
        };
        let strips: Vec<u8> = (0..STRIPS as u8).collect();
        // The layout the plain surface works with: eight knobs, eight strips and a master.
        let layout = ControllerProfile {
            knobs: bank(strips.clone()),
            faders: bank((0..=STRIPS as u8).collect()),
            solo: bank(strips.clone()),
            mute: bank(strips.clone()),
            arm: bank(strips.clone()),
            select: bank(strips),
            motorized: true,
            ..profile.clone()
        };
        let offset = profile.strip_offset;
        let unit = if offset > 0 {
            McuUnit::Extender
        } else {
            McuUnit::Main
        };
        Self {
            profile,
            offset,
            unit,
            mode: VPotMode::Pan,
            inner: Surface::new(layout),
            touched: [false; STRIPS + 1],
            shown: HashMap::new(),
        }
    }

    /// Everything is sent again (the surface came online).
    pub fn reset_display(&mut self) {
        self.shown.clear();
    }

    /// Carries out one message from the surface. Returns what the studio should do and any
    /// replies for the surface (the handshake). An extender works the eight tracks after the
    /// bank, and in Plugin mode the next page of parameters.
    pub fn handle(
        &mut self,
        bytes: &[u8],
        focus: &mut Focus,
        project: &Project,
        devices: DeviceLookup,
    ) -> (Vec<Outcome>, Vec<Vec<u8>>) {
        let mut f = self.shifted(focus);
        let out = self.handle_shifted(bytes, &mut f, project, devices);
        self.unshift(&f, focus);
        out
    }

    /// The focus as this unit sees it.
    fn shifted(&self, focus: &Focus) -> Focus {
        let mut f = focus.clone();
        if self.offset > 0 {
            f.bank += self.offset;
            f.page += 1;
        }
        f
    }

    fn unshift(&self, f: &Focus, focus: &mut Focus) {
        *focus = f.clone();
        if self.offset > 0 {
            focus.bank = f.bank.saturating_sub(self.offset);
            focus.page = f.page.saturating_sub(1);
        }
    }

    /// One strip's line of text on this unit's display.
    fn strip_text(&self, strip: u8, line: u8, text: &str) -> Vec<u8> {
        if self.unit == McuUnit::Main {
            return mackie::scribble_strip(strip, line, text);
        }
        let offset = (strip & 7) as usize * mackie::STRIP_CHARS
            + (line & 1) as usize * (mackie::LCD_LEN / 2);
        let cell: String = text
            .chars()
            .chain(std::iter::repeat(' '))
            .take(mackie::STRIP_CHARS)
            .collect();
        mackie::lcd_on(self.unit, offset as u8, &cell)
    }

    fn handle_shifted(
        &mut self,
        bytes: &[u8],
        focus: &mut Focus,
        project: &Project,
        devices: DeviceLookup,
    ) -> (Vec<Outcome>, Vec<Vec<u8>>) {
        let Some(input) = mackie::decode(bytes) else {
            return (Vec::new(), Vec::new());
        };
        let out = match input {
            McuInput::Sysex { unit, message } => {
                if matches!(message, mackie::McuSysex::HostConnectionConfirm { .. }) {
                    self.shown.clear();
                }
                let reply = mackie::handshake_reply(unit, &message);
                return (Vec::new(), reply.into_iter().collect());
            }
            McuInput::Fader { strip, value } => {
                fader(strip, value, focus, project).into_iter().collect()
            }
            McuInput::FaderTouch { strip, touched } => {
                if let Some(t) = self.touched.get_mut(strip as usize) {
                    *t = touched;
                }
                if !touched {
                    // Snap back to the value when let go.
                    self.shown.remove(&(0, strip));
                }
                Vec::new()
            }
            McuInput::VPot { strip, delta } => match self.mode {
                VPotMode::Plugin => self.inner.handle(
                    SurfaceAction::Knob {
                        index: strip as usize,
                        value: ControlValue::Relative(delta),
                    },
                    focus,
                    project,
                    devices,
                ),
                VPotMode::Pan => pan(strip, delta, focus, project).into_iter().collect(),
            },
            McuInput::Jog { delta } => vec![Outcome::Transport(TransportAction::Jog(delta))],
            McuInput::Button { button, pressed } => {
                if !pressed {
                    return (Vec::new(), Vec::new());
                }
                let strip = |row, s: u8| SurfaceAction::Strip {
                    row,
                    index: s as usize,
                    pressed: true,
                };
                let named = |b| SurfaceAction::Button {
                    button: b,
                    pressed: true,
                };
                let t = |a| vec![Outcome::Transport(a)];
                use TransportAction as T;
                match button {
                    McuButton::RecArm(s) => {
                        self.inner
                            .handle(strip(StripButton::Arm, s), focus, project, devices)
                    }
                    McuButton::Solo(s) => {
                        self.inner
                            .handle(strip(StripButton::Solo, s), focus, project, devices)
                    }
                    McuButton::Mute(s) => {
                        self.inner
                            .handle(strip(StripButton::Mute, s), focus, project, devices)
                    }
                    McuButton::Select(s) => {
                        self.inner
                            .handle(strip(StripButton::Select, s), focus, project, devices)
                    }
                    McuButton::VPotPush(s) => match self.mode {
                        // Push a pan pot: back to the centre.
                        VPotMode::Pan => center(s, focus, project).into_iter().collect(),
                        VPotMode::Plugin => Vec::new(),
                    },
                    McuButton::Pan => self.set_mode(VPotMode::Pan),
                    McuButton::Plugin => self.set_mode(VPotMode::Plugin),
                    McuButton::BankLeft => {
                        self.inner
                            .handle(named(Button::BankPrev), focus, project, devices)
                    }
                    McuButton::BankRight => {
                        self.inner
                            .handle(named(Button::BankNext), focus, project, devices)
                    }
                    McuButton::ChannelLeft | McuButton::ChannelRight => {
                        let before = focus.bank;
                        focus.bank = if button == McuButton::ChannelRight {
                            (focus.bank + 1).min(project.tracks.len().saturating_sub(1))
                        } else {
                            focus.bank.saturating_sub(1)
                        };
                        if focus.bank != before {
                            vec![Outcome::Focus]
                        } else {
                            Vec::new()
                        }
                    }
                    McuButton::Up => {
                        self.inner
                            .handle(named(Button::TrackPrev), focus, project, devices)
                    }
                    McuButton::Down => {
                        self.inner
                            .handle(named(Button::TrackNext), focus, project, devices)
                    }
                    McuButton::Left => {
                        self.inner
                            .handle(named(Button::PagePrev), focus, project, devices)
                    }
                    McuButton::Right => {
                        self.inner
                            .handle(named(Button::PageNext), focus, project, devices)
                    }
                    McuButton::Play => t(T::Play),
                    McuButton::Stop => t(T::Stop),
                    McuButton::Record => t(T::Record),
                    McuButton::Rewind => t(T::Rewind),
                    McuButton::FastForward => t(T::Forward),
                    McuButton::Cycle => t(T::ToggleLoop),
                    McuButton::Click => t(T::ToggleMetronome),
                    McuButton::Undo => t(T::Undo),
                    McuButton::Marker => t(T::MarkerSet),
                    _ => Vec::new(),
                }
            }
        };
        (out, Vec::new())
    }

    fn set_mode(&mut self, mode: VPotMode) -> Vec<Outcome> {
        if self.mode == mode {
            return Vec::new();
        }
        self.mode = mode;
        vec![Outcome::Focus]
    }

    /// The messages that bring the surface up to date: only what changed since last time.
    pub fn feedback(
        &mut self,
        focus: &Focus,
        project: &Project,
        lights: TransportLights,
        devices: DeviceLookup,
    ) -> Vec<Vec<u8>> {
        let f = self.shifted(focus);
        self.feedback_shifted(&f, project, lights, devices)
    }

    fn feedback_shifted(
        &mut self,
        focus: &Focus,
        project: &Project,
        lights: TransportLights,
        devices: DeviceLookup,
    ) -> Vec<Vec<u8>> {
        let mut now: Vec<((u8, u8), Vec<u8>)> = Vec::new();
        let on = |b: bool| if b { LedState::On } else { LedState::Off };
        let led = |b: McuButton, lit: bool| (b.note(), mackie::led(b, on(lit)).to_vec());
        let dev = focus.device.and_then(|d| project.device(d));
        let params = dev
            .and_then(|d| devices(&d.kind))
            .map(|info| page_params(info, focus.page, STRIPS))
            .unwrap_or(&[]);
        for s in 0..STRIPS as u8 {
            let t = project.tracks.get(focus.bank + s as usize);
            if !self.touched[s as usize] {
                let pos = t.map_or(0.0, |t| learn::db_to_fader(t.bus.volume_db));
                now.push((
                    (0, s),
                    mackie::fader(s, mackie::unit_to_fader(pos)).to_vec(),
                ));
            }
            for (b, lit) in [
                (McuButton::RecArm(s), t.is_some_and(|t| t.armed)),
                (McuButton::Solo(s), t.is_some_and(|t| t.solo)),
                (McuButton::Mute(s), t.is_some_and(|t| t.mute)),
                (
                    McuButton::Select(s),
                    t.is_some_and(|t| focus.track == Some(t.id)),
                ),
            ] {
                let (n, m) = led(b, lit);
                now.push(((1, n), m));
            }
            let (ring, bottom) = match self.mode {
                VPotMode::Pan => match t {
                    Some(t) => {
                        let v = ((t.bus.pan + 1.0) / 2.0 * 10.0).round() as u8 + 1;
                        (
                            mackie::vpot_ring(s, RingMode::Single, v, false),
                            pan_text(t.bus.pan),
                        )
                    }
                    None => (
                        mackie::vpot_ring(s, RingMode::Single, 0, false),
                        String::new(),
                    ),
                },
                VPotMode::Plugin => match (params.get(s as usize), dev) {
                    (Some(p), Some(d)) => {
                        let value = d.params.get(p.id).copied().unwrap_or(p.default);
                        let v = (learn::param_position(p, value) * 11.0).round() as u8;
                        (
                            mackie::vpot_ring(s, RingMode::Wrap, v, false),
                            p.name.to_string(),
                        )
                    }
                    _ => (
                        mackie::vpot_ring(s, RingMode::Wrap, 0, false),
                        String::new(),
                    ),
                },
            };
            now.push(((2, s), ring.to_vec()));
            let top = t.map_or(String::new(), |t| t.name.clone());
            now.push(((3, s), self.strip_text(s, 0, &top)));
            now.push(((4, s), self.strip_text(s, 1, &bottom)));
        }
        if self.offset == 0 && !self.touched[STRIPS] {
            let pos = learn::db_to_fader(project.master.volume_db);
            now.push((
                (0, STRIPS as u8),
                mackie::fader(mackie::MASTER, mackie::unit_to_fader(pos)).to_vec(),
            ));
        }
        for (b, lit) in [
            (McuButton::Play, lights.playing),
            (McuButton::Stop, !lights.playing),
            (McuButton::Record, lights.recording),
            (McuButton::Cycle, project.loop_region.is_some()),
            (McuButton::Click, project.metronome.enabled),
            (McuButton::Pan, self.mode == VPotMode::Pan),
            (McuButton::Plugin, self.mode == VPotMode::Plugin),
        ] {
            let (n, m) = led(b, lit);
            now.push(((1, n), m));
        }
        now.into_iter()
            .filter_map(|(k, m)| {
                let changed = self.shown.get(&k) != Some(&m);
                changed.then(|| {
                    self.shown.insert(k, m.clone());
                    m
                })
            })
            .collect()
    }
}

/// "C", "L25", "R100": a pan position as the strip shows it.
fn pan_text(pan: f32) -> String {
    let p = (pan * 100.0).round() as i32;
    match p {
        0 => "C".into(),
        p if p < 0 => format!("L{}", -p),
        p => format!("R{p}"),
    }
}

fn fader(strip: u8, value: u16, focus: &Focus, project: &Project) -> Option<Outcome> {
    let volume_db = learn::fader_to_db(mackie::fader_to_unit(value));
    if strip == mackie::MASTER {
        return (project.master.volume_db != volume_db).then(|| Outcome::Command {
            command: Command::SetMasterVolume { volume_db },
            gesture: "surface:volume:master".into(),
        });
    }
    let t = project.tracks.get(focus.bank + strip as usize)?;
    (t.bus.volume_db != volume_db).then(|| Outcome::Command {
        command: Command::SetTrackVolume {
            track: t.id,
            volume_db,
        },
        gesture: format!("surface:volume:{}", t.id),
    })
}

fn pan(strip: u8, delta: i8, focus: &Focus, project: &Project) -> Option<Outcome> {
    let t = project.tracks.get(focus.bank + strip as usize)?;
    let pan = (t.bus.pan + delta as f32 * 0.02).clamp(-1.0, 1.0);
    let pan = if pan.abs() < 0.005 { 0.0 } else { pan };
    (pan != t.bus.pan).then(|| Outcome::Command {
        command: Command::SetTrackPan { track: t.id, pan },
        gesture: format!("surface:pan:{}", t.id),
    })
}

fn center(strip: u8, focus: &Focus, project: &Project) -> Option<Outcome> {
    let t = project.tracks.get(focus.bank + strip as usize)?;
    (t.bus.pan != 0.0).then(|| Outcome::Command {
        command: Command::SetTrackPan {
            track: t.id,
            pan: 0.0,
        },
        gesture: format!("surface:pan:{}", t.id),
    })
}
