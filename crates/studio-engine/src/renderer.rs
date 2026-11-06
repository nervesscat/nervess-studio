//! The block renderer and the sync that keeps it in step with the project.
//!
//! Work is split so the audio thread never allocates:
//! - [`Syncer::prepare`] runs on the control side. It diffs the project against what the renderer
//!   already holds, creates new device instances, and returns a [`Prepared`] update with
//!   everything pre-sized.
//! - [`Renderer::apply`] (audio thread) moves the devices it keeps into the prepared maps, applies
//!   parameter changes and swaps the project snapshot. What it lets go of comes back as
//!   [`Garbage`], to be dropped on the control side.
//! - [`Renderer::render_block`] renders from the current snapshot with preallocated buffers.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use studio_core::{ClipContent, Device, Id, Project, TrackKind};
use studio_device::{db_to_gain, DeviceInfo, Effect, Instrument};

/// The largest block [`Renderer::render_block`] renders in one call.
pub const BLOCK: usize = 256;

/// Note events one track can schedule within one block; more are dropped.
const MAX_EVENTS: usize = 1024;
/// Notes one track can hold at once; further note-ons are dropped until some end.
const MAX_SOUNDING: usize = 512;

/// Loads a hosted plugin for a `clap:` / `vst3:` kind. A failure is reported once (the host
/// remembers it and does not retry until a rescan) and leaves the slot silent.
fn hosted<T>(kind: &str, make: impl FnOnce(&str) -> Result<T, String>) -> Option<T> {
    if !studio_host::is_hosted_kind(kind) {
        return None;
    }
    let first = studio_host::load_error(kind).is_none();
    match make(kind) {
        Ok(d) => Some(d),
        Err(e) => {
            if first {
                eprintln!("{kind}: {e}");
            }
            None
        }
    }
}

/// A parameter value for a device the renderer already holds.
#[derive(Debug, Clone, Copy, PartialEq)]
struct ParamChange {
    device: Id,
    param: &'static str,
    value: f32,
}

/// What the control side knows a live device was last given.
struct Mirror {
    kind: String,
    info: &'static DeviceInfo,
    params: BTreeMap<String, f32>,
    data: BTreeMap<String, String>,
}

/// Per-track state that lives on the audio thread across blocks.
struct TrackState {
    id: Id,
    /// Notes sounding: (pitch, end in beats).
    sounding: Vec<(u8, f64)>,
    /// Peak of the last block, after fader and pan: (left, right).
    peak: (f32, f32),
}

impl TrackState {
    fn new(id: Id) -> Self {
        Self {
            id,
            sounding: Vec::with_capacity(MAX_SOUNDING),
            peak: (0.0, 0.0),
        }
    }
}

/// An update for the renderer, built off the audio thread by [`Syncer::prepare`].
pub struct Prepared {
    project: Arc<Project>,
    /// Fresh instances, with room for the kept ones.
    instruments: HashMap<Id, Box<dyn Instrument>>,
    effects: HashMap<Id, Box<dyn Effect>>,
    keep_instruments: Vec<Id>,
    keep_effects: Vec<Id>,
    params: Vec<ParamChange>,
    /// Set when the tempo changed: given to every kept effect.
    tempo: Option<f32>,
    tracks: Vec<TrackState>,
}

impl Prepared {
    pub fn project(&self) -> &Arc<Project> {
        &self.project
    }
}

/// What [`Renderer::apply`] let go of. Drop it off the audio thread.
#[allow(dead_code)]
pub struct Garbage {
    project: Arc<Project>,
    instruments: HashMap<Id, Box<dyn Instrument>>,
    effects: HashMap<Id, Box<dyn Effect>>,
    keep_instruments: Vec<Id>,
    keep_effects: Vec<Id>,
    params: Vec<ParamChange>,
    tracks: Vec<TrackState>,
}

/// The control side of the sync: remembers what the renderer holds, so each update only creates
/// what is new and only sends the parameters that changed.
pub struct Syncer {
    sample_rate: f32,
    instruments: HashMap<Id, Mirror>,
    effects: HashMap<Id, Mirror>,
    tempo: f64,
}

