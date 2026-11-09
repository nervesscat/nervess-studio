//! What a controller's actions do in the studio:
//!
//! - **Knobs** control the focused device (the one selected in the UI), a page of its
//!   parameters at a time (as many as the controller has knobs). With no device focused they
//!   pan the banked tracks.
//! - **Faders** and **strip buttons** (solo, mute, arm, select) work the tracks of the current
//!   bank; a ninth fader is the master.
//! - **Pads** play the drum device: the focused track's when it is a drum machine, else the
//!   first drum track's.
//! - **Buttons** run the transport, move the focus (track, device, page) and the bank.
//!
//! Edits come back as commands (one gesture per control and target, so a sweep is one undo
//! step); nothing here edits the project. Knobs and faders that do not move by themselves use
//! soft takeover ([`Takeover`]).

use super::pickup::{Pickup, Takeover};
use super::profile::{Button, ControlValue, ControllerProfile, StripButton, SurfaceAction};
use crate::learn::{self, DeviceLookup};
use serde::Serialize;
use studio_core::{Command, Id, MappingTarget, Project};
use studio_device::{DeviceInfo, ParamInfo, Unit};

/// Transport and editing a controller's buttons ask for; the studio carries them out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TransportAction {
    Play,
    Stop,
    Record,
    Rewind,
    Forward,
    ToggleLoop,
    ToggleMetronome,
    Undo,
    Redo,
    MarkerSet,
    MarkerPrev,
    MarkerNext,
    /// The jog wheel turned this many steps (positive: forwards).
    Jog(i8),
}

/// What handling an action asks the studio to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// Run `command` as a step of `gesture` (`Session::execute_gesture`).
    Command {
        command: Command,
        gesture: String,
    },
    Transport(TransportAction),
    /// Play (velocity > 0) or release a note on a track now: a pad on the drum device.
    Note {
        track: Id,
        pitch: u8,
        velocity: u8,
    },
    /// The focus, page or bank moved.
    Focus,
}

/// What the controllers control: shared by every connected controller, so selecting a device
/// in the UI points all their knobs at it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Focus {
    pub track: Option<Id>,
    pub device: Option<Id>,
    /// The page of the focused device's parameters the knobs are on.
    pub page: usize,
    /// The index of the first track the faders and strip buttons work.
    pub bank: usize,
}

/// How many parameters a device has, in pages of `per_page`.
pub fn page_count(info: &DeviceInfo, per_page: usize) -> usize {
    info.params.len().div_ceil(per_page.max(1)).max(1)
}

/// The parameters on page `page`, in the order the device declares them.
pub fn page_params(info: &DeviceInfo, page: usize, per_page: usize) -> &'static [ParamInfo] {
    let n = per_page.max(1);
    let start = (page * n).min(info.params.len());
    let end = (start + n).min(info.params.len());
    &info.params[start..end]
}

/// The devices of a track in signal order: instrument, then effects.
fn track_devices(project: &Project, track: Id) -> Vec<Id> {
    let Some(t) = project.track(track) else {
        return Vec::new();
    };
    t.instrument
        .iter()
        .chain(t.bus.effects.iter())
        .map(|d| d.id)
        .collect()
}

fn track_of(project: &Project, device: Id) -> Option<Id> {
    project
        .tracks
        .iter()
        .find(|t| track_devices(project, t.id).contains(&device))
        .map(|t| t.id)
}

impl Focus {
    /// Points the controllers at a track and device (the UI's selection). The device's track
    /// becomes the focused track; a track alone focuses its first device.
    pub fn select(&mut self, project: &Project, track: Option<Id>, device: Option<Id>) {
        let device = device.filter(|d| project.device(*d).is_some());
        let track = device
            .and_then(|d| track_of(project, d))
            .or(track.filter(|t| project.track(*t).is_some()));
        let device =
            device.or_else(|| track.and_then(|t| track_devices(project, t).first().copied()));
        if self.device != device {
            self.page = 0;
        }
        self.track = track;
        self.device = device;
    }

    /// Drops what no longer exists (after any edit).
    pub fn follow(&mut self, project: &Project) {
        if self.device.is_some_and(|d| project.device(d).is_none()) {
            self.device = None;
            self.page = 0;
        }
        if self.track.is_some_and(|t| project.track(t).is_none()) {
            self.track = None;
        }
        self.bank = self.bank.min(project.tracks.len().saturating_sub(1));
    }
}

/// A connected controller and its soft-takeover state.
#[derive(Debug, Clone)]
pub struct Surface {
    pub profile: ControllerProfile,
    pub takeover: Takeover,
    knobs: Vec<(Option<MappingTarget>, Pickup)>,
    faders: Vec<(Option<MappingTarget>, Pickup)>,
}

