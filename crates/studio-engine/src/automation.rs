//! Automation playback: the project's lanes resolved to what the renderer touches.
//!
//! [`Automation::plan`] runs on the control side (in [`crate::Syncer::prepare`]): each enabled
//! lane with points becomes a [`Lane`] whose target is already resolved (a track's index, a
//! device's id and `&'static` param id) and whose values are clamped to the target's range. The
//! renderer evaluates the plan per block without allocating: device params are set once per
//! block (smoothing is the device's job), mixer gains are ramped across the block.
//!
//! Each channel's [`AutomationMode`] is resolved here too: a channel in `Off` contributes no
//! lanes (its volume, pan, sends and devices keep their manual values), and in `Trim` its
//! volume and send lanes' points are offsets that the plan adds to the fader's `volume_db` or
//! the send's `level_db` (a new fader or send value is a new snapshot, so a new plan). The
//! renderer never looks at modes.
//!
//! Automation plays only while the transport does. With the transport stopped the mixer uses
//! its faders and sends' own levels, and automated device params go back to their own
//! (manual) values.

use studio_core::{AutomationMode, AutomationTarget, CurveShape, Id, PanLaw, Project};
use studio_device::{DeviceInfo, Unit};

#[derive(Debug, Clone, Copy, PartialEq)]
enum Slot {
    TrackVolume(usize),
    TrackPan(usize),
    MasterVolume,
    /// The send from the track at this index to the return track with this id.
    Send(usize, Id),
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
    shape: CurveShape,
}