impl Syncer {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            instruments: HashMap::new(),
            effects: HashMap::new(),
            tempo: 0.0,
        }
    }

    /// Builds the update that brings a renderer (one that applied every earlier update from this
    /// syncer) in step with `project`. Allocates; call it off the audio thread.
    pub fn prepare(&mut self, project: &Project) -> Prepared {
        let tempo_changed = project.tempo_bpm != self.tempo;
        self.tempo = project.tempo_bpm;
        let bpm = project.tempo_bpm as f32;

        let mut inst_devices: Vec<&Device> = Vec::new();
        let mut fx_devices: Vec<&Device> = Vec::new();
        for t in &project.tracks {
            inst_devices.extend(&t.instrument);
            fx_devices.extend(&t.bus.effects);
        }
        fx_devices.extend(&project.master.effects);

        let mut p = Prepared {
            project: Arc::new(project.clone()),
            instruments: HashMap::with_capacity(inst_devices.len()),
            effects: HashMap::with_capacity(fx_devices.len()),
            keep_instruments: Vec::new(),
            keep_effects: Vec::new(),
            params: Vec::new(),
            tempo: tempo_changed.then_some(bpm),
            tracks: project
                .tracks
                .iter()
                .map(|t| TrackState::new(t.id))
                .collect(),
        };
        let sr = self.sample_rate;

        let mut mirror = HashMap::with_capacity(inst_devices.len());
        for d in inst_devices {
            // `set_data` may do I/O, so new data means a new instance, set up here.
            let kept = self
                .instruments
                .remove(&d.id)
                .filter(|m| m.kind == d.kind && m.data == d.data);
            let m = match kept {
                Some(m) => {
                    p.keep_instruments.push(d.id);
                    diff_params(d.id, m.info, &m.params, &d.params, &mut p.params);
                    m
                }
                None => {
                    let made = studio_synths::create(&d.kind, sr)
                        .or_else(|| hosted(&d.kind, |k| studio_host::create_instrument(k, sr)));
                    let Some(mut inner) = made else {
                        continue;
                    };
                    let info = inner.info();
                    set_all(info, &d.params, |k, v| inner.set_param(k, v));
                    for (k, v) in &d.data {
                        inner.set_data(k, v);
                    }
                    p.instruments.insert(d.id, inner);
                    Mirror {
                        kind: d.kind.clone(),
                        info,
                        params: BTreeMap::new(),
                        data: d.data.clone(),
                    }
                }
            };
            mirror.insert(
                d.id,
                Mirror {
                    params: d.params.clone(),
                    ..m
                },
            );
        }
        self.instruments = mirror;

        let mut mirror = HashMap::with_capacity(fx_devices.len());
        for d in fx_devices {
            let kept = self.effects.remove(&d.id).filter(|m| m.kind == d.kind);
            let m = match kept {
                Some(m) => {
                    p.keep_effects.push(d.id);
                    diff_params(d.id, m.info, &m.params, &d.params, &mut p.params);
                    m
                }
                None => {
                    let made = studio_fx::create(&d.kind, sr)
                        .or_else(|| hosted(&d.kind, |k| studio_host::create_effect(k, sr)));
                    let Some(mut inner) = made else {
                        continue;
                    };
                    let info = inner.info();
                    set_all(info, &d.params, |k, v| inner.set_param(k, v));
                    inner.set_tempo(bpm);
                    p.effects.insert(d.id, inner);
                    Mirror {
                        kind: d.kind.clone(),
                        info,
                        params: BTreeMap::new(),
                        data: BTreeMap::new(),
                    }
                }
            };
            mirror.insert(
                d.id,
                Mirror {
                    params: d.params.clone(),
                    ..m
                },
            );
        }
        self.effects = mirror;
        p
    }
}

/// Parameter changes from `old` to `new`; ones that disappeared go back to their default.
fn diff_params(
    device: Id,
    info: &'static DeviceInfo,
    old: &BTreeMap<String, f32>,
    new: &BTreeMap<String, f32>,
    out: &mut Vec<ParamChange>,
) {
    for p in info.params {
        let (was, now) = (old.get(p.id), new.get(p.id));
        if was != now {
            out.push(ParamChange {
                device,
                param: p.id,
                value: now.copied().unwrap_or(p.default),
            });
        }
    }
}

/// Sets every parameter the project gives a fresh device (the rest keep their defaults).
fn set_all(info: &DeviceInfo, params: &BTreeMap<String, f32>, mut set: impl FnMut(&str, f32)) {
    for p in info.params {
        if let Some(v) = params.get(p.id) {
            set(p.id, *v);
        }
    }
}