/// One knob as the controller shows it: what it is on now.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct KnobView {
    pub index: usize,
    pub label: String,
    /// Where the value sits, 0..1.
    pub position: f32,
    /// Whether turning the hardware knob moves the value now; false while soft takeover waits
    /// for the knob to reach it (turn it towards `position`).
    pub following: bool,
}

/// What a controller controls now, for the settings page and scribble strips.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SurfaceView {
    pub profile: String,
    pub device: Option<String>,
    pub page: usize,
    pub pages: usize,
    pub takeover: Takeover,
    pub knobs: Vec<KnobView>,
    /// Track names under the faders.
    pub faders: Vec<String>,
}

const FADER_STRIPS_WITH_MASTER: usize = 9;

impl Surface {
    pub fn new(profile: ControllerProfile) -> Self {
        let takeover = if profile.motorized {
            Takeover::Jump
        } else {
            Takeover::Pickup
        };
        Self {
            profile,
            takeover,
            knobs: Vec::new(),
            faders: Vec::new(),
        }
    }

    fn knob_count(&self) -> usize {
        self.profile.knobs.as_ref().map_or(8, |k| k.cc.len().max(1))
    }

    /// Faders and strip rows working tracks (a ninth fader is the master).
    fn strip_count(&self) -> usize {
        let faders = self.profile.faders.as_ref().map_or(0, |f| f.cc.len());
        let rows = [
            &self.profile.solo,
            &self.profile.mute,
            &self.profile.arm,
            &self.profile.select,
        ]
        .iter()
        .filter_map(|b| b.as_ref().map(|b| b.cc.len()))
        .max()
        .unwrap_or(0);
        let tracks = if faders == FADER_STRIPS_WITH_MASTER {
            faders - 1
        } else {
            faders
        };
        tracks.max(rows).max(1)
    }

    fn banked_track(&self, focus: &Focus, project: &Project, index: usize) -> Option<Id> {
        project.tracks.get(focus.bank + index).map(|t| t.id)
    }

    /// Carries out one action. `devices` finds device descriptions by kind.
    pub fn handle(
        &mut self,
        action: SurfaceAction,
        focus: &mut Focus,
        project: &Project,
        devices: DeviceLookup,
    ) -> Vec<Outcome> {
        match action {
            SurfaceAction::Knob { index, value } => self
                .knob(index, value, focus, project, devices)
                .into_iter()
                .collect(),
            SurfaceAction::Fader { index, value } => self
                .fader(index, value, focus, project)
                .into_iter()
                .collect(),
            SurfaceAction::Pad { index, velocity } => {
                let pitch = self
                    .profile
                    .pads
                    .as_ref()
                    .and_then(|p| p.notes.get(index).copied());
                match (pitch, drum_track(focus, project, devices)) {
                    (Some(pitch), Some(track)) => vec![Outcome::Note {
                        track,
                        pitch,
                        velocity,
                    }],
                    _ => Vec::new(),
                }
            }
            SurfaceAction::Strip {
                row,
                index,
                pressed: true,
            } => {
                let Some(track) = self.banked_track(focus, project, index) else {
                    return Vec::new();
                };
                let t = project.track(track).expect("banked track exists");
                let command = match row {
                    StripButton::Solo => Command::SetTrackSolo {
                        track,
                        solo: !t.solo,
                    },
                    StripButton::Mute => Command::SetTrackMute {
                        track,
                        mute: !t.mute,
                    },
                    StripButton::Arm => Command::SetTrackArmed {
                        track,
                        armed: !t.armed,
                    },
                    StripButton::Select => {
                        focus.select(project, Some(track), None);
                        return vec![Outcome::Focus];
                    }
                };
                vec![Outcome::Command {
                    command,
                    gesture: format!("surface:{row:?}:{track}"),
                }]
            }
            SurfaceAction::Strip { .. } => Vec::new(),
            SurfaceAction::Button {
                button,
                pressed: true,
            } => self
                .button(button, focus, project, devices)
                .into_iter()
                .collect(),
            SurfaceAction::Button { .. } => Vec::new(),
        }
    }