/// Where `t` (0..1 through a segment) sits between its two values: see [`CurveShape::ease`].
#[inline]
pub(crate) fn shaped(shape: CurveShape, curve: f32, t: f32) -> f32 {
    shape.ease(curve, t)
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
        match i {
            0 => pts[0].value,
            i if i == pts.len() => pts[i - 1].value,
            i => Self::segment(pts[i - 1], pts[i], beat),
        }
    }

    fn segment(a: Point, b: Point, beat: f64) -> f32 {
        let t = ((beat - a.beat) / (b.beat - a.beat)).clamp(0.0, 1.0) as f32;
        a.value + (b.value - a.value) * shaped(a.shape, a.curve, t)
    }

    /// Like [`Lane::value_at`] for beats that only move forward: `cursor` remembers the
    /// segment, so a block's frames cost one comparison each instead of a search.
    fn value_from(&self, cursor: &mut usize, beat: f64) -> f32 {
        let pts = &self.points;
        if *cursor > pts.len() || (*cursor > 0 && pts[*cursor - 1].beat > beat) {
            *cursor = pts.partition_point(|p| p.beat <= beat);
        }
        while *cursor < pts.len() && pts[*cursor].beat <= beat {
            *cursor += 1;
        }
        match *cursor {
            0 => pts[0].value,
            i if i == pts.len() => pts[i - 1].value,
            i => Self::segment(pts[i - 1], pts[i], beat),
        }
    }

    /// Whether the lane holds one value from `from` to `to` (a block needs no per-frame work).
    fn flat(&self, from: f64, to: f64) -> bool {
        let pts = &self.points;
        let i = pts.partition_point(|p| p.beat <= from);
        let j = pts.partition_point(|p| p.beat <= to);
        if i == pts.len() || j == 0 {
            return true;
        }
        let v = self.value_at(from);
        // Every point the block reaches, and the one after it, has the block's first value.
        pts[i.saturating_sub(1)..(j + 1).min(pts.len())]
            .iter()
            .all(|p| p.value == v)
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
    /// Send lanes: (track index, return track id, lane index). Few, so searched.
    sends: Vec<(usize, Id, u32)>,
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
            sends: Vec::new(),
        };
        let track = |id: Id| project.tracks.iter().position(|t| t.id == id);
        for lane in &project.automation {
            if !lane.enabled || lane.points.is_empty() {
                continue;
            }
            let mut discrete = false;
            let mode = project.automation_mode_for(&lane.target);
            if !mode.plays() {
                continue;
            }
            // Trim: a volume or send lane is an offset in dB from the fader or send level,
            // added here once.
            let trim = |volume_db: f32| match mode {
                AutomationMode::Trim => volume_db,
                _ => 0.0,
            };
            let mut offset = 0.0;
            let (slot, (min, max)) = match &lane.target {
                AutomationTarget::TrackVolume { track: t } => {
                    let Some(i) = track(*t) else { continue };
                    offset = trim(project.tracks[i].bus.volume_db);
                    (Slot::TrackVolume(i), VOLUME)
                }
                AutomationTarget::TrackPan { track: t } => {
                    let Some(i) = track(*t) else { continue };
                    (Slot::TrackPan(i), (-1.0, 1.0))
                }
                AutomationTarget::MasterVolume => {
                    offset = trim(project.master.volume_db);
                    (Slot::MasterVolume, VOLUME)
                }
                AutomationTarget::SendLevel { track: t, target } => {
                    let Some(i) = track(*t) else { continue };
                    let sends = &project.tracks[i].sends;
                    let Some(send) = sends.iter().find(|s| s.target == *target) else {
                        continue;
                    };
                    offset = trim(send.level_db);
                    (Slot::Send(i, *target), VOLUME)
                }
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
                    value: (p.value + offset).clamp(min, max),
                    curve: if p.curve.is_finite() {
                        p.curve.clamp(-1.0, 1.0)
                    } else {
                        0.0
                    },
                    shape: p.shape,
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
                Slot::Send(i, target) => a.sends.push((i, target, a.lanes.len() as u32)),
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

    /// The lane for a device param, if one is planned: its value at `beat` and what it last
    /// gave the device (see [`Automation::apply_devices`]). Does not allocate.
    pub(crate) fn device_lane(
        &self,
        device: Id,
        param: &str,
        beat: f64,
    ) -> Option<(f32, Option<f32>)> {
        self.lanes.iter().find_map(|l| match l.slot {
            Slot::Device {
                device: d,
                param: k,
                ..
            } if d == device && k == param => Some((l.value_at(beat), l.applied)),
            _ => None,
        })
    }

    /// Someone else set a device param this plan automates: the next block sets it again.
    pub(crate) fn touched(&mut self, device: Id, param: &str) {
        for l in &mut self.lanes {
            if matches!(l.slot, Slot::Device { device: d, param: k, .. } if d == device && k == param)
                && l.applied.is_some()
            {
                l.applied = Some(f32::NAN);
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

    /// The fader of the track at `index` (`None`: the master, which has no pan) for a block of
    /// `frames` from `start` (`None`: transport stopped, so the manual `volume_db` and `pan`).
    /// `(law, vca_db)`: the pan law and the dB its VCA adds. Its gains follow the lanes frame by
    /// frame. Does not allocate.
    pub(crate) fn fader(
        &self,
        index: Option<usize>,
        (volume_db, pan): (f32, f32),
        (law, vca_db): (PanLaw, f32),
        start: Option<f64>,
        beats_per_frame: f64,
        frames: usize,
    ) -> Fader<'_> {
        let (vol, pan_lane) = match index {
            Some(i) => (
                self.track_volume.get(i).copied().flatten(),
                self.track_pan.get(i).copied().flatten(),
            ),
            None => (self.master, None),
        };
        let lane = |l: Option<u32>| l.map(|l| &self.lanes[l as usize]);
        let (vol, pan_lane) = match start {
            Some(_) => (lane(vol), lane(pan_lane)),
            None => (None, None),
        };
        let start = start.unwrap_or(0.0);
        let end = start + frames as f64 * beats_per_frame;
        // A lane that holds still over the block costs no more than a fader.
        let fixed = |l: Option<&Lane>, own: f32| match l {
            Some(l) if !l.flat(start, end) => None,
            Some(l) => Some(l.value_at(start)),
            None => Some(own),
        };
        let fixed = match (fixed(vol, volume_db), fixed(pan_lane, pan)) {
            (Some(v), Some(p)) => Some(gains(index.is_some(), (law, vca_db), p, v)),
            _ => None,
        };
        Fader {
            vol: vol.map(|l| (l, 0)),
            pan: pan_lane.map(|l| (l, 0)),
            volume_db,
            pan_value: pan,
            stereo: index.is_some(),
            law: (law, vca_db),
            start,
            beats_per_frame,
            fixed,
        }
    }

    /// The gain of the send from the track at `index` to the return `target` for a block of
    /// `frames` from `start` (`None`: transport stopped, so the send's own `gain`). Follows its
    /// lane frame by frame. Does not allocate.
    pub(crate) fn send(
        &self,
        index: usize,
        target: Id,
        gain: f32,
        start: Option<f64>,
        beats_per_frame: f64,
        frames: usize,
    ) -> SendGain<'_> {
        let lane = start.and_then(|_| {
            let (.., l) = self
                .sends
                .iter()
                .find(|&&(i, t, _)| i == index && t == target)?;
            Some(&self.lanes[*l as usize])
        });
        let start = start.unwrap_or(0.0);
        let end = start + frames as f64 * beats_per_frame;
        let fixed = match lane {
            None => Some(gain),
            Some(l) if l.flat(start, end) => Some(studio_device::db_to_gain(l.value_at(start))),
            Some(_) => None,
        };
        SendGain {
            lane: lane.map(|l| (l, 0)),
            start,
            beats_per_frame,
            fixed,
        }
    }

    /// Whether a device lane moves between `from` and `to` (the block then renders in
    /// [`AUTOMATION_STEP`] sub-blocks so the param follows it closely).
    pub(crate) fn devices_move(&self, from: f64, to: f64) -> bool {
        self.lanes
            .iter()
            .any(|l| matches!(l.slot, Slot::Device { .. }) && !l.flat(from, to))
    }

    /// Whether a lane of `device` moves between `from` and `to`: the device then renders in
    /// [`AUTOMATION_STEP`] sub-blocks. Does not allocate.
    pub(crate) fn device_moves_in(&self, device: Id, from: f64, to: f64) -> bool {
        self.lanes.iter().any(|l| {
            matches!(l.slot, Slot::Device { device: d, .. } if d == device) && !l.flat(from, to)
        })
    }

    /// For a sub-block of a block spanning `from`..`to` that starts at `beat` (`prev`: the
    /// sub-block before it): calls `set` for each param of `device` whose moving lane changed
    /// between the two. Does not allocate.
    pub(crate) fn device_steps(
        &self,
        device: Id,
        (from, to): (f64, f64),
        (prev, beat): (f64, f64),
        mut set: impl FnMut(&'static str, f32),
    ) {
        for l in &self.lanes {
            let Slot::Device {
                device: d, param, ..
            } = l.slot
            else {
                continue;
            };
            if d != device || l.flat(from, to) {
                continue;
            }
            let value = |b: f64| {
                let v = l.value_at(b);
                if l.discrete {
                    v.round()
                } else {
                    v
                }
            };
            let v = value(beat);
            if v != value(prev) {
                set(param, v);
            }
        }
    }

    /// After a block whose moving device params were set sub-block by sub-block (over
    /// `from`..`to`): the next block sets them again, from its own start. Audio thread: does not
    /// allocate.
    pub(crate) fn forget_stepped(&mut self, from: f64, to: f64) {
        for l in &mut self.lanes {
            if matches!(l.slot, Slot::Device { .. }) && !l.flat(from, to) {
                l.applied = Some(f32::NAN);
            }
        }
    }
}

/// Frames between device-param updates while a lane moves (0.67 ms at 48 kHz).
pub(crate) const AUTOMATION_STEP: usize = 32;

fn gains(stereo: bool, (law, vca_db): (PanLaw, f32), pan: f32, volume_db: f32) -> (f32, f32) {
    let g = studio_device::db_to_gain(volume_db + vca_db);
    if stereo {
        crate::strip::pan_law_gains(law, pan, g)
    } else {
        (g, g)
    }
}

/// One block of a fader under automation: see [`Automation::fader`].
pub(crate) struct Fader<'a> {
    vol: Option<(&'a Lane, usize)>,
    pan: Option<(&'a Lane, usize)>,
    volume_db: f32,
    pan_value: f32,
    stereo: bool,
    law: (PanLaw, f32),
    start: f64,
    beats_per_frame: f64,
    /// The gains when nothing moves this block.
    fixed: Option<(f32, f32)>,
}

impl Fader<'_> {
    /// Whether a lane moves the gains within this block.
    pub(crate) fn moving(&self) -> bool {
        self.fixed.is_none()
    }

    /// The gains when nothing moves this block (`None`: a lane moves them).
    pub(crate) fn fixed(&self) -> Option<(f32, f32)> {
        self.fixed
    }

    /// The (left, right) gains at frame `i` of the block. Call with rising `i`.
    #[inline]
    pub(crate) fn gains(&mut self, i: usize) -> (f32, f32) {
        if let Some(g) = self.fixed {
            return g;
        }
        let (vol, pan) = self.values(i);
        self.gains_of(vol, pan)
    }

    /// The (left, right) gains of a volume (dB) and pan on this fader (its pan law).
    #[inline]
    pub(crate) fn gains_of(&self, volume_db: f32, pan: f32) -> (f32, f32) {
        gains(self.stereo, self.law, pan, volume_db)
    }

    /// The (volume dB, pan) at frame `i` of the block, before they become gains (clip
    /// envelopes start from these). Call with rising `i`.
    #[inline]
    pub(crate) fn values(&mut self, i: usize) -> (f32, f32) {
        let beat = self.start + i as f64 * self.beats_per_frame;
        let vol = match &mut self.vol {
            Some((l, c)) => l.value_from(c, beat),
            None => self.volume_db,
        };
        let pan = match &mut self.pan {
            Some((l, c)) => l.value_from(c, beat),
            None => self.pan_value,
        };
        (vol, pan)
    }
}

/// One block of a send under automation: see [`Automation::send`].
pub(crate) struct SendGain<'a> {
    lane: Option<(&'a Lane, usize)>,
    start: f64,
    beats_per_frame: f64,
    /// The gain when nothing moves this block.
    fixed: Option<f32>,
}

impl SendGain<'_> {
    /// The linear gain at frame `i` of the block. Call with rising `i`.
    #[inline]
    pub(crate) fn gain(&mut self, i: usize) -> f32 {
        if let Some(g) = self.fixed {
            return g;
        }
        let beat = self.start + i as f64 * self.beats_per_frame;
        match &mut self.lane {
            Some((l, c)) => studio_device::db_to_gain(l.value_from(c, beat)),
            None => 1.0,
        }
    }

    /// The gain for the whole block, if it holds still.
    #[inline]
    pub(crate) fn fixed(&self) -> Option<f32> {
        self.fixed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_core::{AutomationLane, AutomationPoint, CurveShape};

    fn lane(points: &[(f64, f32, f32)]) -> Lane {
        Lane {
            slot: Slot::MasterVolume,
            points: points
                .iter()
                .map(|&(beat, value, curve)| Point {
                    beat,
                    value,
                    curve,
                    shape: CurveShape::Linear,
                })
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
                shape: CurveShape::Linear,
            }],
            enabled: true,
        });
        let a = Automation::plan(&p, |_| None);
        assert_eq!(a.lanes[0].value_at(0.0), 24.0);
        p.automation[0].enabled = false;
        assert!(Automation::plan(&p, |_| None).master.is_none());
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
            shape: CurveShape::Linear,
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

    #[test]
    fn every_shape_runs_from_its_point_to_the_next() {
        let shapes = [
            CurveShape::Linear,
            CurveShape::Exponential,
            CurveShape::SCurve,
            CurveShape::Bezier,
        ];
        for shape in shapes {
            for curve in [-1.0, -0.4, 0.0, 0.5, 1.0] {
                assert!(shaped(shape, curve, 0.0).abs() < 1e-6, "{shape:?} {curve}");
                assert!(
                    (shaped(shape, curve, 1.0) - 1.0).abs() < 1e-5,
                    "{shape:?} {curve}"
                );
                let mut last = 0.0;
                for i in 1..=100 {
                    let v = shaped(shape, curve, i as f32 / 100.0);
                    assert!(v + 1e-6 >= last, "{shape:?} {curve} falls at {i}");
                    assert!((-1e-6..=1.0 + 1e-6).contains(&v));
                    last = v;
                }
            }
        }
        assert_eq!(shaped(CurveShape::Step, 0.0, 0.99), 0.0);
        assert!((shaped(CurveShape::Bezier, 0.0, 0.3) - 0.3).abs() < 1e-6);
        assert!(shaped(CurveShape::Exponential, 0.0, 0.2) > 0.5);
        assert!(shaped(CurveShape::SCurve, 0.0, 0.1) < 0.05);
        assert!((shaped(CurveShape::SCurve, 0.7, 0.5) - 0.5).abs() < 1e-6);
        assert!(shaped(CurveShape::Bezier, 1.0, 0.2) < 0.2);
        assert!(shaped(CurveShape::Bezier, -1.0, 0.2) > 0.2);
    }

    #[test]
    fn the_cursor_reads_what_a_search_reads() {
        let mut l = lane(&[
            (0.5, 1.0, 0.3),
            (1.0, -2.0, 0.0),
            (1.0, 4.0, -0.6),
            (3.0, 0.0, 0.0),
        ]);
        l.points[2].shape = CurveShape::SCurve;
        let mut c = 0;
        for i in 0..400 {
            let b = i as f64 / 100.0;
            assert_eq!(l.value_from(&mut c, b), l.value_at(b), "beat {b}");
        }
        // Going back (a loop) re-finds the segment.
        assert_eq!(l.value_from(&mut c, 0.75), l.value_at(0.75));
        assert!(l.flat(3.5, 9.0) && l.flat(0.0, 0.4) && !l.flat(0.9, 1.1));
    }

    #[test]
    fn a_send_lane_plays_only_while_the_transport_does() {
        use studio_core::{Actor, Command, Session, Source, TrackKind};
        let mut s = Session::new(Project::default());
        let mut run = |cmd| s.execute(&Actor::human(), Source::Ui, cmd).unwrap().created;
        let tracks = [TrackKind::Instrument, TrackKind::Return].map(|kind| {
            run(Command::AddTrack {
                name: "T".into(),
                kind,
                color: None,
                index: None,
            })[0]
        });
        let (t, r) = (tracks[0], tracks[1]);
        run(Command::SetSend {
            track: t,
            target: r,
            level_db: -6.0,
            pre_fader: false,
        });
        let pt = |beat, value| AutomationPoint {
            beat,
            value,
            curve: 0.0,
            shape: CurveShape::Linear,
        };
        run(Command::AddAutomationLane {
            target: AutomationTarget::SendLevel {
                track: t,
                target: r,
            },
            points: vec![pt(0.0, -20.0), pt(1.0, 0.0)],
        });
        let p = s.project();
        let a = Automation::plan(p, |_| None);
        let own = studio_device::db_to_gain(-6.0);
        // Stopped: the send's own gain, whatever the lane says.
        assert_eq!(a.send(0, r, own, None, 0.01, 64).fixed(), Some(own));
        // Another send of the track is not automated.
        assert_eq!(
            a.send(0, r + 100, 0.5, Some(0.0), 0.01, 64).fixed(),
            Some(0.5)
        );
        // Playing: the lane, frame by frame.
        let mut g = a.send(0, r, own, Some(0.0), 0.01, 64);
        assert!(g.fixed().is_none());
        for i in 0..64 {
            let want = studio_device::db_to_gain(-20.0 + 20.0 * (i as f32 * 0.01));
            assert!((g.gain(i) - want).abs() < 1e-5, "frame {i}");
        }
        // Past the last point the lane holds: one gain for the block.
        let g = a.send(0, r, own, Some(2.0), 0.01, 64);
        assert_eq!(g.fixed(), Some(1.0));
    }
}