#[derive(Clone, Copy)]
struct Event {
    at: usize,
    on: bool,
    pitch: u8,
    velocity: f32,
}

/// Renders a project snapshot block by block. Lives on the audio thread (or drives an offline
/// render); updated only through [`Renderer::apply`].
pub struct Renderer {
    sample_rate: f32,
    project: Arc<Project>,
    instruments: HashMap<Id, Box<dyn Instrument>>,
    effects: HashMap<Id, Box<dyn Effect>>,
    tracks: Vec<TrackState>,
    events: Vec<Event>,
    scratch: [Vec<f32>; 2],
    master_peak: (f32, f32),
}

impl Renderer {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            project: Arc::new(Project::default()),
            instruments: HashMap::new(),
            effects: HashMap::new(),
            tracks: Vec::new(),
            events: Vec::with_capacity(MAX_EVENTS),
            scratch: std::array::from_fn(|_| vec![0.0; BLOCK]),
            master_peak: (0.0, 0.0),
        }
    }

    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }

    /// The project snapshot being rendered.
    pub fn project(&self) -> &Project {
        &self.project
    }

    /// Takes an update from [`Syncer::prepare`]. Does not allocate or free: everything let go of
    /// is returned.
    pub fn apply(&mut self, mut p: Prepared) -> Garbage {
        for id in &p.keep_instruments {
            if let Some(d) = self.instruments.remove(id) {
                p.instruments.insert(*id, d);
            }
        }
        for id in &p.keep_effects {
            if let Some(mut d) = self.effects.remove(id) {
                if let Some(bpm) = p.tempo {
                    d.set_tempo(bpm);
                }
                p.effects.insert(*id, d);
            }
        }
        for c in &p.params {
            if let Some(d) = p.instruments.get_mut(&c.device) {
                d.set_param(c.param, c.value);
            } else if let Some(d) = p.effects.get_mut(&c.device) {
                d.set_param(c.param, c.value);
            }
        }
        // Tracks that stay keep their sounding notes.
        for new in &mut p.tracks {
            if let Some(old) = self.tracks.iter_mut().find(|o| o.id == new.id) {
                std::mem::swap(&mut new.sounding, &mut old.sounding);
                new.peak = old.peak;
            }
        }
        Garbage {
            project: std::mem::replace(&mut self.project, p.project),
            instruments: std::mem::replace(&mut self.instruments, p.instruments),
            effects: std::mem::replace(&mut self.effects, p.effects),
            keep_instruments: p.keep_instruments,
            keep_effects: p.keep_effects,
            params: p.params,
            tracks: std::mem::replace(&mut self.tracks, p.tracks),
        }
    }

    /// Stops all notes and clears effect tails (on stop or seek).
    pub fn panic(&mut self) {
        for i in self.instruments.values_mut() {
            i.all_notes_off();
        }
        for e in self.effects.values_mut() {
            e.reset();
        }
        for t in &mut self.tracks {
            t.sounding.clear();
        }
    }

    /// Peak of the last block per track (after fader and pan), in project order.
    pub fn track_peaks(&self) -> impl Iterator<Item = (Id, f32, f32)> + '_ {
        self.tracks.iter().map(|t| (t.id, t.peak.0, t.peak.1))
    }

    /// Peak of the last block on the master output.
    pub fn master_peak(&self) -> (f32, f32) {
        self.master_peak
    }

    /// Renders `left.len()` frames (at most [`BLOCK`]) starting at `start_beats`, adding the mix
    /// into `left`/`right`. Does not allocate.
    pub fn render_block(&mut self, start_beats: f64, left: &mut [f32], right: &mut [f32]) {
        let project = Arc::clone(&self.project);
        let frames = left.len().min(right.len()).min(BLOCK);
        if frames == 0 {
            return;
        }
        let beats_per_frame = project.tempo_bpm / 60.0 / self.sample_rate as f64;
        let end_beats = start_beats + frames as f64 * beats_per_frame;
        let any_solo = project.tracks.iter().any(|t| t.solo);

        for (track, state) in project.tracks.iter().zip(self.tracks.iter_mut()) {
            let audible = !track.mute && (!any_solo || track.solo);
            let [tl, tr] = &mut self.scratch;
            tl[..frames].fill(0.0);
            tr[..frames].fill(0.0);

            if track.kind == TrackKind::Instrument {
                if let Some(inst) = track
                    .instrument
                    .as_ref()
                    .and_then(|d| self.instruments.get_mut(&d.id))
                {
                    // Note events inside this block, rendered in sub-blocks so timing is exact.
                    let events = &mut self.events;
                    events.clear();
                    let sounding = &mut state.sounding;
                    for clip in project.clips.iter().filter(|c| c.track == track.id) {
                        let ClipContent::Midi { notes } = &clip.content else {
                            continue;
                        };
                        if clip.start >= end_beats || clip.start + clip.length < start_beats {
                            continue;
                        }
                        for n in notes {
                            let on = clip.start + n.start;
                            if n.start >= clip.length || on < start_beats || on >= end_beats {
                                continue;
                            }
                            if events.len() >= MAX_EVENTS - 1 || sounding.len() >= MAX_SOUNDING {
                                continue;
                            }
                            let off = clip.start + (n.start + n.length).min(clip.length);
                            let at = ((on - start_beats) / beats_per_frame) as usize;
                            events.push(Event {
                                at: at.min(frames - 1),
                                on: true,
                                pitch: n.pitch,
                                velocity: n.velocity,
                            });
                            sounding.push((n.pitch, off));
                        }
                    }
                    sounding.retain(|&(pitch, off)| {
                        if off < end_beats && events.len() < MAX_EVENTS {
                            let at = ((off - start_beats).max(0.0) / beats_per_frame) as usize;
                            events.push(Event {
                                at: at.min(frames - 1),
                                on: false,
                                pitch,
                                velocity: 0.0,
                            });
                            false
                        } else {
                            true
                        }
                    });
                    // Offs before ons at the same frame, so retriggers work.
                    events.sort_unstable_by_key(|e| (e.at, e.on));
                    let mut pos = 0;
                    for e in events.iter() {
                        if e.at > pos {
                            inst.render(&mut tl[pos..e.at], &mut tr[pos..e.at]);
                            pos = e.at;
                        }
                        if e.on {
                            inst.note_on(e.pitch, e.velocity);
                        } else {
                            inst.note_off(e.pitch);
                        }
                    }
                    inst.render(&mut tl[pos..frames], &mut tr[pos..frames]);
                }
            }
            // Audio clips: rendered by the sample player (not yet implemented).

            for d in &track.bus.effects {
                if d.bypass {
                    continue;
                }
                if let Some(fx) = self.effects.get_mut(&d.id) {
                    fx.process(&mut tl[..frames], &mut tr[..frames]);
                }
            }
            if audible {
                let (gl, gr) = pan_gains(track.bus.pan, db_to_gain(track.bus.volume_db));
                let (mut pl, mut pr) = (0f32, 0f32);
                for i in 0..frames {
                    let (l, r) = (tl[i] * gl, tr[i] * gr);
                    left[i] += l;
                    right[i] += r;
                    pl = pl.max(l.abs());
                    pr = pr.max(r.abs());
                }
                state.peak = (pl, pr);
            } else {
                state.peak = (0.0, 0.0);
            }
        }

        for d in &project.master.effects {
            if d.bypass {
                continue;
            }
            if let Some(fx) = self.effects.get_mut(&d.id) {
                fx.process(&mut left[..frames], &mut right[..frames]);
            }
        }
        let g = db_to_gain(project.master.volume_db);
        let (mut pl, mut pr) = (0f32, 0f32);
        for i in 0..frames {
            left[i] *= g;
            right[i] *= g;
            pl = pl.max(left[i].abs());
            pr = pr.max(right[i].abs());
        }
        self.master_peak = (pl, pr);
    }
}

