//! Clip envelope playback: the envelopes clips carry, resolved to what the renderer touches.
//!
//! [`ClipEnvelopes::plan`] runs on the control side (in [`crate::Syncer::prepare`]): each
//! envelope becomes a [`Span`] in song time (the clip's start to its end, its points moved to
//! song beats, absolute values clamped to the target's range), grouped per target. Clips on one
//! track that overlap do not share a moment: a later clip's span cuts the one before it short.
//!
//! While the transport is inside a span its envelope plays on top of the arrangement: an
//! absolute envelope replaces the lane (or manual) value, a modulating one adds to it, kept in
//! the target's range. Faders follow it frame by frame ([`ClipEnvelopes::fader`] wraps the
//! automation [`Fader`]); device params are set per block, in [`crate::automation::AUTOMATION_STEP`]
//! sub-blocks while an envelope moves or a span starts or ends within the block. Nothing here
//! allocates on the audio thread.

use crate::automation::{Automation, Fader};
use studio_core::{AutomationTarget, ClipEnvelopeMode, CurveShape, Id, Project};
use studio_device::DeviceInfo;

const VOLUME: (f32, f32) = (-144.0, 24.0);
const PAN: (f32, f32) = (-1.0, 1.0);

#[derive(Debug, Clone, Copy, PartialEq)]
struct Point {
    /// Song beats.
    beat: f64,
    value: f32,
    curve: f32,
    shape: CurveShape,
}

/// One clip's envelope for one target, in song time.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Span {
    start: f64,
    end: f64,
    modulate: bool,
    /// Its points in [`ClipEnvelopes::points`] (at least one).
    points: (u32, u32),
}

/// A device param some clip envelope plays.
#[derive(Debug)]
struct DeviceSlot {
    device: Id,
    param: &'static str,
    /// The value the project gives the param.
    base: f32,
    range: (f32, f32),
    /// Its spans in [`ClipEnvelopes::spans`], sorted and apart.
    spans: (u32, u32),
    /// The value last given to the device, if an envelope gave it one.
    applied: Option<f32>,
    /// What the arrangement lane had last given the param when this slot last set it (bits):
    /// when the lane sets it again, this slot does too.
    seen: Option<u32>,
}

/// The resolved clip envelopes of one project snapshot.
#[derive(Debug, Default)]
pub(crate) struct ClipEnvelopes {
    points: Vec<Point>,
    spans: Vec<Span>,
    /// Per track (project order): its volume and pan spans.
    volume: Vec<(u32, u32)>,
    pan: Vec<(u32, u32)>,
    devices: Vec<DeviceSlot>,
}

