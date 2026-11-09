//! Mackie HUI surfaces (and controllers with a HUI mode), both ways, over the
//! [`crate::hui`] codec: touch-sensitive motor faders on the bank's track volumes, V-pots on
//! pan (or, after the Pan button, the focused device's parameters), the strip switches
//! (select, mute, solo, rec), transport, loop, undo, bank and channel, the arrow keys (track
//! and page), the jog wheel; back out: fader positions (not while touched), LEDs and the
//! 4-character strip names. HUI wants a ping about once a second, which [`HuiSurface::feedback`]
//! sends.

use super::feedback::TransportLights;
use super::mcu::VPotMode;
use super::profile::{
    Button, ControlBank, ControlValue, ControllerProfile, StripButton, SurfaceAction,
};
use super::surface::{page_params, Focus, Outcome, Surface, TransportAction};
use crate::hui::{self, HuiButton, HuiDecoder, HuiInput};
use crate::learn::{self, DeviceLookup};
use std::collections::HashMap;
use studio_core::{Command, Project};

const STRIPS: usize = 8;
/// Feedback calls between pings (the studio refreshes ten times a second).
const PING_EVERY: u32 = 10;

/// One connected HUI surface.
pub struct HuiSurface {
    pub profile: ControllerProfile,
    pub mode: VPotMode,
    decoder: HuiDecoder,
    inner: Surface,
    touched: [bool; STRIPS],
    shown: HashMap<(u8, u8), Vec<u8>>,
    calls: u32,
}

impl HuiSurface {
    pub fn new(profile: ControllerProfile) -> Self {
        let bank = |cc: Vec<u8>| {
            Some(ControlBank {
                cc,
                channel: None,
                mode: Default::default(),
            })
        };
        let strips: Vec<u8> = (0..STRIPS as u8).collect();
        let layout = ControllerProfile {
            knobs: bank(strips.clone()),
            faders: bank(strips.clone()),
            solo: bank(strips.clone()),
            mute: bank(strips.clone()),
            arm: bank(strips.clone()),
            select: bank(strips),
            motorized: true,
            ..profile.clone()
        };
        Self {
            profile,
            mode: VPotMode::Pan,
            decoder: HuiDecoder::new(),
            inner: Surface::new(layout),
            touched: [false; STRIPS],
            shown: HashMap::new(),
            calls: 0,
        }
    }

