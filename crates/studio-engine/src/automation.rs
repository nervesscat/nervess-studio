//! Automation playback: the project's lanes resolved to what the renderer touches.
//!
//! [`Automation::plan`] runs on the control side (in [`crate::Syncer::prepare`]): each enabled
//! lane with points becomes a [`Lane`] whose target is already resolved (a track's index, a
//! device's id and `&'static` param id) and whose values are clamped to the target's range. The
//! renderer evaluates the plan per block without allocating: device params are set once per
//! block (smoothing is the device's job), mixer gains are ramped across the block.
//!
//! Automation plays only while the transport does. With the transport stopped the mixer uses
//! its faders and automated device params go back to their own (manual) values.

use studio_core::{AutomationTarget, Id, Project};
use studio_device::{DeviceInfo, Unit};

#[derive(Debug, Clone, Copy, PartialEq)]
enum Slot {
    TrackVolume(usize),
    TrackPan(usize),
    MasterVolume,
    Device {
        device: Id,
        param: &'static str,
        /// The value the project gives the param, restored when automation stops.
        base: f32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Point {
    beat: f64,
    value: f32,
    curve: f32,
}

#[derive(Debug)]
struct Lane {
    slot: Slot,
    points: Vec<Point>,
    /// For device lanes: the value last given to the device, if automation gave it one.
    applied: Option<f32>,
    /// A choice or a switch: the lane moves from one whole value to the next, never between.
    discrete: bool,
}

impl Lane {
    /// Value at `beat`: interpolated between breakpoints, held before the first and after the
    /// last. A lane always has at least one point.
    fn value_at(&self, beat: f64) -> f32 {
        let pts = &self.points;
        let i = pts.partition_point(|p| p.beat <= beat);
        if i == 0 {
            return pts[0].value;
        }
        if i == pts.len() {
            return pts[i - 1].value;
        }
        let (a, b) = (pts[i - 1], pts[i]);
        let mut t = ((beat - a.beat) / (b.beat - a.beat)).clamp(0.0, 1.0) as f32;
        if a.curve != 0.0 {
            // 4^curve: 1 is a straight line, above 1 starts slow, below 1 starts fast.
            t = t.powf(4f32.powf(a.curve));
        }
        a.value + (b.value - a.value) * t
    }
}

/// The resolved lanes of one project snapshot.
#[derive(Debug, Default)]
pub(crate) struct Automation {
    lanes: Vec<Lane>,
    /// Per track (project order): the index of its volume / pan lane.
    track_volume: Vec<Option<u32>>,
    track_pan: Vec<Option<u32>>,
    master: Option<u32>,
}

const VOLUME: (f32, f32) = (-144.0, 24.0);

impl Automation {
    /// Resolves the project's enabled lanes. `info` gives the description of a device the
    /// renderer holds (`None`: no instance, so its lanes are skipped). Allocates.
    pub(crate) fn plan(
        project: &Project,
        info: impl Fn(Id) -> Option<&'static DeviceInfo>,
    ) -> Self {
        let mut a = Self {
            lanes: Vec::new(),
            track_volume: vec![None; project.tracks.len()],
            track_pan: vec![None; project.tracks.len()],
            master: None,
        };
        let track = |id: Id| project.tracks.iter().position(|t| t.id == id);
        for lane in &project.automation {
            if !lane.enabled || lane.points.is_empty() {
                continue;
            }
            let mut discrete = false;
            let (slot, (min, max)) = match &lane.target {
                AutomationTarget::TrackVolume { track: t } => {
                    let Some(i) = track(*t) else { continue };
                    (Slot::TrackVolume(i), VOLUME)
                }
                AutomationTarget::TrackPan { track: t } => {
                    let Some(i) = track(*t) else { continue };
                    (Slot::TrackPan(i), (-1.0, 1.0))
                }
                AutomationTarget::MasterVolume => (Slot::MasterVolume, VOLUME),
                AutomationTarget::DeviceParam { device, param } => {
                    let (Some(info), Some(d)) = (info(*device), project.device(*device)) else {
                        continue;
                    };
                    let Some(p) = info.params.iter().find(|p| p.id == param) else {
                        continue;
                    };
                    let base = d.params.get(p.id).copied().unwrap_or(p.default);
                    discrete = matches!(p.unit, Unit::Choice | Unit::Toggle);
                    let slot = Slot::Device {
                        device: *device,
                        param: p.id,
                        base,
                    };
                    (slot, (p.min.min(p.max), p.max.max(p.min)))
                }
            };
            let mut points: Vec<Point> = lane
                .points
                .iter()
                .filter(|p| p.beat.is_finite() && p.value.is_finite())
                .map(|p| Point {
                    beat: p.beat,
                    value: p.value.clamp(min, max),
                    curve: if p.curve.is_finite() {
                        p.curve.clamp(-1.0, 1.0)
                    } else {
                        0.0
                    },
                })
                .collect();
            if points.is_empty() {
                continue;
            }
            points.sort_by(|a, b| a.beat.total_cmp(&b.beat));
            let index = Some(a.lanes.len() as u32);
            match slot {
                Slot::TrackVolume(i) => a.track_volume[i] = index,
                Slot::TrackPan(i) => a.track_pan[i] = index,
                Slot::MasterVolume => a.master = index,
                Slot::Device { .. } => {}
            }
            a.lanes.push(Lane {
                slot,
                points,
                applied: None,
                discrete,
            });
        }
        a
    }

    /// Hands over from the plan the renderer had (`old`) to this one. For each device param the
    /// old plan had set and this one no longer automates, calls `restore(device, param,
    /// old_base)` so the renderer gives it back its own value. Audio thread: does not allocate.
    pub(crate) fn take_over(
        &mut self,
        old: &mut Automation,
        mut restore: impl FnMut(Id, &'static str, f32),
    ) {
        for o in &mut old.lanes {
            if o.applied.take().is_none() {
                continue;
            }
            let Slot::Device {
                device,
                param,
                base,
            } = o.slot
            else {
                continue;
            };
            let same = self.lanes.iter_mut().find(|n| {
                matches!(n.slot, Slot::Device { device: d, param: k, .. } if d == device && k == param)
            });
            match same {
                // Still automated. The update may have given the device its own value (a new
                // base, a fresh instance): NaN matches no value, so the next block sets it
                // again, and a stop still restores it.
                Some(n) => n.applied = Some(f32::NAN),
                None => restore(device, param, base),
            }
        }
    }

    /// Sets automated device params for a block starting at `beat` (`None`: transport stopped,
    /// params go back to their own values). Only calls `set` when a value changes.
    pub(crate) fn apply_devices(
        &mut self,
        beat: Option<f64>,
        mut set: impl FnMut(Id, &'static str, f32),
    ) {
        for lane in &mut self.lanes {
            let Slot::Device {
                device,
                param,
                base,
            } = lane.slot
            else {
                continue;
            };
            match beat {
                Some(b) => {
                    let mut v = lane.value_at(b);
                    if lane.discrete {
                        v = v.round();
                    }
                    if lane.applied != Some(v) {
                        set(device, param, v);
                        lane.applied = Some(v);
                    }
                }
                None => {
                    if lane.applied.take().is_some() {
                        set(device, param, base);
                    }
                }
            }
        }
    }

    /// What each device lane last gave its param (tests).
    #[cfg(test)]
    pub(crate) fn applied(&self) -> Vec<Option<f32>> {
        let device = |l: &&Lane| matches!(l.slot, Slot::Device { .. });
        self.lanes
            .iter()
            .filter(device)
            .map(|l| l.applied)
            .collect()
    }

    /// The automated volume (dB) of the track at `index` at `beat`, if it has a lane.
    pub(crate) fn track_volume(&self, index: usize, beat: f64) -> Option<f32> {
        let lane = (*self.track_volume.get(index)?)?;
        Some(self.lanes[lane as usize].value_at(beat))
    }

    /// The automated pan of the track at `index` at `beat`, if it has a lane.
    pub(crate) fn track_pan(&self, index: usize, beat: f64) -> Option<f32> {
        let lane = (*self.track_pan.get(index)?)?;
        Some(self.lanes[lane as usize].value_at(beat))
    }

    /// The automated master volume (dB) at `beat`, if there is a lane.
    pub(crate) fn master_volume(&self, beat: f64) -> Option<f32> {
        Some(self.lanes[self.master? as usize].value_at(beat))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_core::{AutomationLane, AutomationPoint};

    fn lane(points: &[(f64, f32, f32)]) -> Lane {
        Lane {
            slot: Slot::MasterVolume,
            points: points
                .iter()
                .map(|&(beat, value, curve)| Point { beat, value, curve })
                .collect(),
            applied: None,
            discrete: false,
        }
    }

    #[test]
    fn lanes_hold_interpolate_and_step() {
        let l = lane(&[
            (1.0, 0.0, 0.0),
            (3.0, 1.0, 0.0),
            (3.0, 5.0, 0.0),
            (4.0, 5.0, 0.0),
        ]);
        assert_eq!(l.value_at(0.0), 0.0);
        assert_eq!(l.value_at(2.0), 0.5);
        assert_eq!(l.value_at(3.0), 5.0);
        assert_eq!(l.value_at(9.0), 5.0);
        let curved = lane(&[(0.0, 0.0, 1.0), (1.0, 1.0, 0.0)]);
        assert!(curved.value_at(0.5) < 0.5);
    }

    #[test]
    fn plan_skips_disabled_lanes_and_clamps() {
        let mut p = Project::default();
        p.automation.push(AutomationLane {
            id: 7,
            target: AutomationTarget::MasterVolume,
            points: vec![AutomationPoint {
                beat: 0.0,
                value: 99.0,
                curve: 0.0,
            }],
            enabled: true,
        });
        let a = Automation::plan(&p, |_| None);
        assert_eq!(a.master_volume(0.0), Some(24.0));
        p.automation[0].enabled = false;
        assert_eq!(Automation::plan(&p, |_| None).master_volume(0.0), None);
    }

    #[test]
    fn choice_and_switch_lanes_move_in_whole_steps() {
        use studio_core::{Actor, Command, Session, Source, TrackKind};
        let mut s = Session::new(Project::default());
        let me = Actor::agent("test");
        let mut run = |c| s.execute(&me, Source::Api, c).unwrap().created;
        let t = run(Command::AddTrack {
            name: "T".into(),
            kind: TrackKind::Instrument,
            color: None,
            index: None,
        })[0];
        let d = run(Command::SetInstrument {
            track: t,
            kind: "synth.basic".into(),
            name: None,
        })[0];
        let at = |beat, value| AutomationPoint {
            beat,
            value,
            curve: 0.0,
        };
        run(Command::AddAutomationLane {
            target: AutomationTarget::DeviceParam {
                device: d,
                param: "wave".into(),
            },
            points: vec![at(0.0, 0.0), at(4.0, 3.0)],
        });
        let p = s.project().clone();
        let info = studio_synths::create("synth.basic", 48_000.0)
            .unwrap()
            .info();
        let mut a = Automation::plan(&p, |_| Some(info));
        let mut seen = Vec::new();
        for i in 0..=40 {
            a.apply_devices(Some(i as f64 / 10.0), |_, _, v| seen.push(v));
        }
        assert!(seen.iter().all(|v| v.fract() == 0.0), "{seen:?}");
        assert_eq!(seen, vec![0.0, 1.0, 2.0, 3.0]);
    }
}