impl ClipEnvelopes {
    /// Resolves the clips' envelopes. `info` gives the description of a device the renderer
    /// holds (`None`: no instance, so its envelopes are skipped). Allocates.
    pub(crate) fn plan(
        project: &Project,
        info: impl Fn(Id) -> Option<&'static DeviceInfo>,
    ) -> Self {
        let mut out = Self {
            volume: vec![(0, 0); project.tracks.len()],
            pan: vec![(0, 0); project.tracks.len()],
            ..Self::default()
        };
        if project.clips.iter().all(|c| c.envelopes.is_empty()) {
            return out;
        }
        // Spans per target, before they are laid out apart.
        let mut by_target: Vec<(AutomationTarget, Vec<Span>)> = Vec::new();
        for c in &project.clips {
            for e in &c.envelopes {
                let ok = match &e.target {
                    AutomationTarget::TrackVolume { track }
                    | AutomationTarget::TrackPan { track } => *track == c.track,
                    AutomationTarget::MasterVolume | AutomationTarget::SendLevel { .. } => false,
                    AutomationTarget::DeviceParam { .. } => true,
                };
                let end = c.start + c.length;
                if !ok || !(c.start.is_finite() && end.is_finite() && end > c.start) {
                    continue;
                }
                let Some(range) = range(project, &e.target, &info) else {
                    continue;
                };
                let modulate = e.mode == ClipEnvelopeMode::Modulate;
                let from = out.points.len();
                for q in &e.points {
                    if !(q.beat.is_finite() && q.value.is_finite()) {
                        continue;
                    }
                    out.points.push(Point {
                        beat: c.start + q.beat,
                        value: if modulate {
                            q.value
                        } else {
                            q.value.clamp(range.0, range.1)
                        },
                        curve: if q.curve.is_finite() {
                            q.curve.clamp(-1.0, 1.0)
                        } else {
                            0.0
                        },
                        shape: q.shape,
                    });
                }
                if out.points.len() == from {
                    continue;
                }
                out.points[from..].sort_by(|a, b| a.beat.total_cmp(&b.beat));
                let span = Span {
                    start: c.start,
                    end,
                    modulate,
                    points: (from as u32, out.points.len() as u32),
                };
                match by_target.iter_mut().find(|(t, _)| t == &e.target) {
                    Some((_, spans)) => spans.push(span),
                    None => by_target.push((e.target.clone(), vec![span])),
                }
            }
        }
        for (target, mut spans) in by_target {
            spans.sort_by(|a, b| a.start.total_cmp(&b.start));
            // A later clip cuts the one before it short.
            for i in 1..spans.len() {
                let next = spans[i].start;
                spans[i - 1].end = spans[i - 1].end.min(next);
            }
            spans.retain(|s| s.end > s.start);
            let range = (
                out.spans.len() as u32,
                (out.spans.len() + spans.len()) as u32,
            );
            out.spans.extend(spans);
            let track = |id: Id| project.tracks.iter().position(|t| t.id == id);
            match target {
                AutomationTarget::TrackVolume { track: t } => {
                    if let Some(i) = track(t) {
                        out.volume[i] = range;
                    }
                }
                AutomationTarget::TrackPan { track: t } => {
                    if let Some(i) = track(t) {
                        out.pan[i] = range;
                    }
                }
                AutomationTarget::MasterVolume | AutomationTarget::SendLevel { .. } => {}
                AutomationTarget::DeviceParam { device, param } => {
                    let (Some(info), Some(d)) = (info(device), project.device(device)) else {
                        continue;
                    };
                    let Some(p) = info.params.iter().find(|p| p.id == param) else {
                        continue;
                    };
                    out.devices.push(DeviceSlot {
                        device,
                        param: p.id,
                        base: d.params.get(p.id).copied().unwrap_or(p.default),
                        range: (p.min.min(p.max), p.max.max(p.min)),
                        spans: range,
                        applied: None,
                        seen: None,
                    });
                }
            }
        }
        out
    }

    fn spans(&self, (a, b): (u32, u32)) -> &[Span] {
        &self.spans[a as usize..b as usize]
    }

    /// The span playing at `beat`, if any.
    fn active(&self, spans: (u32, u32), beat: f64) -> Option<&Span> {
        let spans = self.spans(spans);
        let i = spans.partition_point(|s| s.start <= beat);
        spans[..i].last().filter(|s| beat < s.end)
    }

    /// Whether any of `spans` plays somewhere in `from..to`.
    fn reaches(&self, spans: (u32, u32), from: f64, to: f64) -> bool {
        let spans = self.spans(spans);
        let i = spans.partition_point(|s| s.end <= from);
        spans.get(i).is_some_and(|s| s.start < to)
    }

    /// The span's envelope value at `beat`: held before its first point and after its last.
    fn value(&self, span: &Span, beat: f64) -> f32 {
        let pts = &self.points[span.points.0 as usize..span.points.1 as usize];
        let i = pts.partition_point(|p| p.beat <= beat);
        match i {
            0 => pts[0].value,
            i if i == pts.len() => pts[i - 1].value,
            i => {
                let (a, b) = (pts[i - 1], pts[i]);
                let t = ((beat - a.beat) / (b.beat - a.beat)).clamp(0.0, 1.0) as f32;
                a.value + (b.value - a.value) * a.shape.ease(a.curve, t)
            }
        }
    }

    /// What the target plays at `beat` under the span: `under` is the lane or manual value.
    fn combine(&self, span: &Span, beat: f64, under: f32, (min, max): (f32, f32)) -> f32 {
        let v = self.value(span, beat);
        if span.modulate {
            (under + v).clamp(min, max)
        } else {
            v
        }
    }