    /// Carries out one message from the surface.
    pub fn handle(
        &mut self,
        bytes: &[u8],
        focus: &mut Focus,
        project: &Project,
        devices: DeviceLookup,
    ) -> Vec<Outcome> {
        let Some(input) = self.decoder.decode(bytes) else {
            return Vec::new();
        };
        match input {
            HuiInput::Ping | HuiInput::PingReply => Vec::new(),
            HuiInput::Fader { strip, value } => {
                let Some(t) = project.tracks.get(focus.bank + strip as usize) else {
                    return Vec::new();
                };
                let volume_db = learn::fader_to_db(value.min(16383) as f32 / 16383.0);
                if t.bus.volume_db == volume_db {
                    return Vec::new();
                }
                vec![Outcome::Command {
                    command: Command::SetTrackVolume {
                        track: t.id,
                        volume_db,
                    },
                    gesture: format!("surface:volume:{}", t.id),
                }]
            }
            HuiInput::VPot { strip, delta } => match self.mode {
                VPotMode::Plugin => self.inner.handle(
                    SurfaceAction::Knob {
                        index: strip as usize,
                        value: ControlValue::Relative(delta),
                    },
                    focus,
                    project,
                    devices,
                ),
                VPotMode::Pan => {
                    let Some(t) = project.tracks.get(focus.bank + strip as usize) else {
                        return Vec::new();
                    };
                    let pan = (t.bus.pan + delta as f32 * 0.02).clamp(-1.0, 1.0);
                    let pan = if pan.abs() < 0.005 { 0.0 } else { pan };
                    if pan == t.bus.pan {
                        return Vec::new();
                    }
                    vec![Outcome::Command {
                        command: Command::SetTrackPan { track: t.id, pan },
                        gesture: format!("surface:pan:{}", t.id),
                    }]
                }
            },
            HuiInput::Jog { delta } => vec![Outcome::Transport(TransportAction::Jog(delta))],
            HuiInput::Button { button, pressed } => {
                if let HuiButton::FaderTouch(s) = button {
                    if let Some(t) = self.touched.get_mut(s as usize) {
                        *t = pressed;
                    }
                    if !pressed {
                        self.shown.remove(&(0, s));
                    }
                    return Vec::new();
                }
                if !pressed {
                    return Vec::new();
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
                let action = match button {
                    HuiButton::Select(s) => strip(StripButton::Select, s),
                    HuiButton::Mute(s) => strip(StripButton::Mute, s),
                    HuiButton::Solo(s) => strip(StripButton::Solo, s),
                    HuiButton::RecArm(s) => strip(StripButton::Arm, s),
                    HuiButton::BankLeft => named(Button::BankPrev),
                    HuiButton::BankRight => named(Button::BankNext),
                    HuiButton::Up => named(Button::TrackPrev),
                    HuiButton::Down => named(Button::TrackNext),
                    HuiButton::Left => named(Button::PagePrev),
                    HuiButton::Right => named(Button::PageNext),
                    HuiButton::ChannelLeft | HuiButton::ChannelRight => {
                        let before = focus.bank;
                        focus.bank = if button == HuiButton::ChannelRight {
                            (focus.bank + 1).min(project.tracks.len().saturating_sub(1))
                        } else {
                            focus.bank.saturating_sub(1)
                        };
                        return if focus.bank != before {
                            vec![Outcome::Focus]
                        } else {
                            Vec::new()
                        };
                    }
                    HuiButton::Pan => {
                        self.mode = match self.mode {
                            VPotMode::Pan => VPotMode::Plugin,
                            VPotMode::Plugin => VPotMode::Pan,
                        };
                        return vec![Outcome::Focus];
                    }
                    HuiButton::Play => return t(T::Play),
                    HuiButton::Stop => return t(T::Stop),
                    HuiButton::Record => return t(T::Record),
                    HuiButton::Rewind => return t(T::Rewind),
                    HuiButton::FastForward => return t(T::Forward),
                    HuiButton::Loop => return t(T::ToggleLoop),
                    HuiButton::Undo => return t(T::Undo),
                    _ => return Vec::new(),
                };
                self.inner.handle(action, focus, project, devices)
            }
        }
    }

    /// The messages that bring the surface up to date (only what changed), and a ping now and
    /// then.
    pub fn feedback(
        &mut self,
        focus: &Focus,
        project: &Project,
        lights: TransportLights,
        devices: DeviceLookup,
    ) -> Vec<Vec<u8>> {
        let mut now: Vec<((u8, u8), Vec<u8>)> = Vec::new();
        let led = |b: HuiButton, lit: bool| {
            let (z, p) = b.zone_port();
            ((10 + z, p), hui::led(b, lit).to_vec())
        };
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
                    hui::fader(s, (pos * 16383.0).round() as u16).to_vec(),
                ));
            }
            for (b, lit) in [
                (
                    HuiButton::Select(s),
                    t.is_some_and(|t| focus.track == Some(t.id)),
                ),
                (HuiButton::Mute(s), t.is_some_and(|t| t.mute)),
                (HuiButton::Solo(s), t.is_some_and(|t| t.solo)),
                (HuiButton::RecArm(s), t.is_some_and(|t| t.armed)),
            ] {
                now.push(led(b, lit));
            }
            let name = match self.mode {
                VPotMode::Pan => t.map_or(String::new(), |t| t.name.clone()),
                VPotMode::Plugin => params
                    .get(s as usize)
                    .map_or(String::new(), |p| p.name.to_string()),
            };
            now.push(((2, s), hui::scribble_strip(s, &name)));
        }
        for (b, lit) in [
            (HuiButton::Play, lights.playing),
            (HuiButton::Stop, !lights.playing),
            (HuiButton::Record, lights.recording),
            (HuiButton::Loop, project.loop_region.is_some()),
            (HuiButton::Pan, self.mode == VPotMode::Plugin),
        ] {
            now.push(led(b, lit));
        }
        let mut out: Vec<Vec<u8>> = now
            .into_iter()
            .filter_map(|(k, m)| {
                let changed = self.shown.get(&k) != Some(&m);
                changed.then(|| {
                    self.shown.insert(k, m.clone());
                    m
                })
            })
            .collect();
        if self.calls % PING_EVERY == 0 {
            out.push(hui::ping().to_vec());
        }
        self.calls = self.calls.wrapping_add(1);
        out
    }
}