    fn knob(
        &mut self,
        index: usize,
        value: ControlValue,
        focus: &Focus,
        project: &Project,
        devices: DeviceLookup,
    ) -> Option<Outcome> {
        let device = focus
            .device
            .and_then(|d| project.device(d).map(|dev| (d, dev)));
        let Some((id, dev)) = device else {
            // No device: knobs pan the banked tracks.
            let track = self.banked_track(focus, project, index)?;
            let current = (project.track(track)?.bus.pan + 1.0) / 2.0;
            let target = MappingTarget::TrackPan { track };
            let pos = self.position(true, index, &target, value, current)?;
            let pan = (pos * 2.0 - 1.0).clamp(-1.0, 1.0);
            let pan = if (pan).abs() < 0.008 { 0.0 } else { pan };
            return (pan != project.track(track)?.bus.pan).then(|| Outcome::Command {
                command: Command::SetTrackPan { track, pan },
                gesture: format!("surface:pan:{track}"),
            });
        };
        let info = devices(&dev.kind)?;
        let p = page_params(info, focus.page, self.knob_count()).get(index)?;
        let current = dev.params.get(p.id).copied().unwrap_or(p.default);
        let new = match (p.unit, value) {
            (Unit::Toggle, ControlValue::Absolute(v)) => {
                if v >= 64 {
                    p.max
                } else {
                    p.min
                }
            }
            (Unit::Toggle, ControlValue::Relative(d)) => {
                if d > 0 {
                    p.max
                } else {
                    p.min
                }
            }
            (Unit::Choice, ControlValue::Relative(d)) => {
                (current.round() + d.signum() as f32).clamp(p.min, p.max)
            }
            (Unit::Choice, ControlValue::Absolute(v)) => learn::param_value(p, v as f32 / 127.0),
            _ => {
                let target = MappingTarget::Param {
                    device: id,
                    param: p.id.into(),
                };
                let pos = self.position(
                    true,
                    index,
                    &target,
                    value,
                    learn::param_position(p, current),
                )?;
                learn::param_value(p, pos)
            }
        };
        (new != current).then(|| Outcome::Command {
            command: Command::SetParam {
                device: id,
                param: p.id.into(),
                value: new,
            },
            gesture: format!("surface:param:{id}:{}", p.id),
        })
    }

    fn fader(
        &mut self,
        index: usize,
        value: ControlValue,
        focus: &Focus,
        project: &Project,
    ) -> Option<Outcome> {
        let faders = self.profile.faders.as_ref().map_or(0, |f| f.cc.len());
        let master = faders == FADER_STRIPS_WITH_MASTER && index == faders - 1;
        let (target, current_db) = if master {
            (MappingTarget::MasterVolume, project.master.volume_db)
        } else {
            let track = self.banked_track(focus, project, index)?;
            (
                MappingTarget::TrackVolume { track },
                project.track(track)?.bus.volume_db,
            )
        };
        let pos = self.position(false, index, &target, value, learn::db_to_fader(current_db))?;
        let volume_db = learn::fader_to_db(pos);
        if volume_db == current_db {
            return None;
        }
        Some(match target {
            MappingTarget::TrackVolume { track } => Outcome::Command {
                command: Command::SetTrackVolume { track, volume_db },
                gesture: format!("surface:volume:{track}"),
            },
            _ => Outcome::Command {
                command: Command::SetMasterVolume { volume_db },
                gesture: "surface:volume:master".into(),
            },
        })
    }

    /// The position a knob or fader moves its target to, after soft takeover; relative
    /// encoders step from the current value (100 steps end to end).
    fn position(
        &mut self,
        knob: bool,
        index: usize,
        target: &MappingTarget,
        value: ControlValue,
        current: f32,
    ) -> Option<f32> {
        match value {
            ControlValue::Relative(d) => Some((current + d as f32 / 100.0).clamp(0.0, 1.0)),
            ControlValue::Absolute(v) => {
                let slots = if knob {
                    &mut self.knobs
                } else {
                    &mut self.faders
                };
                if slots.len() <= index {
                    slots.resize(index + 1, (None, Pickup::default()));
                }
                let (on, pickup) = &mut slots[index];
                if on.as_ref() != Some(target) {
                    *on = Some(target.clone());
                    pickup.reset();
                }
                pickup.apply(self.takeover, v as f32 / 127.0, current)
            }
        }
    }