    /// Whether the span's value holds still over `from..to` and it neither starts nor ends
    /// inside (a block then needs no sub-blocks for it).
    fn still(&self, span: &Span, from: f64, to: f64) -> bool {
        if span.start > from || span.end < to {
            return false;
        }
        let pts = &self.points[span.points.0 as usize..span.points.1 as usize];
        let i = pts.partition_point(|p| p.beat <= from);
        let j = pts.partition_point(|p| p.beat <= to);
        if i == pts.len() || j == 0 {
            return true;
        }
        let v = self.value(span, from);
        pts[i.saturating_sub(1)..(j + 1).min(pts.len())]
            .iter()
            .all(|p| p.value == v)
    }

    /// Whether a device envelope moves, starts or ends between `from` and `to` (the block then
    /// renders in sub-blocks).
    pub(crate) fn devices_move(&self, from: f64, to: f64) -> bool {
        self.devices.iter().any(|d| {
            let spans = self.spans(d.spans);
            let i = spans.partition_point(|s| s.end <= from);
            spans[i..]
                .iter()
                .take_while(|s| s.start < to)
                .any(|s| !self.still(s, from, to))
        })
    }

    /// Whether any device envelope plays between `from` and `to`, still or moving.
    pub(crate) fn devices_play(&self, from: f64, to: f64) -> bool {
        self.devices.iter().any(|d| {
            let spans = self.spans(d.spans);
            let i = spans.partition_point(|s| s.end <= from);
            spans[i..].iter().any(|s| s.start < to)
        })
    }

    /// Hands over from the plan the renderer had (`old`). A param an old envelope had set that
    /// no envelope here plays goes back through `restore(device, param)`; one still played is
    /// set again on the next block. Audio thread: does not allocate.
    pub(crate) fn take_over(
        &mut self,
        old: &mut ClipEnvelopes,
        mut restore: impl FnMut(Id, &'static str),
    ) {
        for o in &mut old.devices {
            if o.applied.take().is_none() {
                continue;
            }
            match self
                .devices
                .iter_mut()
                .find(|n| n.device == o.device && n.param == o.param)
            {
                Some(n) => n.applied = Some(f32::NAN),
                None => restore(o.device, o.param),
            }
        }
    }

    /// Sets the device params envelopes play for a block starting at `beat` (`None`: transport
    /// stopped), after `automation` set its lanes for the block; a param an envelope lets go
    /// of goes back to the lane's value, else its own. Only calls `set` when a value changes.
    pub(crate) fn apply_devices(
        &mut self,
        beat: Option<f64>,
        automation: &Automation,
        mut set: impl FnMut(Id, &'static str, f32),
    ) {
        for i in 0..self.devices.len() {
            let d = &self.devices[i];
            let lane = beat.and_then(|b| automation.device_lane(d.device, d.param, b));
            let under = lane.map_or(d.base, |(v, _)| v);
            let seen = lane.and_then(|(_, applied)| applied).map(f32::to_bits);
            let value = beat.and_then(|b| {
                let span = self.active(d.spans, b)?;
                Some(self.combine(span, b, under, d.range))
            });
            let d = &mut self.devices[i];
            match value {
                Some(v) => {
                    if d.applied != Some(v) || d.seen != seen {
                        set(d.device, d.param, v);
                        d.applied = Some(v);
                    }
                    d.seen = seen;
                }
                None => {
                    if d.applied.take().is_some() {
                        set(d.device, d.param, under);
                    }
                }
            }
        }
    }

    /// The fader of the track at `index` (`None`: the master, which clips do not reach) for a
    /// block: `inner` as the arrangement plays it, with the track's clip envelopes on top
    /// frame by frame. Does not allocate.
    pub(crate) fn fader<'a>(
        &'a self,
        inner: Fader<'a>,
        index: Option<usize>,
        start: Option<f64>,
        beats_per_frame: f64,
        frames: usize,
    ) -> ClipFader<'a> {
        let (vol, pan) = match (index, start) {
            (Some(i), Some(s)) => {
                let end = s + frames as f64 * beats_per_frame;
                let pick = |r: Option<&(u32, u32)>| r.copied().filter(|r| self.reaches(*r, s, end));
                (pick(self.volume.get(i)), pick(self.pan.get(i)))
            }
            _ => (None, None),
        };
        ClipFader {
            inner,
            envelopes: self,
            vol,
            pan,
            start: start.unwrap_or(0.0),
            beats_per_frame,
        }
    }
}