/// Constant-power pan.
pub(crate) fn pan_gains(pan: f32, gain: f32) -> (f32, f32) {
    let a = (pan.clamp(-1.0, 1.0) + 1.0) * std::f32::consts::FRAC_PI_4;
    (
        a.cos() * gain * std::f32::consts::SQRT_2,
        a.sin() * gain * std::f32::consts::SQRT_2,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_core::{Actor, Command, NoteSpec, Session, Source};

    fn run(s: &mut Session, cmd: Command) -> Vec<Id> {
        s.execute(&Actor::agent("test"), Source::Api, cmd)
            .unwrap()
            .created
    }

    /// A track with synth.basic and one long note from beat 0.
    fn held_note() -> (Session, Id, Id) {
        let mut s = Session::new(Project::default());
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
        let c = run(
            &mut s,
            Command::AddMidiClip {
                track: t,
                start: 0.0,
                length: 16.0,
                name: None,
            },
        )[0];
        run(
            &mut s,
            Command::AddNotes {
                clip: c,
                notes: vec![NoteSpec {
                    pitch: 57,
                    start: 0.0,
                    length: 16.0,
                    velocity: 1.0,
                }],
            },
        );
        (s, t, d)
    }

    fn block(r: &mut Renderer, beats: f64) -> f32 {
        let (mut l, mut rr) = ([0f32; BLOCK], [0f32; BLOCK]);
        r.render_block(beats, &mut l, &mut rr);
        l.iter().fold(0f32, |m, x| m.max(x.abs()))
    }

    #[test]
    fn sync_keeps_device_state_and_sends_only_changes() {
        let (mut s, t, d) = held_note();
        let mut sy = Syncer::new(48_000.0);
        let mut r = Renderer::new(48_000.0);
        drop(r.apply(sy.prepare(s.project())));
        let bpf = 120.0 / 60.0 / 48_000.0;
        for i in 0..40 {
            block(&mut r, i as f64 * BLOCK as f64 * bpf);
        }
        let before = block(&mut r, 40.0 * BLOCK as f64 * bpf);
        assert!(before > 0.01);

        run(
            &mut s,
            Command::SetParam {
                device: d,
                param: "gain".into(),
                value: -6.0,
            },
        );
        let p = sy.prepare(s.project());
        assert!(p.instruments.is_empty(), "kept, not re-created");
        assert_eq!(p.keep_instruments, vec![d]);
        assert_eq!(
            p.params,
            vec![ParamChange {
                device: d,
                param: "gain",
                value: -6.0
            }]
        );
        assert_eq!(p.tempo, None);
        drop(r.apply(p));
        // The held note keeps sounding (a fresh instance would be silent), now louder.
        let after = block(&mut r, 41.0 * BLOCK as f64 * bpf);
        assert!(after > before * 1.5, "{before} -> {after}");
        assert_eq!(r.track_peaks().next().unwrap().0, t);
        assert!(r.master_peak().0 > 0.01);
    }

    #[test]
    fn new_device_data_means_a_fresh_instance() {
        let (mut s, _, d) = held_note();
        let mut sy = Syncer::new(48_000.0);
        let mut r = Renderer::new(48_000.0);
        drop(r.apply(sy.prepare(s.project())));
        run(
            &mut s,
            Command::SetDeviceData {
                device: d,
                key: "sample".into(),
                value: "kick.wav".into(),
            },
        );
        let p = sy.prepare(s.project());
        assert_eq!(p.instruments.len(), 1);
        assert!(p.keep_instruments.is_empty());
        assert_eq!(r.apply(p).instruments.len(), 1);
        let p = sy.prepare(s.project());
        assert_eq!(p.keep_instruments, vec![d], "unchanged data: kept");
    }

    #[test]
    fn tempo_change_reaches_kept_effects() {
        let (mut s, t, _) = held_note();
        run(
            &mut s,
            Command::AddEffect {
                track: Some(t),
                kind: "fx.bitcrush".into(),
                index: None,
                name: None,
            },
        );
        let mut sy = Syncer::new(48_000.0);
        let p = sy.prepare(s.project());
        assert_eq!(p.effects.len(), 1);
        assert_eq!(p.tempo, Some(120.0));
        let mut r = Renderer::new(48_000.0);
        drop(r.apply(p));
        run(&mut s, Command::SetTempo { bpm: 140.0 });
        let p = sy.prepare(s.project());
        assert!(p.effects.is_empty());
        assert_eq!(p.keep_effects.len(), 1);
        assert_eq!(p.tempo, Some(140.0));
        drop(r.apply(p));
        assert_eq!(r.effects.len(), 1);
    }

    #[test]
    fn removing_a_track_releases_its_devices() {
        let (mut s, t, _) = held_note();
        let mut sy = Syncer::new(48_000.0);
        let mut r = Renderer::new(48_000.0);
        drop(r.apply(sy.prepare(s.project())));
        run(&mut s, Command::RemoveTrack { track: t });
        let g = r.apply(sy.prepare(s.project()));
        assert_eq!(g.instruments.len(), 1);
        assert!(r.instruments.is_empty());
        assert_eq!(block(&mut r, 0.0), 0.0);
    }
}