    fn button(
        &mut self,
        button: Button,
        focus: &mut Focus,
        project: &Project,
        devices: DeviceLookup,
    ) -> Option<Outcome> {
        use TransportAction as T;
        let transport = match button {
            Button::Play => Some(T::Play),
            Button::Stop => Some(T::Stop),
            Button::Record => Some(T::Record),
            Button::Rewind => Some(T::Rewind),
            Button::Forward => Some(T::Forward),
            Button::Loop => Some(T::ToggleLoop),
            Button::Metronome => Some(T::ToggleMetronome),
            Button::Undo => Some(T::Undo),
            Button::Redo => Some(T::Redo),
            Button::MarkerSet => Some(T::MarkerSet),
            Button::MarkerPrev => Some(T::MarkerPrev),
            Button::MarkerNext => Some(T::MarkerNext),
            _ => None,
        };
        if let Some(t) = transport {
            return Some(Outcome::Transport(t));
        }
        let before = focus.clone();
        match button {
            Button::TrackPrev | Button::TrackNext => {
                let ids: Vec<Id> = project.tracks.iter().map(|t| t.id).collect();
                let at = focus.track.and_then(|t| ids.iter().position(|i| *i == t));
                let next = step(at, ids.len(), button == Button::TrackNext)?;
                focus.select(project, Some(ids[next]), None);
            }
            Button::DevicePrev | Button::DeviceNext => {
                let ids = track_devices(project, focus.track?);
                let at = focus.device.and_then(|d| ids.iter().position(|i| *i == d));
                let next = step(at, ids.len(), button == Button::DeviceNext)?;
                focus.select(project, focus.track, Some(ids[next]));
            }
            Button::PagePrev | Button::PageNext => {
                let dev = project.device(focus.device?)?;
                let pages = page_count(devices(&dev.kind)?, self.knob_count());
                focus.page = if button == Button::PageNext {
                    (focus.page + 1).min(pages - 1)
                } else {
                    focus.page.saturating_sub(1)
                };
            }
            Button::BankPrev | Button::BankNext => {
                let n = self.strip_count();
                let last = project.tracks.len().saturating_sub(1) / n * n;
                focus.bank = if button == Button::BankNext {
                    (focus.bank + n).min(last)
                } else {
                    focus.bank.saturating_sub(n)
                };
            }
            _ => {}
        }
        (*focus != before).then_some(Outcome::Focus)
    }

    /// Whether knob `index` moves `target` when turned now (relative encoders and jump always
    /// do; with pickup or scale, once it has caught the value).
    fn following(&self, index: usize, target: &MappingTarget) -> bool {
        let relative = self
            .profile
            .knobs
            .as_ref()
            .is_some_and(|k| k.mode != super::profile::EncoderMode::Absolute);
        relative
            || self.takeover == Takeover::Jump
            || self
                .knobs
                .get(index)
                .is_some_and(|(on, p)| on.as_ref() == Some(target) && p.engaged())
    }

    /// What the controller controls now.
    pub fn view(&self, focus: &Focus, project: &Project, devices: DeviceLookup) -> SurfaceView {
        let n = self.knob_count();
        let dev = focus.device.and_then(|d| project.device(d));
        let info = dev.and_then(|d| devices(&d.kind));
        let knobs = match (dev, info) {
            (Some(d), Some(info)) => page_params(info, focus.page, n)
                .iter()
                .enumerate()
                .map(|(index, p)| KnobView {
                    index,
                    label: p.name.into(),
                    position: learn::param_position(
                        p,
                        d.params.get(p.id).copied().unwrap_or(p.default),
                    ),
                    following: matches!(p.unit, Unit::Toggle | Unit::Choice)
                        || self.following(
                            index,
                            &MappingTarget::Param {
                                device: d.id,
                                param: p.id.into(),
                            },
                        ),
                })
                .collect(),
            _ => (0..n)
                .filter_map(|i| {
                    let t = project.tracks.get(focus.bank + i)?;
                    Some(KnobView {
                        index: i,
                        label: format!("{} pan", t.name),
                        position: (t.bus.pan + 1.0) / 2.0,
                        following: self.following(i, &MappingTarget::TrackPan { track: t.id }),
                    })
                })
                .collect(),
        };
        SurfaceView {
            profile: self.profile.id.clone(),
            device: dev.map(|d| d.name.clone()),
            page: focus.page,
            pages: info.map_or(1, |i| page_count(i, n)),
            takeover: self.takeover,
            knobs,
            faders: (0..self.strip_count())
                .filter_map(|i| project.tracks.get(focus.bank + i).map(|t| t.name.clone()))
                .collect(),
        }
    }
}

fn step(at: Option<usize>, len: usize, forward: bool) -> Option<usize> {
    if len == 0 {
        return None;
    }
    Some(match (at, forward) {
        (None, _) => 0,
        (Some(i), true) => (i + 1).min(len - 1),
        (Some(i), false) => i.saturating_sub(1),
    })
}

fn is_drums(project: &Project, devices: DeviceLookup, track: Id) -> bool {
    project
        .track(track)
        .and_then(|t| t.instrument.as_ref())
        .and_then(|d| devices(&d.kind))
        .is_some_and(|i| i.category == "Drums")
}

/// The track pads play: the focused one when it is a drum machine, else the first drum track.
pub fn drum_track(focus: &Focus, project: &Project, devices: DeviceLookup) -> Option<Id> {
    focus
        .track
        .filter(|t| is_drums(project, devices, *t))
        .or_else(|| {
            project
                .tracks
                .iter()
                .map(|t| t.id)
                .find(|t| is_drums(project, devices, *t))
        })
}