/// The range of `target`'s values, if the renderer can play it.
fn range(
    project: &Project,
    target: &AutomationTarget,
    info: &impl Fn(Id) -> Option<&'static DeviceInfo>,
) -> Option<(f32, f32)> {
    match target {
        AutomationTarget::TrackVolume { .. }
        | AutomationTarget::MasterVolume
        | AutomationTarget::SendLevel { .. } => Some(VOLUME),
        AutomationTarget::TrackPan { .. } => Some(PAN),
        AutomationTarget::DeviceParam { device, param } => {
            project.device(*device)?;
            let p = info(*device)?.params.iter().find(|p| p.id == param)?;
            Some((p.min.min(p.max), p.max.max(p.min)))
        }
    }
}

/// One block of a track's fader with its clip envelopes: see [`ClipEnvelopes::fader`].
pub(crate) struct ClipFader<'a> {
    inner: Fader<'a>,
    envelopes: &'a ClipEnvelopes,
    vol: Option<(u32, u32)>,
    pan: Option<(u32, u32)>,
    start: f64,
    beats_per_frame: f64,
}

impl ClipFader<'_> {
    /// The gains for the whole block when nothing moves in it: the automation fader's, when no
    /// clip envelope reaches the block (`None`: they change by frame).
    pub(crate) fn fixed(&self) -> Option<(f32, f32)> {
        if self.vol.is_none() && self.pan.is_none() {
            self.inner.fixed()
        } else {
            None
        }
    }

    /// Whether a lane or a clip envelope moves the gains within this block.
    pub(crate) fn moving(&self) -> bool {
        self.fixed().is_none()
    }

    /// The (left, right) gains at frame `i` of the block. Call with rising `i`.
    #[inline]
    pub(crate) fn gains(&mut self, i: usize) -> (f32, f32) {
        if self.vol.is_none() && self.pan.is_none() {
            return self.inner.gains(i);
        }
        let beat = self.start + i as f64 * self.beats_per_frame;
        let e = self.envelopes;
        let on = |r: Option<(u32, u32)>| r.and_then(|r| e.active(r, beat));
        let (vol_span, pan_span) = (on(self.vol), on(self.pan));
        if vol_span.is_none() && pan_span.is_none() {
            return self.inner.gains(i);
        }
        let (mut vol, mut pan) = self.inner.values(i);
        if let Some(s) = vol_span {
            vol = e.combine(s, beat, vol, VOLUME);
        }
        if let Some(s) = pan_span {
            pan = e.combine(s, beat, pan, PAN);
        }
        self.inner.gains_of(vol, pan)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_core::{AutomationPoint, Clip, ClipContent, ClipEnvelope, Track, TrackKind};

    /// (start, length, mode, points) per clip.
    type ClipSpec<'a> = (f64, f64, ClipEnvelopeMode, &'a [(f64, f32)]);

    fn project(clips: &[ClipSpec]) -> Project {
        let mut p = Project::default();
        p.tracks.push(Track {
            id: 1,
            name: "T".into(),
            kind: TrackKind::Instrument,
            color: String::new(),
            instrument: None,
            bus: Default::default(),
            mute: false,
            solo: false,
            armed: false,
            group: None,
            frozen: None,
            sends: Vec::new(),
            solo_safe: false,
            link: None,
            vca: None,
            icon: None,
            automation_mode: Default::default(),
        });
        for (i, &(start, length, mode, points)) in clips.iter().enumerate() {
            p.clips.push(Clip {
                id: 10 + i as Id,
                track: 1,
                name: String::new(),
                start,
                length,
                content: ClipContent::Midi { notes: Vec::new() },
                takes: Vec::new(),
                active_take: None,
                link: None,
                controllers: Vec::new(),
                envelopes: vec![ClipEnvelope {
                    target: AutomationTarget::TrackVolume { track: 1 },
                    points: points
                        .iter()
                        .map(|&(beat, value)| AutomationPoint {
                            beat,
                            value,
                            curve: 0.0,
                            shape: CurveShape::Linear,
                        })
                        .collect(),
                    mode,
                }],
            });
        }
        p
    }

    #[test]
    fn spans_play_inside_their_clip_and_later_clips_win() {
        use ClipEnvelopeMode::*;
        let p = project(&[
            (2.0, 4.0, Absolute, &[(0.0, 0.0), (4.0, -40.0)]),
            (4.0, 2.0, Modulate, &[(0.0, 99.0)]),
        ]);
        let e = ClipEnvelopes::plan(&p, |_| None);
        let r = e.volume[0];
        assert!(e.active(r, 1.9).is_none());
        let s = *e.active(r, 3.0).unwrap();
        assert_eq!(e.combine(&s, 3.0, 5.0, VOLUME), -10.0);
        // The second clip starts at 4: it cuts the first short and adds, kept in range.
        let s = *e.active(r, 4.5).unwrap();
        assert!(s.modulate);
        assert_eq!(e.combine(&s, 4.5, -6.0, VOLUME), 24.0);
        assert!(e.active(r, 6.0).is_none());
        assert!(e.reaches(r, 5.9, 7.0) && !e.reaches(r, 6.0, 7.0) && !e.reaches(r, 0.0, 2.0));
    }

    mod playback {
        use crate::{render, Renderer, Syncer};
        use studio_core::{
            Actor, AutomationPoint, AutomationTarget, ClipEnvelopeMode, Command, CurveShape, Id,
            NoteSpec, Session, Source, TrackKind,
        };

        fn run(s: &mut Session, cmd: Command) -> Vec<Id> {
            s.execute(&Actor::agent("test"), Source::Api, cmd)
                .unwrap()
                .created
        }

        fn points(v: &[(f64, f32)]) -> Vec<AutomationPoint> {
            v.iter()
                .map(|&(beat, value)| AutomationPoint {
                    beat,
                    value,
                    curve: 0.0,
                    shape: CurveShape::Linear,
                })
                .collect()
        }

        fn envelope(
            s: &mut Session,
            clip: Id,
            target: AutomationTarget,
            mode: ClipEnvelopeMode,
            v: &[(f64, f32)],
        ) {
            run(
                s,
                Command::SetClipEnvelope {
                    clip,
                    target,
                    points: points(v),
                    mode,
                },
            );
        }

        /// A synth.basic track with two 2-beat clips (beats 0..2 and 2..4), each one long note.
        fn two_clips() -> (Session, Id, Id, [Id; 2]) {
            let mut s = Session::new(Default::default());
            let t = run(
                &mut s,
                Command::AddTrack {
                    name: "A".into(),
                    kind: TrackKind::Instrument,
                    color: None,
                    index: None,
                },
            )[0];
            let d = run(
                &mut s,
                Command::SetInstrument {
                    track: t,
                    kind: "synth.basic".into(),
                    name: None,
                },
            )[0];
            let mut clips = [0; 2];
            for (i, c) in clips.iter_mut().enumerate() {
                *c = run(
                    &mut s,
                    Command::AddMidiClip {
                        track: t,
                        start: i as f64 * 2.0,
                        length: 2.0,
                        name: None,
                    },
                )[0];
                run(
                    &mut s,
                    Command::AddNotes {
                        clip: *c,
                        notes: vec![NoteSpec {
                            pitch: 57,
                            start: 0.0,
                            length: 2.0,
                            velocity: 1.0,
                        }],
                    },
                );
            }
            (s, t, d, clips)
        }

        fn peak(x: &[f32]) -> f32 {
            x.iter().fold(0.0, |m, v| m.max(v.abs()))
        }

        /// Peaks of the two clips (120 bpm: each clip is one second), away from their edges.
        fn halves(s: &Session) -> (f32, f32) {
            let out = render(s.project(), 48_000, 0.0, Some(2.0));
            (
                peak(&out.left[12_000..44_000]),
                peak(&out.left[60_000..92_000]),
            )
        }

        #[test]
        fn a_volume_envelope_fades_only_its_clip_and_moves_with_it() {
            let (mut s, t, _, [a, b]) = two_clips();
            let (ref_a, ref_b) = halves(&s);
            let before = s.project().clone();
            let volume = AutomationTarget::TrackVolume { track: t };
            envelope(
                &mut s,
                a,
                volume,
                ClipEnvelopeMode::Absolute,
                &[(0.0, -60.0)],
            );
            let (qa, lb) = halves(&s);
            assert!(qa < ref_a * 0.01, "clip a {ref_a} -> {qa}");
            assert!((lb - ref_b).abs() < 1e-6, "clip b {ref_b} -> {lb}");
            // Swap the clips: the quiet one is now second.
            run(
                &mut s,
                Command::MoveClip {
                    clip: a,
                    start: 2.0,
                    track: None,
                },
            );
            run(
                &mut s,
                Command::MoveClip {
                    clip: b,
                    start: 0.0,
                    track: None,
                },
            );
            let (first, second) = halves(&s);
            assert!(
                first > ref_a * 0.5 && second < ref_b * 0.01,
                "{first} {second}"
            );
            // Undo all the way: the render is as it was.
            for _ in 0..3 {
                s.undo(&Actor::agent("test"), Source::Api);
            }
            assert_eq!(s.project(), &before);
            assert_eq!(halves(&s), (ref_a, ref_b));
        }

        #[test]
        fn modulate_adds_to_the_lane_and_absolute_replaces_it() {
            let (mut s, t, _, [a, _]) = two_clips();
            let (reference, _) = halves(&s);
            let volume = AutomationTarget::TrackVolume { track: t };
            run(
                &mut s,
                Command::AddAutomationLane {
                    target: volume.clone(),
                    points: points(&[(0.0, -20.0)]),
                },
            );
            let (lane, _) = halves(&s);
            assert!((lane / reference - 0.1).abs() < 0.01, "{reference} {lane}");
            envelope(
                &mut s,
                a,
                volume.clone(),
                ClipEnvelopeMode::Modulate,
                &[(0.0, 20.0)],
            );
            let (sum, after) = halves(&s);
            assert!((sum / reference - 1.0).abs() < 0.01, "{reference} {sum}");
            assert!(
                (after / reference - 0.1).abs() < 0.01,
                "the lane plays on after it"
            );
            envelope(
                &mut s,
                a,
                volume,
                ClipEnvelopeMode::Absolute,
                &[(0.0, -6.0)],
            );
            let (abs, _) = halves(&s);
            assert!((abs / reference - 0.5).abs() < 0.01, "{reference} {abs}");
        }

        #[test]
        fn a_device_envelope_plays_in_its_clip_and_lets_go_after() {
            let (mut s, _, d, [a, _]) = two_clips();
            let (ref_a, ref_b) = halves(&s);
            let gain = AutomationTarget::DeviceParam {
                device: d,
                param: "gain".into(),
            };
            // Far below the param's range: held at its minimum while the clip plays.
            envelope(
                &mut s,
                a,
                gain.clone(),
                ClipEnvelopeMode::Modulate,
                &[(0.0, -100.0)],
            );
            let (qa, lb) = halves(&s);
            assert!(qa < ref_a * 0.05, "{ref_a} {qa}");
            assert!((lb / ref_b - 1.0).abs() < 0.01, "{ref_b} {lb}");

            // Live: removing the envelope while it plays gives the synth its own gain back.
            let mut sy = Syncer::new(48_000.0);
            let mut r = Renderer::new(48_000.0);
            drop(r.apply(sy.prepare(s.project())));
            let (mut l, mut rr) = ([0f32; 512], [0f32; 512]);
            let bpf = 2.0 / 48_000.0;
            let mut at = 0.0;
            let mut play = |r: &mut Renderer, blocks: usize| {
                let mut p = 0f32;
                for _ in 0..blocks {
                    l.fill(0.0);
                    rr.fill(0.0);
                    r.render_block(at, &mut l, &mut rr);
                    at += 512.0 * bpf;
                    p = p.max(peak(&l));
                }
                p
            };
            play(&mut r, 20);
            let quiet = play(&mut r, 20);
            run(
                &mut s,
                Command::RemoveClipEnvelope {
                    clip: a,
                    target: gain,
                },
            );
            drop(r.apply(sy.prepare(s.project())));
            play(&mut r, 20);
            let loud = play(&mut r, 20);
            assert!(loud > quiet * 20.0, "quiet {quiet} loud {loud}");
        }
    }
}
