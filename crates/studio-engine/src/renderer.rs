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

use crate::automation::{Automation, AUTOMATION_STEP};
use crate::clip_envelopes::ClipEnvelopes;
use crate::pdc::{DelayLine, MAX_COMPENSATION};
use crate::pool::{Pool, Tasks, MAX_TASKS};
use crate::samples::{AudioClipPlan, FrozenPlan, SampleCache};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ptr::NonNull;
use std::sync::Arc;
use std::time::Instant;
use studio_core::{ClipContent, Controller, Device, Id, Project, TrackKind};
use studio_device::{db_to_gain, DeviceInfo, Effect, Instrument, ParamInfo};

/// The largest block [`Renderer::render_block`] renders in one call.
pub const BLOCK: usize = 256;

/// Note events one track can schedule within one block; more are dropped.
const MAX_EVENTS: usize = 1024;
/// Notes one track can hold at once; further note-ons are dropped until some end.
const MAX_SOUNDING: usize = 512;
/// Seconds of silence, with nothing to play, after which a track sleeps: its devices are
/// skipped until a note, a live note or a project update. Longer than any gap between the
/// echoes of a built-in delay (at most 6 s), so tails are never cut.
const SLEEP_AFTER_SECONDS: f32 = 10.0;
/// What counts as silence: -200 dBFS, far below any converter's noise floor. Not exact zero,
/// because a decaying feedback path can settle into a limit cycle at the smallest normal floats
/// and never reach it.
const SILENCE: f32 = 1e-10;

/// Whether a stereo block is silent (see [`SILENCE`]).
fn silent(left: &[f32], right: &[f32]) -> bool {
    left.iter().all(|x| x.abs() <= SILENCE) && right.iter().all(|x| x.abs() <= SILENCE)
}
/// Seconds the CPU meters average over (see [`CpuMeter`]).
const CPU_SECONDS: f32 = 0.3;

/// Turns a device's render time in one block into its smoothed share of that block's
/// real-time budget (1.0 = the whole deadline): the per-device and per-track CPU meters.
#[derive(Clone, Copy)]
struct CpuMeter {
    /// Smoothing step for this block (one-pole, [`CPU_SECONDS`]).
    k: f32,
    /// The budget's reciprocal, per nanosecond.
    per_ns: f32,
}

impl CpuMeter {
    fn new(frames: usize, sample_rate: f64) -> Self {
        let budget_ns = frames as f64 / sample_rate.max(1.0) * 1e9;
        Self {
            k: (frames as f32 / (sample_rate as f32 * CPU_SECONDS)).min(1.0),
            per_ns: (1.0 / budget_ns.max(1.0)) as f32,
        }
    }

    fn add(&self, slot: &mut f32, ns: f32) {
        *slot += self.k * (ns * self.per_ns - *slot);
    }
}

/// Nanoseconds since `t`, which moves on to now: one clock read per measured device.
fn lap(t: &mut Instant) -> f32 {
    let now = Instant::now();
    let ns = now.duration_since(*t).as_nanos() as f32;
    *t = now;
    ns
}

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
/// The live voice cap of one instrument (see [`Renderer::set_live`]). A device that steals its own
/// voices keeps them (`native`); for any other the renderer releases the oldest held note when a
/// new one would exceed `limit`. Fixed size: nothing here allocates.
#[derive(Clone, Copy)]
struct LiveVoices {
    /// The most notes held at once; `None` is uncapped.
    limit: Option<usize>,
    /// The device steals its own voices, so the renderer does not.
    native: bool,
    /// Per pitch, the clock stamp of its note-on (0: not held).
    held: [u32; 128],
    clock: u32,
}

impl Default for LiveVoices {
    fn default() -> Self {
        Self {
            limit: None,
            native: false,
            held: [0; 128],
            clock: 0,
        }
    }
}

/// Plays a note on `inst`, releasing the oldest held note first when the live cap is reached.
fn voice_note_on(inst: &mut dyn Instrument, v: &mut LiveVoices, pitch: u8, velocity: f32) {
    let pitch = pitch.min(127);
    // Every note is stamped, also while uncapped: a cap set while notes already sound must
    // count them, or the instrument plays past it until they are released.
    if let Some(limit) = v.limit.filter(|_| !v.native) {
        if v.held[pitch as usize] == 0 {
            // Release the oldest held notes until this one fits: a cap lowered while notes
            // are held can leave more than one over it.
            while v.held.iter().filter(|&&stamp| stamp != 0).count() >= limit {
                let oldest = (0..128)
                    .filter(|&p| v.held[p] != 0)
                    .min_by_key(|&p| v.held[p]);
                let Some(p) = oldest else { break };
                v.held[p] = 0;
                inst.note_off(p as u8);
            }
        }
    }
    v.clock = v.clock.wrapping_add(1).max(1);
    v.held[pitch as usize] = v.clock;
    inst.note_on(pitch, velocity);
}

/// Releases a note on `inst` (see [`voice_note_on`]).
fn voice_note_off(inst: &mut dyn Instrument, v: &mut LiveVoices, pitch: u8) {
    let pitch = pitch.min(127);
    v.held[pitch as usize] = 0;
    inst.note_off(pitch);
}

struct TrackState {
    id: Id,
    /// The live voice cap (see [`LiveVoices`]).
    voices: LiveVoices,
    /// Notes sounding: (pitch, end in beats).
    sounding: Vec<(u8, f64)>,
    /// The next block played starts the notes already under way at its start (note chasing):
    /// set when the track appears and whenever notes are released (stop, seek, loop wrap), so
    /// playing from the middle of a held chord sounds the chord.
    chase: bool,
    /// Level of the last block, after fader and pan.
    level: Level,
    /// The track's audio clips with their samples.
    audio: Vec<AudioClipPlan>,
    /// Set while the track is frozen (and its audio loaded): played instead of its devices.
    frozen: Option<FrozenPlan>,
    /// This track's MIDI clips in the snapshot, by start. Built off the audio thread, so each
    /// block finds the clips and notes it plays by binary search instead of scanning them all.
    clips: Vec<ClipIndex>,
    /// The longest of those clips, which bounds how far back a still-playing clip can start.
    max_clip_len: f64,
    /// Delays the track's output (after its fader) to line it up with everything else that
    /// reaches the same group or the master. Allocated by the syncer when the track first
    /// appears; kept across snapshots.
    compensation: DelayLine,
    /// For an instrument or audio track whose effects listen to a sidechain: delays its own
    /// signal before its effects when a key arrives later than the track would (so the key and
    /// the signal it keys line up). Allocated by the syncer; kept across snapshots.
    input_line: DelayLine,
    /// One delay line per send, lining what the send taps up with everything else reaching
    /// that return. Allocated by the syncer per (track, return); kept across snapshots.
    send_lines: Vec<DelayLine>,
    /// For a return track: its input buffer in [`Renderer::returns`].
    return_slot: Option<usize>,
    /// For a group track: the buffer in [`Renderer::returns`] that sends to it are summed
    /// into (added to what its own tracks play).
    send_slot: Option<usize>,
    /// This track's sends, resolved to return buffers.
    sends: Vec<SendRoute>,
    /// Index of the group track this one's output goes to (`None`: the master).
    parent: Option<usize>,
    /// Heard at all: not muted (itself or by a group it sits in) and not silenced by a solo.
    audible: bool,
    /// The fader and pan gains (left, right) last applied. The next block glides on from them
    /// ([`GAIN_GLIDE_SECONDS`]), so a fader or pan move made while playing does not step.
    /// `None` until the track first plays: it starts at its fader.
    gain: Option<(f32, f32)>,
    /// How much of the track the mix hears, 0..1: fades to 0 over [`MUTE_FADE_SECONDS`] when
    /// it is muted or a solo elsewhere silences it, and back, so neither clicks.
    heard: f32,
    /// The last frame of the track's own output (after its chain), and the offset still being
    /// added to bridge a step: when its instrument or the effects it runs through change while
    /// playing, the new chain's output starts where the old one left off and the offset
    /// decays over [`DECLICK_SECONDS`].
    last: [f32; 2],
    offset: [f32; 2],
    /// The chain changed in the last update: bridge the step at the next block's start.
    declick: bool,
    /// Feeds its sends: not muted and not silenced by a source solo, with sends to feed.
    sending: bool,
    /// Can change what comes out: audible, sending, a return, or keying a sidechain. A
    /// renderer told to [`Renderer::skip_unheard`] leaves the other tracks out.
    needed: bool,
    /// A group's input: the sum of its tracks for this block. Empty for other tracks.
    input: [Vec<f32>; 2],
    /// What rendering this track has been costing (ns per block, smoothed), measured when
    /// tracks render in parallel: the most expensive go first, so no thread is left with a
    /// heavy track at the end of the block.
    cost: f32,
    /// CPU meters (see [`CpuMeter`]): the instrument's share of the block budget (with its
    /// note handling), each effect's by its place in `bus.effects` (bypassed ones stay 0), and
    /// the whole track's (instrument, clips, effects; a group's or return's own chain).
    /// Sized off the audio thread.
    inst_cpu: f32,
    fx_cpu: Vec<f32>,
    cpu: f32,
    /// Whether the track may sleep (see [`SLEEP_AFTER_SECONDS`]): only built-in devices, whose
    /// silence in means silence out, and no audio clips.
    can_sleep: bool,
    /// Frames its output has been silent (see [`SILENCE`]) with no notes to play or sounding.
    quiet_frames: u32,
    /// This track's own output for the block (instrument, clips, chain, compensation), before
    /// fader and pan, so leaf tracks can render in parallel and be mixed afterwards.
    buf: [Vec<f32>; 2],
    events: Vec<Event>,
    /// The controllers this track's clips have lanes for, with the value last sent to the
    /// instrument (NaN: nothing yet). Room is reserved so a snapshot can keep the ones it lost.
    controls: Vec<(Controller, f32)>,
    lane: Lane,
    /// Depends on no other track this block (an instrument or audio track whose chain listens to
    /// no sidechain): its instrument, clips and effects render into `buf` before the ordered
    /// pass, on a worker when there are any.
    early: bool,
}

/// A send resolved off the audio thread: which return buffer it feeds, at what linear gain.
/// The live devices one track renders through, in chain order (bypassed effects left out).
/// Pointers into the renderer's boxed devices, set by [`Renderer::apply`]: a track's devices
/// belong to it alone, so whichever thread renders the track has them to itself.
struct Lane {
    instrument: Option<NonNull<dyn Instrument>>,
    /// With each effect's place in the track's `bus.effects` (its CPU meter slot).
    effects: Vec<(NonNull<dyn Effect>, usize)>,
}

// SAFETY: the pointees are `Send` devices owned by the renderer, used by one thread at a time.
unsafe impl Send for Lane {}

#[derive(Debug, Clone, Copy, PartialEq)]
struct SendRoute {
    slot: usize,
    /// The return track it feeds: its index in the project and its id.
    target: usize,
    target_id: Id,
    gain: f32,
    pre_fader: bool,
}

/// One MIDI clip of a track: where it is in `Project::clips` and its notes ordered by start.
struct ClipIndex {
    clip: usize,
    start: f64,
    notes: Vec<u32>,
}

/// Level of one block of stereo audio, linear (1.0 = 0 dBFS).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Level {
    pub peak: [f32; 2],
    pub rms: [f32; 2],
}

impl Level {
    /// The level of a block whose first `done` frames measured `self` and next `frames`
    /// measured `next` (`done` 0: just `next`).
    fn then(self, next: Level, done: usize, frames: usize) -> Level {
        if done == 0 {
            return next;
        }
        let (a, b) = (done as f32, frames as f32);
        let rms = |x: f32, y: f32| ((x * x * a + y * y * b) / (a + b)).sqrt();
        Level {
            peak: [
                self.peak[0].max(next.peak[0]),
                self.peak[1].max(next.peak[1]),
            ],
            rms: [rms(self.rms[0], next.rms[0]), rms(self.rms[1], next.rms[1])],
        }
    }

    fn measure(left: &[f32], right: &[f32]) -> Self {
        let n = left.len().max(1) as f32;
        let (mut pl, mut pr, mut sl, mut sr) = (0f32, 0f32, 0f32, 0f32);
        for (l, r) in left.iter().zip(right) {
            pl = pl.max(l.abs());
            pr = pr.max(r.abs());
            sl += l * l;
            sr += r * r;
        }
        Self {
            peak: [pl, pr],
            rms: [(sl / n).sqrt(), (sr / n).sqrt()],
        }
    }
}

impl TrackState {
    fn new(id: Id) -> Self {
        Self {
            id,
            voices: LiveVoices::default(),
            sounding: Vec::with_capacity(MAX_SOUNDING),
            chase: true,
            level: Level::default(),
            clips: Vec::new(),
            max_clip_len: 0.0,
            compensation: DelayLine::default(),
            input_line: DelayLine::default(),
            send_lines: Vec::new(),
            return_slot: None,
            send_slot: None,
            sends: Vec::new(),
            audio: Vec::new(),
            parent: None,
            audible: true,
            gain: None,
            heard: 1.0,
            last: [0.0; 2],
            offset: [0.0; 2],
            declick: false,
            sending: false,
            needed: true,
            input: [Vec::new(), Vec::new()],
            frozen: None,
            cost: 0.0,
            inst_cpu: 0.0,
            fx_cpu: Vec::new(),
            cpu: 0.0,
            can_sleep: false,
            quiet_frames: 0,
            buf: std::array::from_fn(|_| vec![0.0; BLOCK]),
            events: Vec::with_capacity(MAX_EVENTS),
            controls: Vec::new(),
            lane: Lane {
                instrument: None,
                effects: Vec::new(),
            },
            early: false,
        }
    }

    /// Silent long enough that its devices can be skipped while it has nothing to play.
    fn asleep(&self, sleep_after: u32) -> bool {
        self.can_sleep && self.quiet_frames >= sleep_after
    }

    /// A block in which the track's devices did not run: their CPU meters fall.
    fn devices_idle(&mut self, meter: CpuMeter) {
        meter.add(&mut self.inst_cpu, 0.0);
        for c in &mut self.fx_cpu {
            meter.add(c, 0.0);
        }
    }

    /// One state per track of `project`, with its note index.
    fn for_project(project: &Project) -> Vec<Self> {
        let mut tracks: Vec<Self> = project
            .tracks
            .iter()
            .map(|t| {
                let mut s = Self::new(t.id);
                s.lane.effects.reserve_exact(t.bus.effects.len());
                s.fx_cpu = vec![0.0; t.bus.effects.len()];
                // Hosted plugins may make sound on their own (an internal sequencer, a drone).
                // Returns may sleep too, when the renderer's returns-sleep knob is on (see
                // `Renderer::set_returns_sleep`); they are never early, so instrument rules do
                // not reach them.
                s.can_sleep = matches!(t.kind, TrackKind::Instrument | TrackKind::Return)
                    && t.instrument
                        .iter()
                        .chain(&t.bus.effects)
                        .all(|d| !studio_host::is_hosted_kind(&d.kind));
                s
            })
            .collect();
        let slot: HashMap<Id, usize> = project
            .tracks
            .iter()
            .enumerate()
            .map(|(i, t)| (t.id, i))
            .collect();
        for (i, clip) in project.clips.iter().enumerate() {
            let Some(&t) = slot.get(&clip.track) else {
                continue;
            };
            let ClipContent::Midi { notes } = &clip.content else {
                // Audio plays without note events: never put such a track to sleep.
                tracks[t].can_sleep = false;
                continue;
            };
            let mut order: Vec<u32> = (0..notes.len() as u32).collect();
            order.sort_by(|&a, &b| notes[a as usize].start.total_cmp(&notes[b as usize].start));
            let t = &mut tracks[t];
            for l in &clip.controllers {
                if !t.controls.iter().any(|(c, _)| *c == l.controller) {
                    t.controls.push((l.controller, f32::NAN));
                }
            }
            t.max_clip_len = t.max_clip_len.max(clip.length);
            t.clips.push(ClipIndex {
                clip: i,
                start: clip.start,
                notes: order,
            });
        }
        for t in &mut tracks {
            t.clips.sort_by(|a, b| a.start.total_cmp(&b.start));
            t.controls.reserve(MAX_CONTROLS_KEPT);
        }
        // Send buffers, in project order: each return track's input and each group's send
        // buffer (`Renderer::returns`). Sends resolve to them by target.
        let mut return_slots = HashMap::new();
        for (t, state) in project.tracks.iter().zip(&mut tracks) {
            match t.kind {
                TrackKind::Return => {
                    state.return_slot = Some(return_slots.len());
                    return_slots.insert(t.id, return_slots.len());
                }
                TrackKind::Group => {
                    state.send_slot = Some(return_slots.len());
                    return_slots.insert(t.id, return_slots.len());
                }
                _ => {}
            }
        }
        for (t, state) in project.tracks.iter().zip(&mut tracks) {
            if t.kind == TrackKind::Return {
                continue;
            }
            state.sends = t
                .sends
                .iter()
                .filter_map(|s| {
                    Some(SendRoute {
                        slot: *return_slots.get(&s.target)?,
                        target: *slot.get(&s.target)?,
                        target_id: s.target,
                        gain: db_to_gain(s.level_db),
                        pre_fader: s.pre_fader,
                    })
                })
                .collect();
            state.send_lines = state.sends.iter().map(|_| DelayLine::default()).collect();
        }
        tracks
    }
}

/// Track states for a project, with group routing and audibility worked out, and the order to
/// render the sources in: every track before the group it sits in. Returns are not sources
/// and never sit in a group.
///
/// Mute: a track is silent if it or a group it sits in is muted. Solo: soloing a group plays
/// everything in it, soloing a track keeps its groups open. A source solo silences the other
/// sources (returns stay: they are solo-safe); a return solo keeps every source sending, so
/// its wet signal is heard alone.
fn track_states(project: &Project) -> (Vec<TrackState>, Vec<usize>) {
    let tracks = &project.tracks;
    let index = |id: Id| tracks.iter().position(|t| t.id == id);
    let ancestors: Vec<Vec<usize>> = tracks
        .iter()
        .map(|t| {
            if t.kind == TrackKind::Return {
                return Vec::new();
            }
            project
                .ancestors(t.id)
                .into_iter()
                .filter_map(index)
                .take_while(|&i| tracks[i].kind == TrackKind::Group)
                .collect()
        })
        .collect();
    // A solo-safe track is heard through any solo, as if soloed, without starting one.
    let kept = |t: &studio_core::Track| t.solo || t.solo_safe;
    let soloed: Vec<bool> = (0..tracks.len())
        .map(|i| {
            kept(&tracks[i])
                || ancestors[i].iter().any(|&a| kept(&tracks[a]))
                || (0..tracks.len()).any(|j| kept(&tracks[j]) && ancestors[j].contains(&i))
        })
        .collect();
    let solo_source = tracks.iter().any(|t| t.solo && t.kind != TrackKind::Return);
    let solo_return = tracks.iter().any(|t| t.solo && t.kind == TrackKind::Return);
    let states = tracks
        .iter()
        .zip(TrackState::for_project(project))
        .enumerate()
        .map(|(i, (t, mut st))| {
            if t.kind == TrackKind::Return {
                return st;
            }
            let muted = t.mute
                || project.vca_gain(t).1
                || ancestors[i]
                    .iter()
                    .any(|&a| tracks[a].mute || project.vca_gain(&tracks[a]).1);
            st.parent = ancestors[i].first().copied();
            st.audible = !muted && (!(solo_source || solo_return) || soloed[i]);
            // Where a new track starts; a track that stays keeps fading from where it was.
            st.heard = if st.audible { 1.0 } else { 0.0 };
            st.sending = !muted && (!solo_source || soloed[i]) && !st.sends.is_empty();
            if t.kind == TrackKind::Group {
                st.input = std::array::from_fn(|_| vec![0.0; BLOCK]);
            }
            st
        })
        .collect();
    let mut order: Vec<usize> = (0..tracks.len())
        .filter(|&i| tracks[i].kind != TrackKind::Return)
        .collect();
    order.sort_by_key(|&i| std::cmp::Reverse(ancestors[i].len()));
    (states, order)
}

/// Sidechain routing and the render order it needs, resolved off the audio thread.
#[derive(Default)]
struct Sidechains {
    /// Track indices in render order: each track after the tracks it listens to (its sidechain
    /// sources, for a return the tracks sending to it, for a group its tracks), project order
    /// otherwise.
    order: Vec<usize>,
    /// Key buffer of each track that keys an effect, by track id.
    slots: HashMap<Id, usize>,
    /// One stereo key buffer per source, [`BLOCK`] long: the source's post-effects, pre-fader
    /// signal of this block. Cleared every block, so a key from a track rendered later (a
    /// sidechain loop) is silence.
    keys: Vec<[Vec<f32>; 2]>,
    /// Every effect that listens to a sidechain, by device id: its index in the vectors below.
    consumers: HashMap<Id, usize>,
    /// Per consumer: its device id, the track index of its key source, and the node its chain
    /// belongs to (a track index, or [`MASTER`]).
    consumer_ids: Vec<Id>,
    consumer_src: Vec<usize>,
    consumer_node: Vec<usize>,
    /// Per consumer: a delay line lining the key up with the signal it keys (allocated by the
    /// syncer, kept across snapshots), the latency of its chain before it (this block) and the
    /// delay its key gets (this block).
    lines: Vec<DelayLine>,
    pre: Vec<usize>,
    delays: Vec<usize>,
    /// A delayed key, or a delayed send, for this block.
    scratch: [Vec<f32>; 2],
    /// The delay compensation plan of this block, per track index: the latency of what reaches
    /// the track's input (everything summed there is delayed to it) and of its output (before
    /// the fader), in frames from the transport.
    lat_in: Vec<usize>,
    lat_out: Vec<usize>,
    lat_done: Vec<bool>,
    /// Per track index: how much later than its output latency says its signal leaves, from a
    /// positive track delay ([`studio_core::Bus::delay_ms`]); every route out of it carries it.
    post: Vec<usize>,
}

/// [`Sidechains::consumer_node`] of an effect on the master chain.
const MASTER: usize = usize::MAX;

impl Sidechains {
    fn for_project(project: &Project) -> Self {
        let tracks = &project.tracks;
        let index: HashMap<Id, usize> = tracks.iter().enumerate().map(|(i, t)| (t.id, i)).collect();
        let mut slots = HashMap::new();
        // What each track waits for: (track index, whether through a sidechain).
        let mut deps: Vec<Vec<(usize, bool)>> = vec![Vec::new(); tracks.len()];
        let chains = tracks.iter().map(|t| &t.bus.effects);
        for d in chains.chain([&project.master.effects]).flatten() {
            if let Some(src) = d.sidechain.filter(|s| index.contains_key(s)) {
                let n = slots.len();
                slots.entry(src).or_insert(n);
            }
        }
        for (i, t) in tracks.iter().enumerate() {
            for d in &t.bus.effects {
                if let Some(&j) = d.sidechain.and_then(|s| index.get(&s)) {
                    if j != i {
                        deps[i].push((j, true));
                    }
                }
            }
            for s in &t.sends {
                if let Some(&r) = index.get(&s.target) {
                    deps[r].push((i, false));
                }
            }
            // A group plays what its tracks sent it, so it comes after them.
            if t.kind != TrackKind::Return {
                if let Some(&g) = t.group.and_then(|g| index.get(&g)) {
                    if g != i && tracks[g].kind == TrackKind::Group {
                        deps[g].push((i, false));
                    }
                }
            }
        }
        // Lowest index whose dependencies are all placed; on a sidechain loop, ignore the
        // sidechains (sends alone cannot loop: returns do not send).
        let mut placed = vec![false; tracks.len()];
        let mut order = Vec::with_capacity(tracks.len());
        while order.len() < tracks.len() {
            let ready = |strict: bool| {
                (0..tracks.len()).find(|&i| {
                    !placed[i] && deps[i].iter().all(|&(j, sc)| placed[j] || (sc && !strict))
                })
            };
            let Some(i) = ready(true).or_else(|| ready(false)) else {
                break;
            };
            placed[i] = true;
            order.push(i);
        }
        let mut consumers = HashMap::new();
        let (mut consumer_ids, mut consumer_src, mut consumer_node) =
            (Vec::new(), Vec::new(), Vec::new());
        let nodes = tracks
            .iter()
            .enumerate()
            .map(|(i, t)| (i, &t.bus.effects))
            .chain([(MASTER, &project.master.effects)]);
        for (node, chain) in nodes {
            for d in chain {
                let Some(&src) = d.sidechain.and_then(|s| index.get(&s)) else {
                    continue;
                };
                if src == node || consumers.contains_key(&d.id) {
                    continue;
                }
                consumers.insert(d.id, consumer_ids.len());
                consumer_ids.push(d.id);
                consumer_src.push(src);
                consumer_node.push(node);
            }
        }
        let n = consumer_ids.len();
        Self {
            order,
            keys: (0..slots.len())
                .map(|_| std::array::from_fn(|_| vec![0.0; BLOCK]))
                .collect(),
            slots,
            consumers,
            consumer_ids,
            consumer_src,
            consumer_node,
            lines: (0..n).map(|_| DelayLine::default()).collect(),
            pre: vec![0; n],
            delays: vec![0; n],
            scratch: std::array::from_fn(|_| vec![0.0; BLOCK]),
            lat_in: vec![0; tracks.len()],
            lat_out: vec![0; tracks.len()],
            lat_done: vec![false; tracks.len()],
            post: vec![0; tracks.len()],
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
    /// Source tracks in render order: every track before its group.
    order: Vec<usize>,
    /// One stereo input buffer per return track, [`BLOCK`] long.
    returns: Vec<[Vec<f32>; 2]>,
    sidechains: Sidechains,
    /// Room for the order the leaf tracks render in, one entry per instrument or audio track.
    jobs: Vec<u32>,
    automation: Automation,
    /// CPU meter slots for the master chain's effects.
    master_cpu: Vec<f32>,
    clip_envelopes: ClipEnvelopes,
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
    order: Vec<usize>,
    returns: Vec<[Vec<f32>; 2]>,
    sidechains: Sidechains,
    jobs: Vec<u32>,
    automation: Automation,
    master_cpu: Vec<f32>,
    clip_envelopes: ClipEnvelopes,
}

/// The control side of the sync: remembers what the renderer holds, so each update only creates
/// what is new and only sends the parameters that changed.
pub struct Syncer {
    sample_rate: f32,
    instruments: HashMap<Id, Mirror>,
    effects: HashMap<Id, Mirror>,
    tempo: f64,
    /// Tracks the renderer already holds a delay line for.
    tracks: HashSet<Id>,
    /// Tracks the renderer holds an input delay line for (see `TrackState::input_line`).
    input_lines: HashSet<Id>,
    /// Sends (track, return) the renderer holds a delay line for.
    send_lines: HashSet<(Id, Id)>,
    /// Sidechained effects the renderer holds a key delay line for.
    key_lines: HashSet<Id>,
    samples: SampleCache,
}

impl Syncer {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            instruments: HashMap::new(),
            effects: HashMap::new(),
            tempo: 0.0,
            tracks: HashSet::new(),
            input_lines: HashSet::new(),
            send_lines: HashSet::new(),
            key_lines: HashSet::new(),
            samples: SampleCache::new(),
        }
    }

    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }

    /// The samples audio clips play; set its base dir to the project's folder.
    pub fn samples(&mut self) -> &mut SampleCache {
        &mut self.samples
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

        let (tracks, order) = track_states(project);
        let mut p = Prepared {
            project: Arc::new(project.clone()),
            instruments: HashMap::with_capacity(inst_devices.len()),
            effects: HashMap::with_capacity(fx_devices.len()),
            keep_instruments: Vec::new(),
            keep_effects: Vec::new(),
            params: Vec::new(),
            tempo: tempo_changed.then_some(bpm),
            tracks,
            order,
            returns: project
                .tracks
                .iter()
                .filter(|t| matches!(t.kind, TrackKind::Return | TrackKind::Group))
                .map(|_| std::array::from_fn(|_| vec![0.0; BLOCK]))
                .collect(),
            sidechains: Sidechains::for_project(project),
            jobs: (0..project.tracks.len() as u32)
                .filter(|&i| renders_early(&project.tracks[i as usize]))
                .collect(),
            automation: Automation::default(),
            master_cpu: vec![0.0; project.master.effects.len()],
            clip_envelopes: ClipEnvelopes::default(),
        };
        for &i in &p.jobs {
            p.tracks[i as usize].early = true;
        }
        for (st, t) in p.tracks.iter_mut().zip(&project.tracks) {
            st.needed = t.kind == TrackKind::Return
                || st.audible
                || st.sending
                || p.sidechains.slots.contains_key(&t.id);
        }
        // New tracks get their delay line here; the renderer moves existing ones over.
        for t in &mut p.tracks {
            if !self.tracks.contains(&t.id) {
                t.compensation = DelayLine::new();
            }
        }
        self.tracks = project.tracks.iter().map(|t| t.id).collect();
        // Likewise the lines that line sends, keys and keyed tracks up.
        let mut input_lines = HashSet::new();
        let mut send_lines = HashSet::new();
        for (t, state) in project.tracks.iter().zip(&mut p.tracks) {
            let keyed = matches!(t.kind, TrackKind::Instrument | TrackKind::Audio)
                && t.bus.effects.iter().any(|d| d.sidechain.is_some());
            if keyed {
                if !self.input_lines.contains(&t.id) {
                    state.input_line = DelayLine::new();
                }
                input_lines.insert(t.id);
            }
            for (s, line) in state.sends.iter().zip(&mut state.send_lines) {
                if !self.send_lines.contains(&(t.id, s.target_id)) {
                    *line = DelayLine::new();
                }
                send_lines.insert((t.id, s.target_id));
            }
        }
        let sc = &mut p.sidechains;
        for (id, line) in sc.consumer_ids.iter().zip(&mut sc.lines) {
            if !self.key_lines.contains(id) {
                *line = DelayLine::new();
            }
        }
        self.input_lines = input_lines;
        self.send_lines = send_lines;
        self.key_lines = sc.consumer_ids.iter().copied().collect();
        for (t, state) in project.tracks.iter().zip(&mut p.tracks) {
            state.audio = project
                .clips
                .iter()
                .filter(|c| c.track == t.id)
                .filter_map(|c| AudioClipPlan::new(c, project, &mut self.samples))
                .collect();
            crate::crossfade::auto_crossfade(&mut state.audio);
            state.frozen = t
                .frozen
                .as_deref()
                .and_then(|source| self.samples.get(source))
                .map(|sample| FrozenPlan { sample });
        }
        // Samples no clip uses any more are dropped here (the renderer holds its own `Arc`s).
        self.samples.retain_sources(
            project
                .clips
                .iter()
                .filter_map(|c| match &c.content {
                    ClipContent::Audio { source, .. } => Some(source.as_str()),
                    ClipContent::Midi { .. } => None,
                })
                .chain(project.tracks.iter().filter_map(|t| t.frozen.as_deref())),
        );
        self.samples
            .retain_stretched(project.clips.iter().map(|c| c.id));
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
                    let made = studio_synths::create(&d.kind, sr).or_else(|| {
                        hosted(&d.kind, |k| {
                            studio_host::create_instrument_tagged(k, sr, d.id)
                        })
                    });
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
            // As for instruments: new data (a hosted plugin's state) means a new instance.
            let kept = self
                .effects
                .remove(&d.id)
                .filter(|m| m.kind == d.kind && m.data == d.data);
            let m = match kept {
                Some(m) => {
                    p.keep_effects.push(d.id);
                    diff_params(d.id, m.info, &m.params, &d.params, &mut p.params);
                    m
                }
                None => {
                    let made = studio_fx::create(&d.kind, sr).or_else(|| {
                        hosted(&d.kind, |k| studio_host::create_effect_tagged(k, sr, d.id))
                    });
                    let Some(mut inner) = made else {
                        continue;
                    };
                    let info = inner.info();
                    set_all(info, &d.params, |k, v| inner.set_param(k, v));
                    inner.set_tempo(bpm);
                    for (k, v) in &d.data {
                        inner.set_data(k, v);
                    }
                    // Smoothed parameters start at the values just set, not glide there from
                    // the defaults: otherwise a render opens with every effect fading in (a
                    // utility at -20 dB let the first notes through at almost full level).
                    inner.reset();
                    p.effects.insert(d.id, inner);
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
        self.effects = mirror;
        let info = |id| {
            self.instruments
                .get(&id)
                .or_else(|| self.effects.get(&id))
                .map(|m| m.info)
        };
        p.automation = Automation::plan(project, info);
        p.clip_envelopes = ClipEnvelopes::plan(project, info);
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
                value: now.map_or(p.default, |v| in_range(p, *v)),
            });
        }
    }
}

/// Sets every parameter the project gives a fresh device (the rest keep their defaults).
fn set_all(info: &DeviceInfo, params: &BTreeMap<String, f32>, mut set: impl FnMut(&str, f32)) {
    for p in info.params {
        if let Some(v) = params.get(p.id) {
            set(p.id, in_range(p, *v));
        }
    }
}

/// A value the device says it takes. The project stores what a command gave (a raw HTTP
/// command, an old or hand-edited file), and devices assume their own range: past it, synths
/// blow up to hundreds of dB or NaN.
fn in_range(p: &ParamInfo, v: f32) -> f32 {
    v.clamp(p.min.min(p.max), p.max.max(p.min))
}

#[derive(Clone, Copy)]
struct Event {
    at: usize,
    on: bool,
    pitch: u8,
    velocity: f32,
}

/// Time constant of the glide from a track's (or the master's) old fader and pan gains to new
/// ones: a fader move or a pan made while playing ramps over a few milliseconds instead of
/// stepping between two samples (a click).
pub const GAIN_GLIDE_SECONDS: f32 = 0.002;
/// How long a mute, an unmute or a solo takes to fade a track out or in.
pub const MUTE_FADE_SECONDS: f32 = 0.005;
/// Time constant of the offset that bridges the step when a track's chain changes while
/// playing (an effect bypassed, removed or added, the instrument swapped).
pub const DECLICK_SECONDS: f32 = 0.001;

/// The live path's sound knobs (see [`Renderer::set_live`]). The offline render never pushes
/// them, so its devices keep their own settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LiveSound {
    /// The most voices an instrument sounds at once (`None`: its own).
    pub voice_cap: Option<usize>,
    /// The most oversampling the effects run at (`None`: their own).
    pub oversampling_cap: Option<usize>,
    /// Whether the effects' own noise runs (`false` gates it).
    pub noise_on: bool,
}

/// Renders a project snapshot block by block. Lives on the audio thread (or drives an offline
/// render); updated only through [`Renderer::apply`].
pub struct Renderer {
    sample_rate: f32,
    project: Arc<Project>,
    instruments: HashMap<Id, Box<dyn Instrument>>,
    effects: HashMap<Id, Box<dyn Effect>>,
    tracks: Vec<TrackState>,
    /// Leaf tracks (instrument and audio) by descending cost: the order workers take them in.
    jobs: Vec<u32>,
    /// Source track indices in render order: every track before its group.
    order: Vec<usize>,
    /// Input of each return track: the sum of the sends to it, rebuilt every block.
    returns: Vec<[Vec<f32>; 2]>,
    sidechains: Sidechains,
    master_level: Level,
    /// The master gain last applied (see [`TrackState::gain`]).
    master_gain: Option<f32>,
    /// The master chain's step bridge (see [`TrackState::offset`]).
    master_last: [f32; 2],
    master_offset: [f32; 2],
    master_declick: bool,
    /// Whether returns and the master chain may sleep when silent (see
    /// [`Renderer::set_returns_sleep`]), the master chain's built-in-only flag, and the frames
    /// its input has been silent for.
    returns_sleep: bool,
    /// The sound knobs last pushed to the devices (see [`Renderer::set_live`]); `None` until
    /// the next push, which a new update to the project forces.
    live: Option<LiveSound>,
    master_can_sleep: bool,
    master_quiet: u32,
    /// Per-sample coefficient of the [`GAIN_GLIDE_SECONDS`] glide.
    glide: f32,
    /// Per-sample step of the [`MUTE_FADE_SECONDS`] fade.
    fade_step: f32,
    /// Per-sample decay of the [`DECLICK_SECONDS`] offset.
    declick_decay: f32,
    /// Latency at the master's input in the last block, in frames.
    latency: usize,
    /// The same plus the master chain's own latency: how far what is heard trails the
    /// transport.
    output_latency: usize,
    /// The tempo the effects were last told (NaN: tell them on the next block).
    effect_tempo: f64,
    /// Workers that render tracks alongside the audio thread; none renders them in turn.
    pool: Option<Pool>,
    events: Vec<Event>,
    scratch: [Vec<f32>; 2],
    automation: Automation,
    clip_envelopes: ClipEnvelopes,
    /// Leave out tracks that cannot change the output (see [`Renderer::skip_unheard`]).
    skip_unheard: bool,
    /// CPU meters of the master chain: each effect's by its place in `master.effects`, and the
    /// whole chain's (see [`CpuMeter`]).
    master_fx_cpu: Vec<f32>,
    master_cpu: f32,
    /// The pool serves a realtime callback: fan out only when the block's work needs it (see
    /// [`FAN_OUT_SHARE`]).
    realtime_pool: bool,
    /// The last block fanned out to the workers (the hysteresis of [`FAN_OUT_SHARE`]).
    fanned_out: bool,
    /// Time every track's rendering, not just when choosing a parallel order: a realtime
    /// engine shows each track's share of the deadline ([`Renderer::track_costs`]).
    measure_costs: bool,
}

/// Live, the tracks fan out to the workers only once rendering them in turn would take this
/// share of the block's real time, and go back to the audio thread alone below
/// [`FAN_IN_SHARE`]. Below it, a block finishes far ahead of its deadline anyway, and waking
/// the workers every callback (an unpark and a spin each) is what costs: 2-3 % of a core for a
/// light song with four threads. Offline renders always fan out, for throughput.
pub const FAN_OUT_SHARE: f64 = 0.3;
/// See [`FAN_OUT_SHARE`].
pub const FAN_IN_SHARE: f64 = 0.2;

/// How many of `max` frames from `position` (beats) run at one tempo, and the beats per frame
/// of that span: a block never crosses a tempo change, so tempo changes land sample-exactly.
pub fn tempo_span(project: &Project, position: f64, max: usize, sample_rate: f64) -> (usize, f64) {
    let bpf = project.tempo_at(position) / 60.0 / sample_rate;
    let n = match project.next_tempo_change(position) {
        Some(next) => (((next - position) / bpf).ceil().max(1.0) as usize).min(max),
        None => max,
    };
    (n, bpf)
}

/// Threads to render tracks on unless told otherwise: `NERVESS_AUDIO_THREADS` if set, else the
/// machine's parallelism, at most 4 (more rarely pays off for one block of a few tracks).
pub fn default_threads() -> usize {
    std::env::var("NERVESS_AUDIO_THREADS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, |n| n.get().min(4)))
        .max(1)
}

impl Renderer {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            project: Arc::new(Project::default()),
            instruments: HashMap::new(),
            effects: HashMap::new(),
            tracks: Vec::new(),
            jobs: Vec::new(),
            order: Vec::new(),
            returns: Vec::new(),
            sidechains: Sidechains::default(),
            master_level: Level::default(),
            master_gain: None,
            master_last: [0.0; 2],
            master_offset: [0.0; 2],
            master_declick: false,
            returns_sleep: false,
            live: None,
            master_can_sleep: false,
            master_quiet: 0,
            glide: 1.0 - (-1.0 / (GAIN_GLIDE_SECONDS * sample_rate.max(1.0))).exp(),
            fade_step: 1.0 / (MUTE_FADE_SECONDS * sample_rate.max(1.0)),
            declick_decay: (-1.0 / (DECLICK_SECONDS * sample_rate.max(1.0))).exp(),
            latency: 0,
            output_latency: 0,
            effect_tempo: f64::NAN,
            pool: None,
            skip_unheard: false,
            realtime_pool: false,
            fanned_out: false,
            measure_costs: false,
            events: Vec::with_capacity(MAX_EVENTS),
            scratch: std::array::from_fn(|_| vec![0.0; BLOCK]),
            automation: Automation::default(),
            master_fx_cpu: Vec::new(),
            master_cpu: 0.0,
            clip_envelopes: ClipEnvelopes::default(),
        }
    }

    /// Renders tracks on `threads` threads in all: the caller of `render_block` plus
    /// `threads - 1` workers (1 = in turn, on the caller's thread). The output is the same
    /// either way. Spawns threads: call it off the audio thread.
    /// Offline: stop rendering tracks nobody can hear (muted, or silenced by a solo, and
    /// feeding no send or sidechain). Live, a muted track keeps rendering so unmuting it is
    /// seamless; an offline render of one track among many (a stem, a solo measurement) then
    /// costs only what it plays. Delay compensation still counts every track's latency, so the
    /// output lines up exactly as without it.
    pub fn skip_unheard(&mut self, on: bool) {
        self.skip_unheard = on;
    }

    pub fn set_threads(&mut self, threads: usize) {
        self.make_pool(threads, false);
    }

    /// Lets returns and the master chain sleep once their input and output have been silent
    /// for the sleep time (the rule instrument tracks follow). A sleeping effect chain keeps
    /// its internal state, so after a wake-up its output can differ from an awake chain's:
    /// this is a live performance knob, and the offline render never sets it.
    pub fn set_returns_sleep(&mut self, on: bool) {
        if on != self.returns_sleep {
            // Silence is counted only while the knob is on: a count left over from an earlier
            // stretch would let a return sleep (or wake) at once, so each switch starts from zero.
            for t in self.tracks.iter_mut().filter(|t| t.return_slot.is_some()) {
                t.quiet_frames = 0;
            }
            self.master_quiet = 0;
        }
        self.returns_sleep = on;
    }

    /// Pushes the live path's sound knobs to the devices (see [`LiveSound`]). Only what changed
    /// is pushed, so calling it every block costs a comparison. Does not allocate. The offline
    /// render never calls it: its devices keep their own settings.
    pub fn set_live(&mut self, sound: LiveSound) {
        if self.live == Some(sound) {
            return;
        }
        self.live = Some(sound);
        for (id, i) in self.instruments.iter_mut() {
            // A device that steals its own voices takes the cap itself; any other is capped here.
            let native = i.set_voice_limit(sound.voice_cap);
            if let Some(t) = self.tracks.iter_mut().find(|t| {
                self.project
                    .track(t.id)
                    .and_then(|d| d.instrument.as_ref())
                    .is_some_and(|d| d.id == *id)
            }) {
                t.voices.limit = sound.voice_cap.map(|n| n.max(1));
                t.voices.native = native;
            }
        }
        for e in self.effects.values_mut() {
            e.set_oversampling_cap(sound.oversampling_cap);
            e.set_noise_gate(sound.noise_on);
        }
    }

    /// As [`Renderer::set_threads`], for a renderer driven by a realtime audio callback: the
    /// workers run at the callback's priority.
    pub fn set_realtime_threads(&mut self, threads: usize) {
        self.make_pool(threads, true);
    }

    fn make_pool(&mut self, threads: usize, realtime: bool) {
        let workers = threads.saturating_sub(1);
        self.pool = (workers > 0).then(|| Pool::new(workers, realtime));
        self.realtime_pool = realtime;
        self.fanned_out = false;
    }

    /// Whether the last block's tracks rendered on the workers too (live, only heavy blocks
    /// do; see [`FAN_OUT_SHARE`]).
    pub fn fanned_out(&self) -> bool {
        self.fanned_out
    }

    /// Threads tracks render on (see [`Renderer::set_threads`]).
    pub fn threads(&self) -> usize {
        1 + self.pool.as_ref().map_or(0, Pool::workers)
    }

    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }

    /// The latency at the master's input in the last block, in frames: the slowest path there
    /// (through tracks, groups, sends, returns and sidechains), which every other path is held
    /// back to line up with. What is heard trails the transport by this much (plus the master
    /// chain's own latency).
    pub fn latency(&self) -> usize {
        self.latency
    }

    /// How far what is heard trails the transport, in frames: [`Renderer::latency`] plus the
    /// master chain's own latency. An offline render drops this many frames from its start, so
    /// a bounce begins on the beat.
    pub fn output_latency(&self) -> usize {
        self.output_latency
    }

    /// Works out the delay compensation for the devices as they are now, without rendering
    /// (the next block does it again), and returns [`Renderer::output_latency`]. Does not
    /// allocate.
    pub fn measure_latency(&mut self) -> usize {
        let project = Arc::clone(&self.project);
        let (master, chain) = plan_latency(
            self.sample_rate,
            &project,
            &self.tracks,
            &self.instruments,
            &self.effects,
            &mut self.sidechains,
        );
        self.latency = master;
        self.output_latency = master + chain;
        self.output_latency
    }

    /// Per track, in project order: (id, latency at its input, latency at its output before
    /// the fader), in frames from the transport, as of the last block (or
    /// [`Renderer::measure_latency`]). Its output is then delayed to line up with the rest of
    /// what reaches its group or the master.
    pub fn track_latencies(&self) -> impl Iterator<Item = (Id, usize, usize)> + '_ {
        let sc = &self.sidechains;
        self.tracks.iter().enumerate().map(move |(i, t)| {
            (
                t.id,
                sc.lat_in.get(i).copied().unwrap_or(0),
                sc.lat_out.get(i).copied().unwrap_or(0),
            )
        })
    }

    /// The project snapshot being rendered.
    pub fn project(&self) -> &Project {
        &self.project
    }

    /// Takes an update from [`Syncer::prepare`]. Does not allocate or free: everything let go of
    /// is returned.
    pub fn apply(&mut self, mut p: Prepared) -> Garbage {
        // New effects and a changed tempo map: re-tell the tempo on the next block.
        self.effect_tempo = f64::NAN;
        // New devices start with their own settings: the live knobs are pushed again.
        self.live = None;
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
        // Params whose lane went away go back to their own value (changes below still win).
        let (project, insts, fxs) = (&p.project, &mut p.instruments, &mut p.effects);
        p.automation
            .take_over(&mut self.automation, |device, param, old_base| {
                let Some(d) = project.device(device) else {
                    return;
                };
                let own = |info: &DeviceInfo| {
                    d.params.get(param).copied().unwrap_or_else(|| {
                        let p = info.params.iter().find(|p| p.id == param);
                        p.map_or(old_base, |p| p.default)
                    })
                };
                if let Some(i) = insts.get_mut(&device) {
                    let v = own(i.info());
                    i.set_param(param, v);
                } else if let Some(e) = fxs.get_mut(&device) {
                    let v = own(e.info());
                    e.set_param(param, v);
                }
            });
        // Params a clip envelope let go of go back to their own value, and their lane (if any)
        // sets them again on the next block.
        let (project, insts, fxs) = (&p.project, &mut p.instruments, &mut p.effects);
        let automation = &mut p.automation;
        p.clip_envelopes
            .take_over(&mut self.clip_envelopes, |device, param| {
                automation.touched(device, param);
                let Some(d) = project.device(device) else {
                    return;
                };
                let own = |info: &DeviceInfo| {
                    d.params.get(param).copied().or_else(|| {
                        let p = info.params.iter().find(|p| p.id == param);
                        p.map(|p| p.default)
                    })
                };
                if let Some(i) = insts.get_mut(&device) {
                    if let Some(v) = own(i.info()) {
                        i.set_param(param, v);
                    }
                } else if let Some(e) = fxs.get_mut(&device) {
                    if let Some(v) = own(e.info()) {
                        e.set_param(param, v);
                    }
                }
            });
        for c in &p.params {
            if let Some(d) = p.instruments.get_mut(&c.device) {
                d.set_param(c.param, c.value);
            } else if let Some(d) = p.effects.get_mut(&c.device) {
                d.set_param(c.param, c.value);
            }
        }
        // Tracks that stay keep their sounding notes.
        for (ni, new) in p.tracks.iter_mut().enumerate() {
            if let Some((oi, old)) = self
                .tracks
                .iter_mut()
                .enumerate()
                .find(|(_, o)| o.id == new.id)
            {
                std::mem::swap(&mut new.sounding, &mut old.sounding);
                new.chase = old.chase;
                // Controllers keep what they were sent; one whose lanes are gone stays listed
                // (with no lane it goes back to rest) while there is room.
                for &(c, last) in &old.controls {
                    if let Some(e) = new.controls.iter_mut().find(|(n, _)| *n == c) {
                        e.1 = last;
                    } else if new.controls.len() < new.controls.capacity() {
                        new.controls.push((c, last));
                    }
                }
                if new.compensation.is_unallocated() {
                    std::mem::swap(&mut new.compensation, &mut old.compensation);
                }
                if new.input_line.is_unallocated() {
                    std::mem::swap(&mut new.input_line, &mut old.input_line);
                }
                for (s, line) in new.sends.iter().zip(&mut new.send_lines) {
                    if !line.is_unallocated() {
                        continue;
                    }
                    let kept = old.sends.iter().position(|o| o.target_id == s.target_id);
                    if let Some(old_line) = kept.and_then(|j| old.send_lines.get_mut(j)) {
                        std::mem::swap(line, old_line);
                    }
                }
                new.level = old.level;
                new.cost = old.cost;
                // CPU meters follow their devices (moved, or the chain edited around them).
                let (nt, ot) = (p.project.tracks.get(ni), self.project.tracks.get(oi));
                if let (Some(nt), Some(ot)) = (nt, ot) {
                    new.cpu = old.cpu;
                    let same = |a: &Option<Device>, b: &Option<Device>| {
                        a.as_ref().map(|d| d.id) == b.as_ref().map(|d| d.id)
                    };
                    if same(&nt.instrument, &ot.instrument) {
                        new.inst_cpu = old.inst_cpu;
                    }
                    carry_cpu(
                        &nt.bus.effects,
                        &mut new.fx_cpu,
                        &ot.bus.effects,
                        &old.fx_cpu,
                    );
                }
                new.gain = old.gain;
                new.heard = old.heard;
                new.last = old.last;
                new.offset = old.offset;
                new.declick = !same_chain(&self.project, &p.project, new.id);
            }
        }
        let (new_master, old_master) = (&p.project.master.effects, &self.project.master.effects);
        carry_cpu(
            new_master,
            &mut p.master_cpu,
            old_master,
            &self.master_fx_cpu,
        );
        let (new, old) = (&mut p.sidechains, &mut self.sidechains);
        for (id, line) in new.consumer_ids.iter().zip(&mut new.lines) {
            if line.is_unallocated() {
                if let Some(&c) = old.consumers.get(id) {
                    std::mem::swap(line, &mut old.lines[c]);
                }
            }
        }
        // (Only once it has played: the first snapshot has nothing to bridge from.)
        self.master_declick |= self.master_gain.is_some()
            && !self
                .project
                .master
                .effects
                .iter()
                .filter(|d| !d.bypass)
                .map(|d| d.id)
                .eq(p
                    .project
                    .master
                    .effects
                    .iter()
                    .filter(|d| !d.bypass)
                    .map(|d| d.id));
        self.master_can_sleep = !p
            .project
            .master
            .effects
            .iter()
            .any(|d| studio_host::is_hosted_kind(&d.kind));
        let garbage = Garbage {
            project: std::mem::replace(&mut self.project, p.project),
            instruments: std::mem::replace(&mut self.instruments, p.instruments),
            effects: std::mem::replace(&mut self.effects, p.effects),
            keep_instruments: p.keep_instruments,
            keep_effects: p.keep_effects,
            params: p.params,
            tracks: std::mem::replace(&mut self.tracks, p.tracks),
            order: std::mem::replace(&mut self.order, p.order),
            returns: std::mem::replace(&mut self.returns, p.returns),
            sidechains: std::mem::replace(&mut self.sidechains, p.sidechains),
            jobs: std::mem::replace(&mut self.jobs, p.jobs),
            automation: std::mem::replace(&mut self.automation, p.automation),
            master_cpu: std::mem::replace(&mut self.master_fx_cpu, p.master_cpu),
            clip_envelopes: std::mem::replace(&mut self.clip_envelopes, p.clip_envelopes),
        };
        self.link_lanes();
        garbage
    }

    /// Points every source track's lane at its live devices. No allocation: `prepare` reserved
    /// room. (Return tracks run their chains on the audio thread, after the sources.)
    fn link_lanes(&mut self) {
        for (track, state) in self.project.tracks.iter().zip(self.tracks.iter_mut()) {
            let lane = &mut state.lane;
            lane.instrument = None;
            lane.effects.clear();
            if track.kind == TrackKind::Return {
                continue;
            }
            if let (TrackKind::Instrument, Some(d)) = (&track.kind, &track.instrument) {
                lane.instrument = self
                    .instruments
                    .get_mut(&d.id)
                    .map(|i| NonNull::from(i.as_mut()));
            }
            for (i, d) in track.bus.effects.iter().enumerate() {
                if d.bypass {
                    continue;
                }
                if let Some(fx) = self.effects.get_mut(&d.id) {
                    lane.effects.push((NonNull::from(fx.as_mut()), i));
                }
            }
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
            t.voices.held = [0; 128];
            t.chase = true;
            t.compensation.clear();
            rest_controls(t);
            t.input_line.clear();
            t.send_lines.iter_mut().for_each(DelayLine::clear);
        }
        self.sidechains.lines.iter_mut().for_each(DelayLine::clear);
    }

    /// Ends every note (their releases ring out) without clearing effect tails (on loop wrap).
    pub fn release_notes(&mut self) {
        for i in self.instruments.values_mut() {
            i.all_notes_off();
        }
        for t in &mut self.tracks {
            t.sounding.clear();
            t.voices.held = [0; 128];
            t.chase = true;
        }
    }

    /// Plays a note on a track's instrument now (live input, auditioning). The caller ends it.
    pub fn note_on(&mut self, track: Id, pitch: u8, velocity: f32) {
        let Some(idx) = self.tracks.iter().position(|t| t.id == track) else {
            return;
        };
        self.tracks[idx].quiet_frames = 0;
        let Some(id) = self
            .project
            .track(track)
            .and_then(|t| t.instrument.as_ref())
            .map(|d| d.id)
        else {
            return;
        };
        if let Some(i) = self.instruments.get_mut(&id) {
            voice_note_on(i.as_mut(), &mut self.tracks[idx].voices, pitch, velocity);
        }
    }

    pub fn note_off(&mut self, track: Id, pitch: u8) {
        let Some(idx) = self.tracks.iter().position(|t| t.id == track) else {
            return;
        };
        let Some(id) = self
            .project
            .track(track)
            .and_then(|t| t.instrument.as_ref())
            .map(|d| d.id)
        else {
            return;
        };
        if let Some(i) = self.instruments.get_mut(&id) {
            voice_note_off(i.as_mut(), &mut self.tracks[idx].voices, pitch);
        }
    }

    /// Sets the pitch wheel (-1..1) of a track's instrument (live input). It stays until set
    /// again, across notes; the instrument scales it by its own bend range.
    pub fn pitch_bend(&mut self, track: Id, bend: f32) {
        if let Some(i) = self.track_instrument(track) {
            i.pitch_bend(bend);
        }
    }

    /// Sets the mod wheel (0..1) of a track's instrument (live input).
    pub fn mod_wheel(&mut self, track: Id, amount: f32) {
        if let Some(i) = self.track_instrument(track) {
            i.mod_wheel(amount);
        }
    }

    fn track_instrument(&mut self, track: Id) -> Option<&mut Box<dyn Instrument>> {
        let id = self.project.track(track)?.instrument.as_ref()?.id;
        self.instruments.get_mut(&id)
    }

    /// Level of the last block per track (after fader and pan), in project order.
    pub fn track_levels(&self) -> impl Iterator<Item = (Id, Level)> + '_ {
        self.tracks.iter().map(|t| (t.id, t.level))
    }

    /// Level of the last block on the master output.
    pub fn master_level(&self) -> Level {
        self.master_level
    }

    /// Effects turning their signal down right now, with how far (dB): the gain-reduction
    /// meters. Does not allocate.
    pub fn reductions(&self) -> impl Iterator<Item = (Id, f32)> + '_ {
        self.effects
            .iter()
            .map(|(id, fx)| (*id, fx.gain_reduction_db()))
            .filter(|(_, db)| *db > 0.0)
    }

    /// What each device costs: (device id, smoothed share of the block's real-time budget),
    /// for every instrument and effect of the project, the master chain's last. Does not
    /// allocate.
    pub fn device_cpu(&self) -> impl Iterator<Item = (Id, f32)> + '_ {
        let tracks = self.project.tracks.iter().zip(&self.tracks);
        let tracks = tracks.flat_map(|(t, s)| {
            let inst = (t.kind == TrackKind::Instrument)
                .then_some(t.instrument.as_ref())
                .flatten();
            let inst = inst.map(|d| (d.id, s.inst_cpu));
            let fx = t.bus.effects.iter().zip(&s.fx_cpu);
            inst.into_iter().chain(fx.map(|(d, c)| (d.id, *c)))
        });
        let master = self.project.master.effects.iter().zip(&self.master_fx_cpu);
        tracks.chain(master.map(|(d, c)| (d.id, *c)))
    }

    /// What each track costs in all (its instrument, clips and effects; a group's or a return's
    /// own chain), as a smoothed share of the block's real-time budget. Does not allocate.
    pub fn track_cpu(&self) -> impl Iterator<Item = (Id, f32)> + '_ {
        self.tracks.iter().map(|t| (t.id, t.cpu))
    }

    /// What the master chain costs, as [`Renderer::track_cpu`].
    pub fn master_cpu(&self) -> f32 {
        self.master_cpu
    }

    /// Renders `left.len()` frames (at most [`BLOCK`]) starting at `start_beats`, adding the mix
    /// into `left`/`right`, at the tempo at `start_beats`. Does not allocate. Size blocks with
    /// [`tempo_span`] so none crosses a tempo change.
    pub fn render_block(&mut self, start_beats: f64, left: &mut [f32], right: &mut [f32]) {
        let frames = left.len().min(right.len()).min(BLOCK);
        let tempo = self.project.tempo_at(start_beats);
        let beats_per_frame = tempo / 60.0 / self.sample_rate as f64;
        let end = start_beats + frames as f64 * beats_per_frame;
        let moving = self.automation.devices_move(start_beats, end)
            || self.clip_envelopes.devices_move(start_beats, end);
        if frames <= AUTOMATION_STEP || !moving {
            self.render(Some(start_beats), 0, false, left, right);
            return;
        }
        // Moving device params in the instrument and effect chains of tracks that render
        // early: those chains step through the block themselves, and the rest of the mix runs
        // once. Anything else that moves (clip envelopes, returns, groups, the master, tracks
        // rendered in order) takes the whole mix through sub-blocks. A device envelope playing
        // at all takes it too: the stepped chains set the lane's value over the envelope's
        // between sub-blocks, which only the sub-blocks re-apply.
        let stepped = self.tracks.len() == self.project.tracks.len()
            && !self.clip_envelopes.devices_play(start_beats, end)
            && !self.ordered_devices_move(start_beats, end);
        if stepped {
            self.render(Some(start_beats), 0, true, left, right);
            return;
        }
        // A device param under a moving lane: sub-blocks, each with the param at its start.
        let mut pos = 0;
        while pos < frames {
            let n = AUTOMATION_STEP.min(frames - pos);
            let beat = start_beats + pos as f64 * beats_per_frame;
            self.render(
                Some(beat),
                pos,
                false,
                &mut left[pos..pos + n],
                &mut right[pos..pos + n],
            );
            pos += n;
        }
    }

    /// Renders with the transport stopped: devices run (tails, live notes) but clips do not play.
    pub fn render_idle(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.render(None, 0, false, left, right);
    }

    /// Whether a device the renderer runs after the early tracks has a param moving over
    /// `start`..`end` (the master, returns, groups and tracks rendered in order).
    fn ordered_devices_move(&self, start: f64, end: f64) -> bool {
        let a = &self.automation;
        let moves = |d: &Device| a.device_moves_in(d.id, start, end);
        self.project.master.effects.iter().any(moves)
            || self
                .project
                .tracks
                .iter()
                .zip(&self.tracks)
                .any(|(t, s)| !s.early && t.instrument.iter().chain(&t.bus.effects).any(moves))
    }

    /// `sub`: frames of this block already rendered (sub-blocks under device automation), so
    /// meters measure the whole block. `stepped`: moving device params are set in sub-blocks by
    /// the early tracks that hold them (see [`Renderer::render_block`]), and the rest is not.
    fn render(
        &mut self,
        start: Option<f64>,
        sub: usize,
        stepped: bool,
        left: &mut [f32],
        right: &mut [f32],
    ) {
        let frames = left.len().min(right.len()).min(BLOCK);
        if frames == 0 {
            return;
        }
        // Decaying filters and tails would otherwise hit slow subnormal arithmetic.
        let _ftz = studio_dsp::FlushDenormals::new();
        let project = Arc::clone(&self.project);
        let tempo = start.map_or(project.tempo_bpm, |b| project.tempo_at(b));
        if tempo != self.effect_tempo {
            // Tempo-synced effects (delays, LFOs) and instruments (arpeggiators) follow tempo
            // changes as they play.
            for e in self.effects.values_mut() {
                e.set_tempo(tempo as f32);
            }
            for i in self.instruments.values_mut() {
                i.set_tempo(tempo as f32);
            }
            self.effect_tempo = tempo;
        }
        if let Some(beats) = start {
            // Synced LFOs lock to the beat.
            for e in self.effects.values_mut() {
                e.set_position(beats);
            }
        }
        // Step sequencers and synced arpeggiators follow the transport, and hear it stop.
        for i in self.instruments.values_mut() {
            i.set_position(start);
        }
        let beats_per_frame = tempo / 60.0 / self.sample_rate as f64;
        let meter = CpuMeter::new(frames, self.sample_rate as f64);
        // Delay compensation: what reaches each summing point (a group, a return, the master, a
        // sidechain input) lines up with the slowest path there.
        let (max_latency, master_chain) = plan_latency(
            self.sample_rate,
            &project,
            &self.tracks,
            &self.instruments,
            &self.effects,
            &mut self.sidechains,
        );
        self.latency = max_latency;
        self.output_latency = max_latency + master_chain;
        // Soloing a return keeps every source sending to it, so its wet signal is heard alone.
        let solo_return = project
            .tracks
            .iter()
            .any(|t| t.solo && t.kind == TrackKind::Return);
        for [rl, rr] in self.returns.iter_mut().chain(&mut self.sidechains.keys) {
            rl[..frames].fill(0.0);
            rr[..frames].fill(0.0);
        }
        // Automation: device params once per block, mixer gains follow their lanes per frame.
        let (insts, fxs) = (&mut self.instruments, &mut self.effects);
        self.automation.apply_devices(start, |device, param, v| {
            if let Some(i) = insts.get_mut(&device) {
                i.set_param(param, v);
            } else if let Some(e) = fxs.get_mut(&device) {
                e.set_param(param, v);
            }
        });
        // Clip envelopes on top of the lanes.
        let (insts, fxs) = (&mut self.instruments, &mut self.effects);
        self.clip_envelopes
            .apply_devices(start, &self.automation, |device, param, v| {
                if let Some(i) = insts.get_mut(&device) {
                    i.set_param(param, v);
                } else if let Some(e) = fxs.get_mut(&device) {
                    e.set_param(param, v);
                }
            });

        for g in &mut self.tracks {
            for ch in &mut g.input {
                ch.fill(0.0);
            }
        }

        // Tracks that depend on nothing else this block render first, in parallel when there
        // are workers; everything that needs an order (sidechain keys, groups, returns, sends,
        // the mix) follows in order, so the result does not depend on who rendered what.
        let n = if self.tracks.len() == project.tracks.len() {
            self.jobs.len()
        } else {
            0
        };
        let sleep_after = (SLEEP_AFTER_SECONDS * self.sample_rate) as u32;
        let awake = self.jobs[..n]
            .iter()
            .filter(|&&i| {
                self.tracks
                    .get(i as usize)
                    .is_some_and(|t| !t.asleep(sleep_after))
            })
            .count();
        // A block where at most one track has work does not wake the workers, and live,
        // neither does one whose tracks fit easily in the block's time in turn.
        let mut parallel = self.pool.is_some() && awake > 1 && n <= MAX_TASKS;
        if parallel && self.realtime_pool {
            let work: f64 = self.jobs[..n]
                .iter()
                .filter_map(|&i| self.tracks.get(i as usize))
                .filter(|t| !t.asleep(sleep_after))
                .map(|t| t.cost as f64)
                .sum();
            let budget = frames as f64 / self.sample_rate as f64 * 1e9;
            let share = if self.fanned_out {
                FAN_IN_SHARE
            } else {
                FAN_OUT_SHARE
            };
            parallel = work > share * budget;
        }
        self.fanned_out = parallel;
        if parallel {
            let tracks = &self.tracks;
            self.jobs[..n].sort_unstable_by(|&a, &b| {
                tracks[b as usize].cost.total_cmp(&tracks[a as usize].cost)
            });
        }
        let job = TrackJob {
            project: &project,
            tracks: self.tracks.as_mut_ptr(),
            order: &self.jobs[..n],
            timed: self.pool.is_some() || self.measure_costs,
            sleep_after,
            skip_unheard: self.skip_unheard,
            start,
            frames,
            beats_per_frame,
            sample_rate: self.sample_rate as f64,
            stepping: stepped.then_some(&self.automation),
        };
        match &mut self.pool {
            Some(pool) if parallel => pool.run(&job, n),
            _ => (0..n).for_each(|i| job.run(i)),
        }
        if let (true, Some(beat)) = (stepped, start) {
            self.automation
                .forget_stepped(beat, beat + frames as f64 * beats_per_frame);
        }

        let sc = &mut self.sidechains;
        for oi in 0..sc.order.len() {
            let ti = sc.order[oi];
            // Where the track's output goes (its group, else the master) and how much later
            // than the track's own output the rest arrives there.
            let target = self
                .tracks
                .get(ti)
                .and_then(|s| s.parent)
                .filter(|&g| self.tracks.get(g).is_some_and(|g| !g.input[0].is_empty()));
            let lat_out = sc.lat_out.get(ti).copied().unwrap_or(0);
            let post = sc.post.get(ti).copied().unwrap_or(0);
            let delay = match (project.tracks.get(ti).map(|t| t.kind), target) {
                (Some(TrackKind::Return), _) | (_, None) => max_latency,
                (_, Some(g)) => sc.lat_in.get(g).copied().unwrap_or(0),
            }
            .saturating_sub(lat_out);
            let delay = (delay + post).min(MAX_COMPENSATION - 1);
            let (Some(track), Some(state)) = (project.tracks.get(ti), self.tracks.get_mut(ti))
            else {
                continue;
            };
            let key = sc.slots.get(&track.id).copied();
            if self.skip_unheard && !state.needed {
                state.level = state.level.then(Level::default(), sub, frames);
                continue;
            }
            // Return tracks: their effect chain on the summed sends, then fader and pan.
            if let Some(slot) = state.return_slot {
                let Some([rl, rr]) = self.returns.get_mut(slot) else {
                    continue;
                };
                let (rl, rr) = (&mut rl[..frames], &mut rr[..frames]);
                if self.returns_sleep && state.asleep(sleep_after) && silent(rl, rr) {
                    // Nothing has been sent to it and its output has been silent for long
                    // enough: its effects would only give silence back.
                    rl.fill(0.0);
                    rr.fill(0.0);
                    state.quiet_frames = state.quiet_frames.saturating_add(frames as u32);
                    store_key(&mut sc.keys, key, rl, rr);
                    state.compensation.process(delay, rl, rr);
                    state.level = state.level.then(Level::default(), sub, frames);
                    continue;
                }
                let quiet_in = self.returns_sleep && silent(rl, rr);
                crate::strip::apply_input(&track.bus, rl, rr);
                let t0 = Instant::now();
                let mut t = t0;
                let costs = (&mut state.fx_cpu[..], meter, &mut t);
                run_chain(&track.bus.effects, &mut self.effects, sc, rl, rr, costs);
                meter.add(&mut state.cpu, t.duration_since(t0).as_nanos() as f32);
                if self.returns_sleep {
                    state.quiet_frames = if quiet_in && silent(rl, rr) {
                        state.quiet_frames.saturating_add(frames as u32)
                    } else {
                        0
                    };
                }
                bridge_step(state, self.declick_decay, rl, rr);
                store_key(&mut sc.keys, key, rl, rr);
                let (vca_db, vca_mute) = project.vca_gain(track);
                let on =
                    !track.mute && !vca_mute && (!solo_return || track.solo || track.solo_safe);
                let active = on || state.heard > 0.0;
                if active {
                    crate::strip::apply_width(track.bus.width, rl, rr);
                    crate::channel::apply_mono(track.bus.mono, rl, rr);
                    let fader = self.automation.fader(
                        Some(ti),
                        (track.bus.volume_db, track.bus.pan),
                        (project.pan_law, vca_db),
                        start,
                        beats_per_frame,
                        frames,
                    );
                    let mut fader =
                        self.clip_envelopes
                            .fader(fader, Some(ti), start, beats_per_frame, frames);
                    apply_fader(&mut fader, &mut state.gain, self.glide, rl, rr);
                    fade_heard(&mut state.heard, on, self.fade_step, rl, rr);
                }
                // Lined up with the rest of what reaches the master.
                state.compensation.process(delay, rl, rr);
                if active {
                    for i in 0..frames {
                        left[i] += rl[i];
                        right[i] += rr[i];
                    }
                    state.level = state.level.then(Level::measure(rl, rr), sub, frames);
                } else {
                    state.level = state.level.then(Level::default(), sub, frames);
                }
                continue;
            };
            let (audible, sending, parent) = (state.audible, state.sending, state.parent);
            let [tl, tr] = &mut self.scratch;
            if state.early && n > 0 {
                tl[..frames].copy_from_slice(&state.buf[0][..frames]);
                tr[..frames].copy_from_slice(&state.buf[1][..frames]);
            } else {
                let t0 = Instant::now();
                let mut t = t0;
                if track.kind == TrackKind::Group {
                    // A group plays what its tracks sent it this block, and what other
                    // tracks send to it.
                    tl[..frames].copy_from_slice(&state.input[0][..frames]);
                    tr[..frames].copy_from_slice(&state.input[1][..frames]);
                    if let Some([sl, sr]) = state.send_slot.and_then(|s| self.returns.get(s)) {
                        for i in 0..frames {
                            tl[i] += sl[i];
                            tr[i] += sr[i];
                        }
                    }
                } else {
                    tl[..frames].fill(0.0);
                    tr[..frames].fill(0.0);
                }

                let frozen = state.frozen.is_some();
                if let (Some(f), Some(start)) = (&state.frozen, start) {
                    let seconds = project.beats_to_seconds(start);
                    f.render(
                        seconds,
                        self.sample_rate as f64,
                        &mut tl[..frames],
                        &mut tr[..frames],
                    );
                }
                if !frozen && track.kind == TrackKind::Instrument {
                    if let Some(inst) = track
                        .instrument
                        .as_ref()
                        .and_then(|d| self.instruments.get_mut(&d.id))
                    {
                        let events = &mut self.events;
                        events.clear();
                        if let Some(start) = start {
                            schedule_notes(&project, state, events, start, frames, beats_per_frame);
                        }
                        // Rendered in sub-blocks between events, so timing is sample-exact.
                        let mut pos = 0;
                        for e in events.iter() {
                            if e.at > pos {
                                inst.render(&mut tl[pos..e.at], &mut tr[pos..e.at]);
                                pos = e.at;
                            }
                            if e.on {
                                voice_note_on(
                                    inst.as_mut(),
                                    &mut state.voices,
                                    e.pitch,
                                    e.velocity,
                                );
                            } else {
                                voice_note_off(inst.as_mut(), &mut state.voices, e.pitch);
                            }
                        }
                        inst.render(&mut tl[pos..frames], &mut tr[pos..frames]);
                        meter.add(&mut state.inst_cpu, lap(&mut t));
                    }
                }
                if let (false, Some(start)) = (frozen, start) {
                    let seconds = project.beats_to_seconds(start);
                    for clip in &state.audio {
                        clip.render(
                            seconds,
                            self.sample_rate as f64,
                            &mut tl[..frames],
                            &mut tr[..frames],
                        );
                    }
                }

                // A keyed track waits for a key that arrives later than its own signal would.
                if matches!(track.kind, TrackKind::Instrument | TrackKind::Audio) {
                    let wait = sc.lat_in.get(ti).copied().unwrap_or(0);
                    state
                        .input_line
                        .process(wait, &mut tl[..frames], &mut tr[..frames]);
                }
                // A frozen track's audio already went through its trim and effects.
                if frozen {
                    state.devices_idle(meter);
                    lap(&mut t);
                } else {
                    crate::strip::apply_input(&track.bus, &mut tl[..frames], &mut tr[..frames]);
                    lap(&mut t);
                    run_chain(
                        &track.bus.effects,
                        &mut self.effects,
                        sc,
                        &mut tl[..frames],
                        &mut tr[..frames],
                        (&mut state.fx_cpu[..], meter, &mut t),
                    );
                }
                meter.add(&mut state.cpu, t.duration_since(t0).as_nanos() as f32);
            }
            let (fl, fr) = (&mut tl[..frames], &mut tr[..frames]);
            bridge_step(state, self.declick_decay, fl, fr);
            store_key(&mut sc.keys, key, fl, fr);
            let sends = Sends {
                automation: &self.automation,
                track: ti,
                start,
                beats_per_frame,
                frames,
            };
            if sending {
                add_sends(
                    state,
                    sc,
                    lat_out,
                    post,
                    true,
                    &mut self.returns,
                    tl,
                    tr,
                    &sends,
                );
            }
            // Still fading out (just muted, or soloed away): the fader and the mix go on until
            // it is silent.
            let fading = state.heard > 0.0;
            if audible || sending || fading {
                crate::strip::apply_width(track.bus.width, &mut tl[..frames], &mut tr[..frames]);
                crate::channel::apply_mono(track.bus.mono, &mut tl[..frames], &mut tr[..frames]);
                let fader = self.automation.fader(
                    Some(ti),
                    (track.bus.volume_db, track.bus.pan),
                    (project.pan_law, project.vca_gain(track).0),
                    start,
                    beats_per_frame,
                    frames,
                );
                let mut fader =
                    self.clip_envelopes
                        .fader(fader, Some(ti), start, beats_per_frame, frames);
                apply_fader(
                    &mut fader,
                    &mut state.gain,
                    self.glide,
                    &mut tl[..frames],
                    &mut tr[..frames],
                );
            }
            if sending {
                add_sends(
                    state,
                    sc,
                    lat_out,
                    post,
                    false,
                    &mut self.returns,
                    tl,
                    tr,
                    &sends,
                );
            }
            state
                .compensation
                .process(delay, &mut tl[..frames], &mut tr[..frames]);
            if !audible && !fading {
                state.level = state.level.then(Level::default(), sub, frames);
                continue;
            }
            fade_heard(
                &mut state.heard,
                audible,
                self.fade_step,
                &mut tl[..frames],
                &mut tr[..frames],
            );
            state.level =
                state
                    .level
                    .then(Level::measure(&tl[..frames], &tr[..frames]), sub, frames);
            // Into the group it sits in, else the master.
            let [ol, or] = match parent.and_then(|g| self.tracks.get_mut(g)) {
                Some(g) if !g.input[0].is_empty() => &mut g.input,
                _ => {
                    for i in 0..frames {
                        left[i] += tl[i];
                        right[i] += tr[i];
                    }
                    continue;
                }
            };
            for i in 0..frames {
                ol[i] += tl[i];
                or[i] += tr[i];
            }
        }

        let (ml, mr) = (&mut left[..frames], &mut right[..frames]);
        let t0 = Instant::now();
        let mut t = t0;
        if self.returns_sleep
            && self.master_can_sleep
            && self.master_quiet >= sleep_after
            && silent(ml, mr)
        {
            // Silent in for long enough: the master chain would only give silence back.
            ml.fill(0.0);
            mr.fill(0.0);
            self.master_quiet = self.master_quiet.saturating_add(frames as u32);
        } else {
            let quiet_in = self.returns_sleep && silent(ml, mr);
            run_chain(
                &project.master.effects,
                &mut self.effects,
                sc,
                ml,
                mr,
                (&mut self.master_fx_cpu[..], meter, &mut t),
            );
            if self.returns_sleep {
                self.master_quiet = if quiet_in && silent(ml, mr) {
                    self.master_quiet.saturating_add(frames as u32)
                } else {
                    0
                };
            }
        }
        let ns = t.duration_since(t0).as_nanos() as f32;
        meter.add(&mut self.master_cpu, ns);
        bridge(
            &mut self.master_last,
            &mut self.master_offset,
            &mut self.master_declick,
            self.declick_decay,
            ml,
            mr,
        );
        crate::channel::apply_mono(project.master.mono, ml, mr);
        let mut fader = self.automation.fader(
            None,
            (project.master.volume_db, 0.0),
            (Default::default(), 0.0),
            start,
            beats_per_frame,
            frames,
        );
        let moving = fader.moving();
        let g = self.master_gain.get_or_insert_with(|| fader.gains(0).0);
        for i in 0..frames {
            let to = fader.gains(i).0;
            if moving {
                *g = to;
            } else {
                *g += self.glide * (to - *g);
            }
            left[i] *= *g;
            right[i] *= *g;
        }
        self.master_level = self.master_level.then(
            Level::measure(&left[..frames], &right[..frames]),
            sub,
            frames,
        );
    }
}

/// One block of every track, each into its own buffer.
struct TrackJob<'a> {
    project: &'a Project,
    tracks: *mut TrackState,
    /// Task `i` renders track `order[i]`.
    order: &'a [u32],
    /// Measure each track's cost: for the order workers take tracks in, and live, for whether
    /// to wake them at all.
    timed: bool,
    sleep_after: u32,
    skip_unheard: bool,
    start: Option<f64>,
    frames: usize,
    beats_per_frame: f64,
    sample_rate: f64,
    /// Set when the block's moving device params are stepped by the tracks (see `render`).
    stepping: Option<&'a Automation>,
}

// SAFETY: each task touches only its own track's state and devices (see `Lane`), and every
// index runs once per block.
unsafe impl Sync for TrackJob<'_> {}

impl Tasks for TrackJob<'_> {
    fn run(&self, i: usize) {
        let t = self.order[i] as usize;
        if self.project.tracks[t].kind == TrackKind::Return {
            return;
        }
        // SAFETY: `order` is a permutation of the track indices and every task runs once per
        // block, so no other task has track `t`.
        let state = unsafe { &mut *self.tracks.add(t) };
        if self.skip_unheard && !state.needed {
            return;
        }
        let t0 = self.timed.then(std::time::Instant::now);
        render_track(
            self.project,
            &self.project.tracks[t],
            state,
            self.start,
            self.frames,
            self.beats_per_frame,
            self.sample_rate,
            self.sleep_after,
            self.stepping,
        );
        if let Some(t0) = t0 {
            let ns = t0.elapsed().as_nanos() as f32;
            state.cost += 0.25 * (ns - state.cost);
        }
    }
}

/// Whether a track depends on no other track this block, so it can render before the ordered
/// pass (see `TrackState::early`).
fn renders_early(track: &studio_core::Track) -> bool {
    matches!(track.kind, TrackKind::Instrument | TrackKind::Audio)
        && track.frozen.is_none()
        && track
            .bus
            .effects
            .iter()
            .all(|d| d.bypass || d.sidechain.is_none())
}

/// Renders an early track's instrument (notes sample-exact), audio clips and effect chain into
/// `state.buf`. Delay compensation, sends and the mix happen in the ordered pass.
#[allow(clippy::too_many_arguments)]
fn render_track(
    project: &Project,
    track: &studio_core::Track,
    state: &mut TrackState,
    start: Option<f64>,
    frames: usize,
    beats_per_frame: f64,
    sample_rate: f64,
    sleep_after: u32,
    stepping: Option<&Automation>,
) {
    let bus = &track.bus;
    let meter = CpuMeter::new(frames, sample_rate);
    let t0 = Instant::now();
    let mut t = t0;
    let asleep = state.asleep(sleep_after);
    let [mut tl, mut tr] = std::mem::take(&mut state.buf);
    tl[..frames].fill(0.0);
    tr[..frames].fill(0.0);
    let mut events = std::mem::take(&mut state.events);
    events.clear();
    if let (Some(start), Some(_)) = (start, state.lane.instrument) {
        schedule_notes(project, state, &mut events, start, frames, beats_per_frame);
    }
    // An instrument with its own sequencer has something to play whenever the transport runs.
    let sequencing = start.is_some()
        && state.lane.instrument.is_some_and(|inst| {
            // SAFETY: see `Lane`.
            unsafe { inst.as_ref() }.sequences()
        });
    let nothing_to_play = events.is_empty() && state.sounding.is_empty() && !sequencing;
    if asleep && nothing_to_play {
        // Its devices were silent and still would be: silence is the output.
        state.quiet_frames = state.quiet_frames.saturating_add(frames as u32);
        state.events = events;
        state.buf = [tl, tr];
        state.devices_idle(meter);
        meter.add(&mut state.cpu, 0.0);
        return;
    }
    // This track's instrument and effects, and the span of the block, when their moving params
    // are stepped (see `render_block`).
    let end = start.map_or(0.0, |s| s + frames as f64 * beats_per_frame);
    let stepping = stepping.zip(start).map(|(a, s)| (a, s, (s, end)));
    let inst_id = track.instrument.as_ref().map(|d| d.id);
    if let Some(inst) = state.lane.instrument {
        // SAFETY: see `Lane`.
        let inst = unsafe { &mut *inst.as_ptr() };
        // Rendered in sub-blocks between events, so timing is sample-exact; with controller
        // lanes playing, also every CONTROL_STEP frames, each starting at its curve's value.
        let curves = start.filter(|_| !state.controls.is_empty());
        // Its moving params, sub-block by sub-block (the instrument's sub-blocks end on them).
        let steps = stepping
            .zip(inst_id)
            .filter(|&((a, _, span), id)| a.device_moves_in(id, span.0, span.1));
        let mut pos = 0;
        let mut next = 0;
        loop {
            if let Some(start) = curves {
                let beat = start + pos as f64 * beats_per_frame;
                let (clips, max_len) = (&state.clips[..], state.max_clip_len);
                update_controls(project, clips, max_len, &mut state.controls, inst, beat);
            }
            if let (Some(((a, s, span), id)), true) = (steps, pos > 0 && pos < frames) {
                if pos % AUTOMATION_STEP == 0 {
                    let beat = s + pos as f64 * beats_per_frame;
                    let prev = beat - AUTOMATION_STEP as f64 * beats_per_frame;
                    a.device_steps(id, span, (prev, beat), |p, v| inst.set_param(p, v));
                    inst.set_position(Some(beat));
                }
            }
            while let Some(e) = events.get(next).filter(|e| e.at <= pos) {
                if e.on {
                    voice_note_on(inst, &mut state.voices, e.pitch, e.velocity);
                } else {
                    voice_note_off(inst, &mut state.voices, e.pitch);
                }
                next += 1;
            }
            if pos >= frames {
                break;
            }
            let mut to = events.get(next).map_or(frames, |e| e.at.min(frames));
            if curves.is_some() {
                to = to.min(pos + CONTROL_STEP);
            }
            if steps.is_some() {
                to = to.min((pos / AUTOMATION_STEP + 1) * AUTOMATION_STEP);
            }
            inst.render(&mut tl[pos..to], &mut tr[pos..to]);
            pos = to;
        }
        meter.add(&mut state.inst_cpu, lap(&mut t));
    }
    // Back in its place whether or not there was an instrument: dropping it here would free
    // (and the next block's events allocate) on the audio thread.
    state.events = events;
    if let Some(start) = start {
        let seconds = project.beats_to_seconds(start);
        for clip in &state.audio {
            clip.render(seconds, sample_rate, &mut tl[..frames], &mut tr[..frames]);
        }
        if !state.audio.is_empty() {
            lap(&mut t);
        }
    }
    crate::strip::apply_input(bus, &mut tl[..frames], &mut tr[..frames]);
    for &(fx, i) in &state.lane.effects {
        // SAFETY: see `Lane`.
        let fx = unsafe { &mut *fx.as_ptr() };
        let moving = bus
            .effects
            .get(i)
            .and_then(|d| stepping.map(|st| (st, d.id)))
            .filter(|&((a, _, span), id)| a.device_moves_in(id, span.0, span.1));
        match moving {
            Some(((a, s, span), id)) => {
                // Sub-blocks, each with the moving params at its start.
                for pos in (0..frames).step_by(AUTOMATION_STEP) {
                    let n = AUTOMATION_STEP.min(frames - pos);
                    if pos > 0 {
                        let beat = s + pos as f64 * beats_per_frame;
                        let prev = beat - AUTOMATION_STEP as f64 * beats_per_frame;
                        a.device_steps(id, span, (prev, beat), |p, v| fx.set_param(p, v));
                        fx.set_position(beat);
                    }
                    let block = pos..pos + n;
                    fx.process(&mut tl[block.clone()], &mut tr[block]);
                }
            }
            None => fx.process(&mut tl[..frames], &mut tr[..frames]),
        }
        let ns = lap(&mut t);
        if let Some(c) = state.fx_cpu.get_mut(i) {
            meter.add(c, ns);
        }
    }
    meter.add(&mut state.cpu, t.duration_since(t0).as_nanos() as f32);
    if state.can_sleep {
        let silent = nothing_to_play
            && tl[..frames].iter().all(|&x| x.abs() <= SILENCE)
            && tr[..frames].iter().all(|&x| x.abs() <= SILENCE);
        state.quiet_frames = if silent {
            state.quiet_frames.saturating_add(frames as u32)
        } else {
            0
        };
    }
    state.buf = [tl, tr];
}

/// How often (in frames) controller curves update while they play: about a millisecond.
const CONTROL_STEP: usize = 64;
/// Room for controllers a snapshot dropped, so they can still go back to rest.
const MAX_CONTROLS_KEPT: usize = 8;

/// Sends each controller of the track its curve's value at song `beat` (the lane of the clip
/// playing there; at rest where none plays), when that differs from what was last sent. Does
/// not allocate.
fn update_controls(
    project: &Project,
    clips: &[ClipIndex],
    max_len: f64,
    controls: &mut [(Controller, f32)],
    inst: &mut dyn Instrument,
    beat: f64,
) {
    let first = clips.partition_point(|c| c.start + max_len < beat);
    for (controller, last) in controls.iter_mut() {
        let mut value = controller.neutral();
        for index in &clips[first..] {
            if index.start > beat {
                break;
            }
            let clip = &project.clips[index.clip];
            if beat >= clip.start + clip.length {
                continue;
            }
            if let Some(l) = clip
                .controllers
                .iter()
                .find(|l| l.controller == *controller)
            {
                value = l.value_at(beat - clip.start);
            }
        }
        if value != *last {
            *last = value;
            send_control(inst, *controller, value);
        }
    }
}

fn send_control(inst: &mut dyn Instrument, controller: Controller, value: f32) {
    match controller {
        Controller::PitchBend => inst.pitch_bend(value),
        Controller::Aftertouch => inst.aftertouch(value),
        Controller::Cc { number: 1 } => inst.mod_wheel(value),
        Controller::Cc { number } => inst.control_change(number, value),
    }
}

/// Puts the track's controllers back at rest (transport stop or seek): the next play sends the
/// curves afresh.
fn rest_controls(t: &mut TrackState) {
    let Some(inst) = t.lane.instrument else {
        return;
    };
    // SAFETY: see `Lane`; the renderer has every track to itself here.
    let inst = unsafe { &mut *inst.as_ptr() };
    for (controller, last) in &mut t.controls {
        if !last.is_nan() && *last != controller.neutral() {
            send_control(inst, *controller, controller.neutral());
        }
        *last = f32::NAN;
    }
}

/// Collects the note-ons of the track's MIDI clips and the note-offs of its sounding notes that
/// fall inside the block, sorted by frame (offs first, so retriggers work).
fn schedule_notes(
    project: &Project,
    state: &mut TrackState,
    events: &mut Vec<Event>,
    start: f64,
    frames: usize,
    beats_per_frame: f64,
) {
    // Blocks own [start, end) shifted half a frame early, so a note exactly on a block boundary
    // lands in exactly one block even when the caller's `start` carries rounding error (an
    // offline render computes each block's start afresh, which can come out a hair after the
    // previous block's end: notes on that boundary were dropped).
    let half = 0.5 * beats_per_frame;
    let (start, end) = (start - half, start + frames as f64 * beats_per_frame - half);
    let frame_of = |beat: f64| (((beat - start) / beats_per_frame) as usize).min(frames - 1);
    let sounding = &mut state.sounding;
    // Clips are by start: skip the ones that ended for sure, stop at the first one after the block.
    let max_len = state.max_clip_len;
    let first = state.clips.partition_point(|c| c.start + max_len < start);
    if std::mem::take(&mut state.chase) {
        // Notes that began before the block and still have at least a frame to go start on its
        // first frame. Their offs are scheduled below like any sounding note's.
        for index in &state.clips[first..] {
            if index.start >= start {
                break;
            }
            let clip = &project.clips[index.clip];
            let ClipContent::Midi { notes } = &clip.content else {
                continue;
            };
            for &i in &index.notes {
                let n = &notes[i as usize];
                if clip.start + n.start >= start {
                    break;
                }
                let off = clip.start + (n.start + n.length).min(clip.length);
                if n.muted || n.start >= clip.length || off <= start + 2.0 * half {
                    continue;
                }
                if events.len() >= MAX_EVENTS - 1 || sounding.len() >= MAX_SOUNDING {
                    break;
                }
                events.push(Event {
                    at: 0,
                    on: true,
                    pitch: n.pitch,
                    velocity: n.velocity,
                });
                sounding.push((n.pitch, off));
            }
        }
    }
    for index in &state.clips[first..] {
        if index.start >= end {
            break;
        }
        let clip = &project.clips[index.clip];
        let ClipContent::Midi { notes } = &clip.content else {
            continue;
        };
        if clip.start + clip.length < start {
            continue;
        }
        let from = index
            .notes
            .partition_point(|&i| clip.start + notes[i as usize].start < start);
        for &i in &index.notes[from..] {
            let n = &notes[i as usize];
            let on = clip.start + n.start;
            if on >= end {
                break;
            }
            if n.muted || n.start >= clip.length {
                continue;
            }
            if events.len() >= MAX_EVENTS - 1 || sounding.len() >= MAX_SOUNDING {
                continue;
            }
            let off = clip.start + (n.start + n.length).min(clip.length);
            events.push(Event {
                at: frame_of(on),
                on: true,
                pitch: n.pitch,
                velocity: n.velocity,
            });
            sounding.push((n.pitch, off));
        }
    }
    sounding.retain(|&(pitch, off)| {
        if off < end && events.len() < MAX_EVENTS {
            events.push(Event {
                at: frame_of(off.max(start)),
                on: false,
                pitch,
                velocity: 0.0,
            });
            false
        } else {
            true
        }
    });
    events.sort_unstable_by_key(|e| (e.at, e.on));
}

/// Runs an effect chain in place. Effects with a sidechain source that listen to a key get that
/// track's key buffer.
/// `cpu`: each effect's CPU meter slot (by its place in `chain`), the block's meter, and the
/// clock, which moves on to the end of the last effect run.
fn run_chain(
    chain: &[Device],
    effects: &mut HashMap<Id, Box<dyn Effect>>,
    sc: &mut Sidechains,
    left: &mut [f32],
    right: &mut [f32],
    (costs, meter, t): (&mut [f32], CpuMeter, &mut Instant),
) {
    let n = left.len().min(right.len());
    for (i, d) in chain.iter().enumerate() {
        if d.bypass {
            continue;
        }
        let Some(fx) = effects.get_mut(&d.id) else {
            continue;
        };
        run_device(d, fx.as_mut(), sc, n, left, right);
        let ns = lap(t);
        if let Some(c) = costs.get_mut(i) {
            meter.add(c, ns);
        }
    }
}

/// One effect on the signal (fed its sidechain key when it takes one), as [`run_chain`] runs it.
fn run_device(
    d: &Device,
    fx: &mut dyn Effect,
    sc: &mut Sidechains,
    n: usize,
    left: &mut [f32],
    right: &mut [f32],
) {
    let key = d
        .sidechain
        .and_then(|t| sc.keys.get(*sc.slots.get(&t)?))
        .filter(|_| fx.accepts_sidechain());
    let Some([kl, kr]) = key else {
        fx.process(left, right);
        return;
    };
    // The key, delayed to line up with the signal here (see `plan_latency`).
    let [sl, sr] = &mut sc.scratch;
    match sc.consumers.get(&d.id) {
        Some(&c) if sl.len() >= n && sr.len() >= n => {
            sl[..n].copy_from_slice(&kl[..n]);
            sr[..n].copy_from_slice(&kr[..n]);
            sc.lines[c].process(sc.delays[c], &mut sl[..n], &mut sr[..n]);
            fx.process_sidechain(left, right, &sl[..n], &sr[..n]);
        }
        _ => fx.process_sidechain(left, right, &kl[..n], &kr[..n]),
    }
}

/// Carries a chain's CPU meters over to the next snapshot by device id (off the audio thread's
/// hot path, but in [`Renderer::apply`]: no allocation). Bypassed effects start again from 0.
fn carry_cpu(new: &[Device], new_cpu: &mut [f32], old: &[Device], old_cpu: &[f32]) {
    for (d, c) in new.iter().zip(new_cpu) {
        if d.bypass {
            continue;
        }
        if let Some(j) = old.iter().position(|o| o.id == d.id) {
            *c = old_cpu.get(j).copied().unwrap_or(0.0);
        }
    }
}

/// Keeps a sidechain source's post-effects, pre-fader block for the effects it keys.
fn store_key(keys: &mut [[Vec<f32>; 2]], slot: Option<usize>, left: &[f32], right: &[f32]) {
    if let Some([kl, kr]) = slot.and_then(|s| keys.get_mut(s)) {
        kl[..left.len()].copy_from_slice(left);
        kr[..right.len()].copy_from_slice(right);
    }
}

/// One track's sends for one block: their gains, automated or not.
struct Sends<'a> {
    automation: &'a Automation,
    /// The track's index in the project.
    track: usize,
    /// `None`: transport stopped, so each send plays its own level.
    start: Option<f64>,
    beats_per_frame: f64,
    frames: usize,
}

/// Adds a track's pre- or post-fader sends into the return buffers, each delayed to line up
/// with the rest of what reaches its return (the track's output is `lat_out` late).
#[allow(clippy::too_many_arguments)]
fn add_sends(
    state: &mut TrackState,
    sc: &mut Sidechains,
    lat_out: usize,
    post: usize,
    pre_fader: bool,
    returns: &mut [[Vec<f32>; 2]],
    tl: &[f32],
    tr: &[f32],
    ctx: &Sends,
) {
    let frames = ctx.frames;
    let [sl, sr] = &mut sc.scratch;
    if sl.len() < frames || sr.len() < frames {
        return;
    }
    for (s, line) in state.sends.iter().zip(&mut state.send_lines) {
        if s.pre_fader != pre_fader {
            continue;
        }
        let Some([rl, rr]) = returns.get_mut(s.slot) else {
            continue;
        };
        let delay = sc
            .lat_in
            .get(s.target)
            .map_or(0, |l| l.saturating_sub(lat_out));
        let delay = (delay + post).min(MAX_COMPENSATION - 1);
        sl[..frames].copy_from_slice(&tl[..frames]);
        sr[..frames].copy_from_slice(&tr[..frames]);
        line.process(delay, &mut sl[..frames], &mut sr[..frames]);
        let mut g = ctx.automation.send(
            ctx.track,
            s.target_id,
            s.gain,
            ctx.start,
            ctx.beats_per_frame,
            frames,
        );
        match g.fixed() {
            Some(g) => {
                for i in 0..frames {
                    rl[i] += sl[i] * g;
                    rr[i] += sr[i] * g;
                }
            }
            None => {
                for i in 0..frames {
                    let g = g.gain(i);
                    rl[i] += sl[i] * g;
                    rr[i] += sr[i] * g;
                }
            }
        }
    }
}

/// Applies a block of fader gains: while a lane moves, exactly its gain at each frame; otherwise
/// a glide from the gains last applied (`gain`) to the fader's, so a fader or pan edit made while
/// playing ramps instead of stepping. Leaves `gain` at the last frame's gains.
fn apply_fader(
    fader: &mut crate::clip_envelopes::ClipFader<'_>,
    gain: &mut Option<(f32, f32)>,
    glide: f32,
    l: &mut [f32],
    r: &mut [f32],
) {
    let moving = fader.moving();
    let g = gain.get_or_insert_with(|| fader.gains(0));
    for i in 0..l.len() {
        let t = fader.gains(i);
        if moving {
            *g = t;
        } else {
            g.0 += glide * (t.0 - g.0);
            g.1 += glide * (t.1 - g.1);
        }
        l[i] *= g.0;
        r[i] *= g.1;
    }
}

/// Whether a track's sound goes through the same devices (its instrument, then its active
/// effects in order) in both projects. No allocation: it runs on the audio thread.
fn same_chain(a: &Project, b: &Project, track: Id) -> bool {
    let (Some(ta), Some(tb)) = (
        a.tracks.iter().find(|t| t.id == track),
        b.tracks.iter().find(|t| t.id == track),
    ) else {
        return false;
    };
    ta.instrument.as_ref().map(|d| d.id) == tb.instrument.as_ref().map(|d| d.id)
        && ta
            .bus
            .effects
            .iter()
            .filter(|d| !d.bypass)
            .map(|d| d.id)
            .eq(tb.bus.effects.iter().filter(|d| !d.bypass).map(|d| d.id))
}

/// Bridges a step in a track's own output where its chain changed (see
/// [`TrackState::offset`]), and remembers the block's last frame.
fn bridge_step(state: &mut TrackState, decay: f32, l: &mut [f32], r: &mut [f32]) {
    bridge(
        &mut state.last,
        &mut state.offset,
        &mut state.declick,
        decay,
        l,
        r,
    );
}

/// The step bridge itself: on `pending`, the offset takes the block from `last` to where it
/// starts; the offset decays by `decay` a sample, and `last` keeps the block's last frame.
fn bridge(
    last: &mut [f32; 2],
    offset: &mut [f32; 2],
    pending: &mut bool,
    decay: f32,
    l: &mut [f32],
    r: &mut [f32],
) {
    let (Some(&l0), Some(&r0)) = (l.first(), r.first()) else {
        return;
    };
    if std::mem::take(pending) {
        *offset = [last[0] - l0, last[1] - r0];
    }
    if *offset != [0.0; 2] {
        for (x, y) in l.iter_mut().zip(r.iter_mut()) {
            *x += offset[0];
            *y += offset[1];
            offset[0] *= decay;
            offset[1] *= decay;
        }
        if offset[0].abs() < 1e-7 && offset[1].abs() < 1e-7 {
            *offset = [0.0; 2];
        }
    }
    *last = [l[l.len() - 1], r[r.len() - 1]];
}

/// Fades the block in or out (`on`), linearly by `step` a sample, from where `heard` was.
fn fade_heard(heard: &mut f32, on: bool, step: f32, l: &mut [f32], r: &mut [f32]) {
    let target = if on { 1.0 } else { 0.0 };
    if *heard == target {
        if !on {
            l.fill(0.0);
            r.fill(0.0);
        }
        return;
    }
    for (x, y) in l.iter_mut().zip(r.iter_mut()) {
        *heard = if on {
            (*heard + step).min(1.0)
        } else {
            (*heard - step).max(0.0)
        };
        *x *= *heard;
        *y *= *heard;
    }
}

/// Works out this block's delay compensation into `sc` and returns the latency at the master's
/// input. Every summing point (a group's input, a return's input, the master, an effect's
/// sidechain input) lines up with the slowest path that reaches it: each track's output, each
/// send and each key is delayed by how much earlier it arrives than that. A key that arrives
/// later than the signal it keys holds that track's input back instead. Device latencies are
/// read afresh every block, so a latency that changes keeps everything aligned. Also returns
/// the master chain's own latency. A frozen track's devices do not run, so they add none (its
/// audio was bounced on the beat). Does not allocate.
fn plan_latency(
    sample_rate: f32,
    project: &Project,
    tracks: &[TrackState],
    instruments: &HashMap<Id, Box<dyn Instrument>>,
    effects: &HashMap<Id, Box<dyn Effect>>,
    sc: &mut Sidechains,
) -> (usize, usize) {
    let cap = MAX_COMPENSATION - 1;
    let n = project.tracks.len().min(tracks.len()).min(sc.lat_in.len());
    sc.lat_in.fill(0);
    sc.lat_out.fill(0);
    sc.lat_done.fill(false);
    sc.post.fill(0);
    // Walks a chain: sets the latency before each keyed effect, and returns the chain's own
    // latency and the input latency its keys need.
    let walk = |chain: &[Device], start: usize, sc: &mut Sidechains| {
        let (mut at, mut need) = (start, 0);
        for d in chain.iter().filter(|d| !d.bypass) {
            let Some(fx) = effects.get(&d.id) else {
                continue;
            };
            if let Some(&c) = d.sidechain.and(sc.consumers.get(&d.id)) {
                sc.pre[c] = at;
                let src = sc.consumer_src[c];
                if sc.lat_done.get(src) == Some(&true) {
                    need = need.max(sc.lat_out[src].saturating_sub(at));
                }
            }
            at += fx.latency();
        }
        (at, need)
    };
    let mut master = 0;
    for oi in 0..sc.order.len() {
        let i = sc.order[oi];
        if i >= n {
            continue;
        }
        let t = &project.tracks[i];
        let frozen = t.frozen.is_some();
        let instrument = match t.kind {
            _ if frozen => 0,
            TrackKind::Instrument => t
                .instrument
                .as_ref()
                .and_then(|d| instruments.get(&d.id))
                .map_or(0, |d| d.latency()),
            _ => 0,
        };
        let (chain, need) = match frozen {
            true => (0, 0),
            false => walk(&t.bus.effects, instrument, sc),
        };
        // A track delay: a negative one is reported as latency (the rest wait for it), a
        // positive one delays everything that leaves the track.
        let nudge = (t.bus.delay_ms * 0.001 * sample_rate).round();
        let (early, late) = match nudge {
            n if n < 0.0 => ((-n as usize).min(cap), 0),
            n if n > 0.0 => (0, (n as usize).min(cap)),
            _ => (0, 0),
        };
        if let Some(p) = sc.post.get_mut(i) {
            *p = late;
        }
        let input = sc.lat_in[i].max(need).min(cap);
        let out = (input + chain + early).min(cap);
        sc.lat_in[i] = input;
        sc.lat_out[i] = out;
        sc.lat_done[i] = true;
        let state = &tracks[i];
        if state.return_slot.is_some() {
            master = master.max(out);
            continue;
        }
        match state
            .parent
            .filter(|&g| tracks.get(g).is_some_and(|g| !g.input[0].is_empty()))
        {
            Some(g) if g < n => sc.lat_in[g] = sc.lat_in[g].max(out),
            _ => master = master.max(out),
        }
        for s in &state.sends {
            if s.target < n {
                sc.lat_in[s.target] = sc.lat_in[s.target].max(out);
            }
        }
    }
    let (master_chain, need) = walk(&project.master.effects, 0, sc);
    let master = master.max(need).min(cap);
    for c in 0..sc.consumer_ids.len() {
        let base = match sc.consumer_node[c] {
            MASTER => master,
            node => sc.lat_in.get(node).copied().unwrap_or(0),
        };
        let src = sc.lat_out.get(sc.consumer_src[c]).copied().unwrap_or(0);
        let post = sc.post.get(sc.consumer_src[c]).copied().unwrap_or(0);
        sc.delays[c] = ((base + sc.pre[c]).saturating_sub(src) + post).min(cap);
    }
    (master, master_chain)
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

    /// A track playing a chord on `synth` through `effect`: (track, instrument, effect).
    fn chord_through(s: &mut Session, synth: &str, effect: &str) -> (Id, Id, Id) {
        let t = run(
            s,
            Command::AddTrack {
                name: synth.into(),
                kind: TrackKind::Instrument,
                color: None,
                index: None,
            },
        )[0];
        let inst = run(
            s,
            Command::SetInstrument {
                track: t,
                kind: synth.into(),
                name: None,
            },
        )[0];
        let fx = run(
            s,
            Command::AddEffect {
                track: Some(t),
                kind: effect.into(),
                index: None,
                name: None,
            },
        )[0];
        let c = run(
            s,
            Command::AddMidiClip {
                track: t,
                start: 0.0,
                length: 4.0,
                name: None,
            },
        )[0];
        let notes = [48, 55, 60, 64, 67, 72]
            .map(|pitch| NoteSpec {
                pitch,
                start: 0.0,
                length: 4.0,
                velocity: 0.8,
            })
            .to_vec();
        run(s, Command::AddNotes { clip: c, notes });
        (t, inst, fx)
    }

    #[test]
    fn heavier_devices_read_a_higher_cpu_share() {
        let mut s = Session::new(Project::default());
        let (heavy_t, heavy_i, heavy_fx) = chord_through(&mut s, "synth.additive", "fx.hall");
        let (light_t, light_i, light_fx) = chord_through(&mut s, "synth.amiga", "fx.utility");
        let master_fx = run(
            &mut s,
            Command::AddEffect {
                track: None,
                kind: "fx.glue".into(),
                index: None,
                name: None,
            },
        )[0];
        let mut sy = Syncer::new(48_000.0);
        let mut r = Renderer::new(48_000.0);
        drop(r.apply(sy.prepare(s.project())));
        let (mut l, mut rr) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
        let bpf = s.project().tempo_bpm / 60.0 / 48_000.0;
        // Half a second, past the meters' smoothing.
        for b in 0..94 {
            l.fill(0.0);
            rr.fill(0.0);
            r.render_block((b * BLOCK) as f64 * bpf, &mut l, &mut rr);
        }
        let dev: HashMap<Id, f32> = r.device_cpu().collect();
        let trk: HashMap<Id, f32> = r.track_cpu().collect();
        assert!(dev[&heavy_i] > 2.0 * dev[&light_i], "{dev:?}");
        assert!(dev[&heavy_fx] > 2.0 * dev[&light_fx], "{dev:?}");
        assert!(trk[&heavy_t] > 2.0 * trk[&light_t], "{trk:?}");
        // A track's total covers its devices; the master chain is measured too.
        assert!(
            trk[&heavy_t] >= 0.9 * (dev[&heavy_i] + dev[&heavy_fx]),
            "{trk:?} {dev:?}"
        );
        assert!(dev[&master_fx] > 0.0 && r.master_cpu() >= 0.9 * dev[&master_fx]);
        assert!(dev.values().all(|c| c.is_finite() && *c >= 0.0));

        // An edit elsewhere keeps the meters where they were; a bypassed effect reads 0.
        run(
            &mut s,
            Command::SetBypass {
                device: light_fx,
                bypass: true,
            },
        );
        drop(r.apply(sy.prepare(s.project())));
        let after: HashMap<Id, f32> = r.device_cpu().collect();
        assert_eq!(after[&heavy_fx], dev[&heavy_fx]);
        assert_eq!(after[&light_fx], 0.0);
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

    #[test]
    fn params_past_their_range_are_clamped() {
        let info = studio_synths::create("synth.basic", 48_000.0)
            .unwrap()
            .info();
        let past = |s: &mut Session, d: Id, scale: f32| {
            let params = info
                .params
                .iter()
                .map(|p| {
                    (
                        p.id.to_string(),
                        p.max + (p.max - p.min).abs() * scale + 10.0,
                    )
                })
                .collect();
            run(s, Command::SetParams { device: d, params });
        };
        let bpf = 120.0 / 60.0 / 48_000.0;
        let peak = |r: &mut Renderer| {
            (0..40)
                .map(|i| block(r, (i * BLOCK) as f64 * bpf))
                .fold(0f32, f32::max)
        };
        // Set before the device is made, and changed on a device that plays.
        let (mut s, _, d) = held_note();
        past(&mut s, d, 10.0);
        let mut sy = Syncer::new(48_000.0);
        let mut r = Renderer::new(48_000.0);
        drop(r.apply(sy.prepare(s.project())));
        let first = peak(&mut r);
        assert!(first.is_finite() && first < 4.0, "{first}");
        past(&mut s, d, 100.0);
        drop(r.apply(sy.prepare(s.project())));
        let live = peak(&mut r);
        assert!(live.is_finite() && live < 4.0, "{live}");
    }

    #[test]
    fn a_muted_note_makes_no_sound() {
        let bpf = 120.0 / 60.0 / 48_000.0;
        // From the start (the main loop) and from beat 4, inside the note (the chase).
        let peak = |s: &Session, from: f64| {
            let mut sy = Syncer::new(48_000.0);
            let mut r = Renderer::new(48_000.0);
            drop(r.apply(sy.prepare(s.project())));
            (0..20)
                .map(|i| block(&mut r, from + (i * BLOCK) as f64 * bpf))
                .fold(0f32, f32::max)
        };
        let (mut s, _, _) = held_note();
        assert!(peak(&s, 0.0) > 0.01, "the note plays");
        assert!(peak(&s, 4.0) > 0.01, "the note is chased");
        let (clip, note) = match &s.project().clips[0].content {
            ClipContent::Midi { notes } => (s.project().clips[0].id, notes[0].id),
            _ => unreachable!(),
        };
        run(
            &mut s,
            Command::SetNotesMuted {
                clip,
                notes: vec![note],
                muted: true,
            },
        );
        assert_eq!(peak(&s, 0.0), 0.0, "muted from the start");
        assert_eq!(peak(&s, 4.0), 0.0, "muted when chased");
    }

    fn block(r: &mut Renderer, beats: f64) -> f32 {
        let (mut l, mut rr) = ([0f32; BLOCK], [0f32; BLOCK]);
        r.render_block(beats, &mut l, &mut rr);
        l.iter().fold(0f32, |m, x| m.max(x.abs()))
    }

    /// The scan the note index replaced: every clip of the track, every note.
    fn reference_events(
        project: &Project,
        track: Id,
        sounding: &mut Vec<(u8, f64)>,
        start: f64,
        frames: usize,
        bpf: f64,
    ) -> Vec<(usize, bool, u8)> {
        let half = 0.5 * bpf;
        let (start, end) = (start - half, start + frames as f64 * bpf - half);
        let mut out = Vec::new();
        for clip in project.clips.iter().filter(|c| c.track == track) {
            let ClipContent::Midi { notes } = &clip.content else {
                continue;
            };
            if clip.start >= end || clip.start + clip.length < start {
                continue;
            }
            for n in notes {
                let on = clip.start + n.start;
                if n.muted || n.start >= clip.length || on < start || on >= end {
                    continue;
                }
                let at = ((on - start) / bpf) as usize;
                out.push((at.min(frames - 1), true, n.pitch));
                sounding.push((n.pitch, clip.start + (n.start + n.length).min(clip.length)));
            }
        }
        sounding.retain(|&(pitch, off)| {
            if off < end {
                let at = ((off - start).max(0.0) / bpf) as usize;
                out.push((at.min(frames - 1), false, pitch));
                false
            } else {
                true
            }
        });
        out.sort_unstable_by_key(|e| (e.0, e.1, e.2));
        out
    }

    #[test]
    fn note_index_schedules_what_a_full_scan_would() {
        let (mut s, t, _) = held_note();
        // Overlapping clips of different lengths, notes out of order, one past its clip's end.
        for (k, (start, length)) in [(0.0, 3.0), (1.5, 0.75), (2.0, 8.0), (9.0, 1.0)]
            .into_iter()
            .enumerate()
        {
            let c = run(
                &mut s,
                Command::AddMidiClip {
                    track: t,
                    start,
                    length,
                    name: None,
                },
            )[0];
            let notes = (0..23)
                .rev()
                .map(|i| NoteSpec {
                    pitch: 40 + ((i * 7 + k) % 30) as u8,
                    start: (i as f64 * 0.37) % (length + 0.5),
                    length: 0.1 + (i % 4) as f64 * 0.3,
                    velocity: 0.8,
                })
                .collect();
            run(&mut s, Command::AddNotes { clip: c, notes });
        }
        let project = s.project().clone();
        let mut states = TrackState::for_project(&project);
        let state = &mut states[0];
        let mut reference = Vec::new();
        let mut events = Vec::with_capacity(MAX_EVENTS);
        let bpf = 120.0 / 60.0 / 48_000.0;
        let mut total = 0;
        for b in 0..1200 {
            let frames = if b % 5 == 2 { 100 } else { BLOCK };
            let start = b as f64 * BLOCK as f64 * bpf;
            events.clear();
            schedule_notes(&project, state, &mut events, start, frames, bpf);
            let mut got: Vec<_> = events.iter().map(|e| (e.at, e.on, e.pitch)).collect();
            got.sort_unstable();
            let want = reference_events(&project, t, &mut reference, start, frames, bpf);
            assert_eq!(got, want, "block {b}");
            total += got.len();
        }
        assert!(total > 100, "{total} events");
    }

    #[test]
    fn the_pitch_wheel_bends_a_live_note() {
        let (mut s, t, _) = held_note();
        run(
            &mut s,
            Command::SetInstrument {
                track: t,
                kind: "synth.poly".into(),
                name: None,
            },
        );
        let mut sy = Syncer::new(48_000.0);
        let mut r = Renderer::new(48_000.0);
        drop(r.apply(sy.prepare(s.project())));
        // Rising zero crossings of the idle (transport stopped) render over `blocks` blocks.
        let crossings = |r: &mut Renderer, blocks: usize| {
            let (mut n, mut last) = (0, 0f32);
            for _ in 0..blocks {
                let (mut l, mut rr) = ([0f32; BLOCK], [0f32; BLOCK]);
                r.render_idle(&mut l, &mut rr);
                for x in l {
                    if last < 0.0 && x >= 0.0 {
                        n += 1;
                    }
                    last = x;
                }
            }
            n
        };
        r.note_on(t, 45, 1.0);
        crossings(&mut r, 20);
        let straight = crossings(&mut r, 100) as f32;
        // Full bend up, two semitones by default: about 12% faster.
        r.pitch_bend(t, 1.0);
        r.mod_wheel(t, 0.0);
        crossings(&mut r, 20);
        let bent = crossings(&mut r, 100) as f32;
        let ratio = bent / straight;
        assert!(
            (ratio - 1.122).abs() < 0.03,
            "{bent} / {straight} = {ratio}"
        );
    }

    /// Rising zero crossings of `blocks` played blocks from beat 0, after `skip` blocks.
    fn played_crossings(s: &Session, skip: usize, blocks: usize) -> usize {
        let mut sy = Syncer::new(48_000.0);
        let mut r = Renderer::new(48_000.0);
        drop(r.apply(sy.prepare(s.project())));
        let bpf = s.project().tempo_bpm / 60.0 / 48_000.0;
        let (mut n, mut last) = (0, 0f32);
        for b in 0..skip + blocks {
            let (mut l, mut rr) = ([0f32; BLOCK], [0f32; BLOCK]);
            r.render_block((b * BLOCK) as f64 * bpf, &mut l, &mut rr);
            for x in l {
                if b >= skip && last < 0.0 && x >= 0.0 {
                    n += 1;
                }
                last = x;
            }
        }
        n
    }

    #[test]
    fn a_clip_pitch_bend_lane_bends_its_notes_and_rests_on_stop() {
        let (mut s, t, _) = held_note();
        run(
            &mut s,
            Command::SetInstrument {
                track: t,
                kind: "synth.poly".into(),
                name: None,
            },
        );
        let clip = s.project().clips[0].id;
        run(
            &mut s,
            Command::SetNotes {
                clip,
                notes: vec![NoteSpec {
                    pitch: 45,
                    start: 0.0,
                    length: 16.0,
                    velocity: 1.0,
                }],
            },
        );
        let straight = played_crossings(&s, 20, 100) as f32;
        run(
            &mut s,
            Command::SetControllerLane {
                clip,
                controller: Controller::PitchBend,
                points: vec![studio_core::ControlPoint {
                    beat: 0.0,
                    value: 1.0,
                }],
            },
        );
        let bent = played_crossings(&s, 20, 100) as f32;
        let ratio = bent / straight;
        assert!(
            (ratio - 1.122).abs() < 0.03,
            "{bent} / {straight} = {ratio}"
        );

        // A stop puts the wheel back: a live note then sounds unbent.
        let mut sy = Syncer::new(48_000.0);
        let mut r = Renderer::new(48_000.0);
        drop(r.apply(sy.prepare(s.project())));
        block(&mut r, 0.0);
        assert!(r.tracks[0].controls[0].1 == 1.0);
        r.panic();
        assert!(r.tracks[0].controls[0].1.is_nan());
    }

    #[test]
    fn playing_from_inside_a_note_starts_it() {
        let (mut s, _, d) = held_note();
        let mut sy = Syncer::new(48_000.0);
        let mut r = Renderer::new(48_000.0);
        drop(r.apply(sy.prepare(s.project())));
        let bpf = 120.0 / 60.0 / 48_000.0;
        // From beat 4 of a note held over beats 0..16: it sounds at once.
        let peak = (0..8)
            .map(|i| block(&mut r, 4.0 + (i * BLOCK) as f64 * bpf))
            .fold(0f32, f32::max);
        assert!(peak > 0.01, "{peak}");
        assert_eq!(r.tracks[0].sounding.len(), 1);
        // An edit while it plays does not start it a second time.
        run(
            &mut s,
            Command::SetParam {
                device: d,
                param: "gain".into(),
                value: -6.0,
            },
        );
        drop(r.apply(sy.prepare(s.project())));
        block(&mut r, 4.0 + (8 * BLOCK) as f64 * bpf);
        assert_eq!(r.tracks[0].sounding.len(), 1);
        // A seek after the note's end chases nothing; one onto its last beat does.
        r.release_notes();
        block(&mut r, 16.0);
        assert!(r.tracks[0].sounding.is_empty());
        r.release_notes();
        block(&mut r, 15.0);
        assert_eq!(r.tracks[0].sounding.len(), 1);
    }

    /// Renders `seconds` of `s`'s project from beat 0; returns the left channel and the
    /// renderer.
    fn render_seconds(s: &Session, seconds: f64) -> (Vec<f32>, Renderer) {
        let mut r = Renderer::new(48_000.0);
        drop(r.apply(Syncer::new(48_000.0).prepare(s.project())));
        let bpf = s.project().tempo_bpm / 60.0 / 48_000.0;
        let mut out = Vec::new();
        let blocks = (seconds * 48_000.0 / BLOCK as f64) as usize;
        for b in 0..blocks {
            let (mut l, mut rr) = ([0f32; BLOCK], [0f32; BLOCK]);
            r.render_block((b * BLOCK) as f64 * bpf, &mut l, &mut rr);
            out.extend_from_slice(&l);
        }
        (out, r)
    }

    /// Two copies of [`held_note`]'s track, so a block has two tracks with work.
    fn two_held_notes() -> Session {
        let (mut s, t, _) = held_note();
        run(
            &mut s,
            Command::DuplicateTrack {
                track: t,
                name: None,
            },
        );
        s
    }

    fn blocks(r: &mut Renderer, s: &Session, from: usize, count: usize) -> Vec<f32> {
        let bpf = s.project().tempo_bpm / 60.0 / 48_000.0;
        let mut out = Vec::new();
        for b in from..from + count {
            let (mut l, mut rr) = ([0f32; BLOCK], [0f32; BLOCK]);
            r.render_block((b * BLOCK) as f64 * bpf, &mut l, &mut rr);
            out.extend_from_slice(&l);
        }
        out
    }

    #[test]
    fn live_light_blocks_stay_on_the_audio_thread_and_heavy_ones_fan_out() {
        let s = two_held_notes();
        let budget = BLOCK as f32 / 48_000.0 * 1e9;
        let mut live = Renderer::new(48_000.0);
        live.set_realtime_threads(2);
        drop(live.apply(Syncer::new(48_000.0).prepare(s.project())));
        let mut offline = Renderer::new(48_000.0);
        offline.set_threads(2);
        drop(offline.apply(Syncer::new(48_000.0).prepare(s.project())));
        let mut serial = Renderer::new(48_000.0);
        drop(serial.apply(Syncer::new(48_000.0).prepare(s.project())));

        // Two basic synths are far below the threshold: live renders them in turn.
        let a = blocks(&mut live, &s, 0, 20);
        assert!(!live.fanned_out());
        let b = blocks(&mut offline, &s, 0, 20);
        assert!(offline.fanned_out(), "offline always fans out");
        // Tracks that cost most of the block (as measured) fan out, with hysteresis.
        let heavy = |r: &mut Renderer, share: f32| {
            for t in &mut r.tracks {
                t.cost = share * budget / 2.0;
            }
        };
        heavy(&mut live, 0.6);
        blocks(&mut live, &s, 20, 1);
        assert!(live.fanned_out());
        heavy(&mut live, (FAN_OUT_SHARE + FAN_IN_SHARE) as f32 / 2.0);
        blocks(&mut live, &s, 21, 1);
        assert!(
            live.fanned_out(),
            "between the thresholds it stays fanned out"
        );
        // The cost is measured again every block: two basic synths fall back to serial.
        blocks(&mut live, &s, 22, 40);
        assert!(!live.fanned_out());
        // Whoever renders, the output is the same.
        let c = blocks(&mut serial, &s, 0, 20);
        assert_eq!(a, c);
        assert_eq!(b, c);
    }

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0f32, |m, v| m.max(v.abs()))
    }

    #[test]
    fn returns_sleep_only_while_the_live_knob_is_on() {
        let (s, _t, ret) = with_return(0.0, false);
        let mut r = Renderer::new(48_000.0);
        drop(r.apply(Syncer::new(48_000.0).prepare(s.project())));
        let sleep_after = (SLEEP_AFTER_SECONDS * 48_000.0) as u32;
        let slot = r.tracks.iter().position(|x| x.id == ret).unwrap();
        let stopped = |r: &mut Renderer, seconds: usize| {
            for _ in 0..(seconds * 48_000 / BLOCK) {
                let (mut l, mut rr) = ([0f32; BLOCK], [0f32; BLOCK]);
                r.render_idle(&mut l, &mut rr);
            }
        };
        stopped(&mut r, 12);
        assert!(!r.tracks[slot].asleep(sleep_after), "off by default");
        assert_eq!(
            r.master_quiet, 0,
            "the master counts only while the knob is on"
        );
        r.set_returns_sleep(true);
        stopped(&mut r, 12);
        assert!(r.tracks[slot].asleep(sleep_after), "the return sleeps");
        assert!(r.master_quiet >= sleep_after, "the master sleeps");
        r.set_returns_sleep(false);
        assert_eq!(r.master_quiet, 0);
    }

    #[test]
    fn a_switch_restarts_the_silence_count_of_returns() {
        let (s, _t, ret) = with_return(0.0, false);
        let mut r = Renderer::new(48_000.0);
        drop(r.apply(Syncer::new(48_000.0).prepare(s.project())));
        let sleep_after = (SLEEP_AFTER_SECONDS * 48_000.0) as u32;
        let slot = r.tracks.iter().position(|x| x.id == ret).unwrap();
        let stopped = |r: &mut Renderer, seconds: usize| {
            for _ in 0..(seconds * 48_000 / BLOCK) {
                let (mut l, mut rr) = ([0f32; BLOCK], [0f32; BLOCK]);
                r.render_idle(&mut l, &mut rr);
            }
        };
        r.set_returns_sleep(true);
        stopped(&mut r, 12);
        assert!(r.tracks[slot].asleep(sleep_after));
        // Off, then on again: the old silence does not count, so the return is awake at once.
        r.set_returns_sleep(false);
        r.set_returns_sleep(true);
        assert!(!r.tracks[slot].asleep(sleep_after), "the count restarts");
        assert_eq!(r.master_quiet, 0);
    }

    #[test]
    fn a_silent_track_sleeps_and_wakes_for_its_next_note() {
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
        run(
            &mut s,
            Command::SetInstrument {
                track: t,
                kind: "synth.basic".into(),
                name: None,
            },
        );
        let c = run(
            &mut s,
            Command::AddMidiClip {
                track: t,
                start: 0.0,
                length: 64.0,
                name: None,
            },
        )[0];
        // A note at 0 s and one at 25 s (120 bpm), silence in between.
        let notes = [0.0, 50.0]
            .map(|start| NoteSpec {
                pitch: 57,
                start,
                length: 1.0,
                velocity: 1.0,
            })
            .to_vec();
        run(&mut s, Command::AddNotes { clip: c, notes });
        let (out, r) = render_seconds(&s, 24.0);
        let sleep_after = (SLEEP_AFTER_SECONDS * 48_000.0) as u32;
        assert!(
            r.tracks[0].asleep(sleep_after),
            "asleep after 23 s of silence"
        );
        assert!(peak(&out[..24_000]) > 0.05);
        assert_eq!(peak(&out[48_000..]), 0.0);

        let (out, r) = render_seconds(&s, 26.5);
        let second = peak(&out[25 * 48_000..]);
        assert!(
            (second - peak(&out[..24_000])).abs() < 0.01,
            "same note: {second}"
        );
        assert!(!r.tracks[0].asleep(sleep_after));
        // A live note wakes it too.
        let (_, mut r) = render_seconds(&s, 24.0);
        r.note_on(t, 60, 1.0);
        assert!(!r.tracks[0].asleep(sleep_after));
        assert!(block(&mut r, 48.5) > 0.01);
    }

    #[test]
    fn long_delay_echoes_are_not_cut_by_sleeping() {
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
        run(
            &mut s,
            Command::SetInstrument {
                track: t,
                kind: "synth.basic".into(),
                name: None,
            },
        );
        let fx = run(
            &mut s,
            Command::AddEffect {
                track: Some(t),
                kind: "fx.delay".into(),
                index: None,
                name: None,
            },
        )[0];
        for (param, value) in [("sync", 0.0), ("time", 4_000.0), ("feedback", 0.7)] {
            run(
                &mut s,
                Command::SetParam {
                    device: fx,
                    param: param.into(),
                    value,
                },
            );
        }
        let c = run(
            &mut s,
            Command::AddMidiClip {
                track: t,
                start: 0.0,
                length: 1.0,
                name: None,
            },
        )[0];
        let notes = vec![NoteSpec {
            pitch: 57,
            start: 0.0,
            length: 0.25,
            velocity: 1.0,
        }];
        run(&mut s, Command::AddNotes { clip: c, notes });
        let (out, _) = render_seconds(&s, 13.0);
        // Echoes at 4, 8 and 12 s, with about 3.5 s of silence before each.
        for k in [4, 8, 12] {
            let echo = peak(&out[k * 48_000..k * 48_000 + 24_000]);
            assert!(echo > 1e-3, "echo at {k} s: {echo}");
        }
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
        let (id, level) = r.track_levels().next().unwrap();
        assert_eq!(id, t);
        assert!(level.peak[0] > level.rms[0] && level.rms[0] > 0.0);
        assert!(r.master_level().peak[0] > 0.01);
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
    fn new_effect_data_means_a_fresh_instance() {
        let (mut s, t, _) = held_note();
        let fx = run(
            &mut s,
            Command::AddEffect {
                track: Some(t),
                kind: "fx.bitcrush".into(),
                index: None,
                name: None,
            },
        )[0];
        let mut sy = Syncer::new(48_000.0);
        let mut r = Renderer::new(48_000.0);
        drop(r.apply(sy.prepare(s.project())));
        run(
            &mut s,
            Command::SetDeviceData {
                device: fx,
                key: "plugin_state".into(),
                value: "AAAA".into(),
            },
        );
        let p = sy.prepare(s.project());
        assert_eq!(p.effects.len(), 1);
        assert!(p.keep_effects.is_empty());
        drop(r.apply(p));
        let p = sy.prepare(s.project());
        assert_eq!(p.keep_effects, vec![fx], "unchanged data: kept");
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

    /// [`held_note`] plus a return track (no effects) the note's track sends to.
    fn with_return(level_db: f32, pre_fader: bool) -> (Session, Id, Id) {
        let (mut s, t, _) = held_note();
        let ret = run(
            &mut s,
            Command::AddTrack {
                name: "Return".into(),
                kind: TrackKind::Return,
                color: None,
                index: None,
            },
        )[0];
        run(
            &mut s,
            Command::SetSend {
                track: t,
                target: ret,
                level_db,
                pre_fader,
            },
        );
        (s, t, ret)
    }

    /// Renders a few blocks of the note; returns the peaks of `track`, `ret` and the master.
    fn peaks(s: &Session, track: Id, ret: Id) -> (f32, f32, f32) {
        let mut sy = Syncer::new(48_000.0);
        let mut r = Renderer::new(48_000.0);
        drop(r.apply(sy.prepare(s.project())));
        let bpf = 120.0 / 60.0 / 48_000.0;
        for i in 0..20 {
            block(&mut r, i as f64 * BLOCK as f64 * bpf);
        }
        let level = |id| {
            r.track_levels()
                .find(|(t, _)| *t == id)
                .map_or(0.0, |(_, l)| l.peak[0])
        };
        (level(track), level(ret), r.master_level().peak[0])
    }

    #[test]
    fn a_send_at_unity_to_an_empty_return_doubles_the_track_on_master() {
        let (s, t, ret) = with_return(0.0, false);
        let (track, ret, master) = peaks(&s, t, ret);
        assert!(track > 0.01);
        assert!((ret - track).abs() < 1e-6, "{track} vs {ret}");
        assert!((master - 2.0 * track).abs() < 1e-5, "{track} -> {master}");
    }

    #[test]
    fn trim_polarity_and_width_reach_the_mix() {
        let (s, t, ret) = with_return(0.0, false);
        let (track, _, _) = peaks(&s, t, ret);
        // A return flipped against its source cancels it on the master.
        let (mut s, t, ret) = with_return(0.0, false);
        run(
            &mut s,
            Command::SetTrackPhase {
                track: ret,
                invert: true,
            },
        );
        let (_, _, master) = peaks(&s, t, ret);
        assert!(
            master < 1e-4,
            "{track} against its flipped return: {master}"
        );
        // -6 dB of trim halves the track.
        let (mut s, t, ret) = with_return(0.0, false);
        run(
            &mut s,
            Command::SetTrackTrim {
                track: t,
                trim_db: -6.0206,
            },
        );
        let (trimmed, _, _) = peaks(&s, t, ret);
        assert!((trimmed - track / 2.0).abs() < 1e-3, "{track} -> {trimmed}");
        // A -6 dB pan law takes a centred track down by half.
        let (mut s, t, ret) = with_return(0.0, false);
        run(
            &mut s,
            Command::SetPanLaw {
                law: studio_core::PanLaw::Minus6,
            },
        );
        let (linear, _, _) = peaks(&s, t, ret);
        assert!((linear - track / 2.0).abs() < 1e-3, "{track} -> {linear}");
    }

    #[test]
    fn pre_fader_sends_ignore_the_source_fader() {
        for pre_fader in [true, false] {
            let (mut s, t, ret) = with_return(0.0, pre_fader);
            run(
                &mut s,
                Command::SetTrackVolume {
                    track: t,
                    volume_db: -144.0,
                },
            );
            let (track, ret, _) = peaks(&s, t, ret);
            assert!(track < 1e-5);
            if pre_fader {
                assert!(ret > 0.01, "pre-fader: {ret}");
            } else {
                assert!(ret < 1e-5, "post-fader: {ret}");
            }
        }
    }

    #[test]
    fn a_solo_safe_track_stays_through_another_solo() {
        let (mut s, t, ret) = with_return(0.0, false);
        let other = run(
            &mut s,
            Command::AddTrack {
                name: "B".into(),
                kind: TrackKind::Audio,
                color: None,
                index: None,
            },
        )[0];
        run(
            &mut s,
            Command::SetTrackSolo {
                track: other,
                solo: true,
            },
        );
        let (track, _, _) = peaks(&s, t, ret);
        assert!(track < 1e-6, "silenced by the solo: {track}");
        run(
            &mut s,
            Command::SetTrackSoloSafe {
                track: t,
                safe: true,
            },
        );
        let (track, _, _) = peaks(&s, t, ret);
        assert!(track > 0.01, "solo safe: {track}");
    }

    #[test]
    fn a_vca_moves_its_tracks_and_its_mute_mutes_them() {
        let (s, t, ret) = with_return(0.0, false);
        let (track, _, _) = peaks(&s, t, ret);
        let (mut s, t, ret) = with_return(0.0, false);
        let vca = run(
            &mut s,
            Command::AddVca {
                name: None,
                tracks: vec![t],
            },
        )[0];
        run(
            &mut s,
            Command::SetVcaVolume {
                vca,
                volume_db: -6.0206,
            },
        );
        let (down, _, _) = peaks(&s, t, ret);
        assert!((down - track / 2.0).abs() < 1e-3, "{track} -> {down}");
        assert_eq!(s.project().track(t).unwrap().bus.volume_db, 0.0);
        run(&mut s, Command::SetVcaMute { vca, mute: true });
        let (muted, _, _) = peaks(&s, t, ret);
        assert!(muted < 1e-6, "{muted}");
    }

    #[test]
    fn mute_and_solo_with_returns() {
        let (mut s, t, ret) = with_return(0.0, false);
        run(
            &mut s,
            Command::SetTrackSolo {
                track: t,
                solo: true,
            },
        );
        let (track, r, master) = peaks(&s, t, ret);
        assert!(r > 0.01, "returns are solo-safe");
        assert!((master - 2.0 * track).abs() < 1e-5);
        run(
            &mut s,
            Command::SetTrackMute {
                track: t,
                mute: true,
            },
        );
        assert_eq!(peaks(&s, t, ret), (0.0, 0.0, 0.0), "muted: sends nothing");
    }

    #[test]
    fn a_removed_return_stops_routing() {
        let (mut s, t, ret) = with_return(0.0, false);
        let mut sy = Syncer::new(48_000.0);
        let mut r = Renderer::new(48_000.0);
        drop(r.apply(sy.prepare(s.project())));
        assert!(block(&mut r, 0.0) > 0.0);
        run(&mut s, Command::RemoveTrack { track: ret });
        let g = r.apply(sy.prepare(s.project()));
        assert_eq!(g.returns.len(), 1);
        assert!(r.returns.is_empty());
        let bpf = 120.0 / 60.0 / 48_000.0;
        block(&mut r, BLOCK as f64 * bpf);
        let track = r.track_levels().find(|(id, _)| *id == t).unwrap().1.peak[0];
        assert!(track > 0.01);
        assert!((r.master_level().peak[0] - track).abs() < 1e-6);
    }

    /// Peak of the master over blocks 20..60 (after the note's attack).
    fn loudness(s: &Session) -> f32 {
        let mut sy = Syncer::new(48_000.0);
        let mut r = Renderer::new(48_000.0);
        drop(r.apply(sy.prepare(s.project())));
        let bpf = 120.0 / 60.0 / 48_000.0;
        (0..60)
            .map(|i| block(&mut r, i as f64 * BLOCK as f64 * bpf))
            .skip(20)
            .fold(0.0, f32::max)
    }

    #[test]
    fn groups_mix_their_tracks_through_their_own_bus() {
        let (mut s, t, _) = held_note();
        let alone = loudness(&s);
        assert!(alone > 0.05);
        let g = run(
            &mut s,
            Command::GroupTracks {
                tracks: vec![t],
                name: None,
            },
        )[0];
        let grouped = loudness(&s);
        assert!((grouped - alone).abs() < 1e-4, "{alone} vs {grouped}");

        run(
            &mut s,
            Command::SetTrackVolume {
                track: g,
                volume_db: -6.0,
            },
        );
        let down = loudness(&s);
        assert!(
            (down / alone - 0.501).abs() < 0.01,
            "the group's fader: {down}"
        );
        run(
            &mut s,
            Command::SetTrackVolume {
                track: g,
                volume_db: 0.0,
            },
        );

        run(
            &mut s,
            Command::SetTrackMute {
                track: g,
                mute: true,
            },
        );
        assert_eq!(loudness(&s), 0.0, "a muted group silences its tracks");
        run(
            &mut s,
            Command::SetTrackMute {
                track: g,
                mute: false,
            },
        );

        // Another track outside the group, soloed: the group goes quiet. Solo the track inside
        // instead and the group stays open for it.
        let other = run(
            &mut s,
            Command::AddTrack {
                name: "B".into(),
                kind: TrackKind::Instrument,
                color: None,
                index: None,
            },
        )[0];
        run(
            &mut s,
            Command::SetTrackSolo {
                track: other,
                solo: true,
            },
        );
        assert_eq!(loudness(&s), 0.0);
        run(
            &mut s,
            Command::SetTrackSolo {
                track: other,
                solo: false,
            },
        );
        run(
            &mut s,
            Command::SetTrackSolo {
                track: t,
                solo: true,
            },
        );
        assert!((loudness(&s) - alone).abs() < 1e-4);
        run(
            &mut s,
            Command::SetTrackSolo {
                track: t,
                solo: false,
            },
        );
        run(
            &mut s,
            Command::SetTrackSolo {
                track: g,
                solo: true,
            },
        );
        assert!(
            (loudness(&s) - alone).abs() < 1e-4,
            "soloing a group plays its tracks"
        );
    }

    /// A test effect that listens to its key and plays it instead of its input.
    struct KeyCopy;

    static KEY_COPY: DeviceInfo = DeviceInfo {
        kind: "fx.test_key_copy",
        name: "Key copy",
        role: studio_device::DeviceRole::Effect,
        category: "Test",
        description: "Outputs its sidechain key.",
        params: &[],
    };

    impl Effect for KeyCopy {
        fn info(&self) -> &'static DeviceInfo {
            &KEY_COPY
        }
        fn set_param(&mut self, _: &str, _: f32) {}
        fn process(&mut self, _: &mut [f32], _: &mut [f32]) {}
        fn accepts_sidechain(&self) -> bool {
            true
        }
        fn process_sidechain(&mut self, l: &mut [f32], r: &mut [f32], kl: &[f32], kr: &[f32]) {
            l.copy_from_slice(kl);
            r.copy_from_slice(kr);
        }
        fn reset(&mut self) {}
    }

    /// [`held_note`]'s track A, plus an empty track B placed before it with an effect keyed
    /// from A. Returns the session, A, B and the effect.
    fn keyed_from_held_note() -> (Session, Id, Id, Id) {
        let (mut s, a, _) = held_note();
        let b = run(
            &mut s,
            Command::AddTrack {
                name: "B".into(),
                kind: TrackKind::Instrument,
                color: None,
                index: Some(0),
            },
        )[0];
        let fx = run(
            &mut s,
            Command::AddEffect {
                track: Some(b),
                kind: "fx.bitcrush".into(),
                name: None,
                index: None,
            },
        )[0];
        run(
            &mut s,
            Command::SetSidechain {
                device: fx,
                source: Some(a),
            },
        );
        (s, a, b, fx)
    }

    /// Renders a few blocks with `fx` swapped for [`KeyCopy`]; returns the peaks of `a` and `b`.
    fn key_peaks(s: &Session, a: Id, b: Id, fx: Id) -> (f32, f32) {
        let mut sy = Syncer::new(48_000.0);
        let mut r = Renderer::new(48_000.0);
        drop(r.apply(sy.prepare(s.project())));
        r.effects.insert(fx, Box::new(KeyCopy));
        let bpf = 120.0 / 60.0 / 48_000.0;
        for i in 0..20 {
            block(&mut r, i as f64 * BLOCK as f64 * bpf);
        }
        let level = |id| r.track_levels().find(|(t, _)| *t == id).unwrap().1.peak[0];
        (level(a), level(b))
    }

    #[test]
    fn a_sidechain_keys_from_the_source_before_its_fader_whatever_the_track_order() {
        let (mut s, a, b, fx) = keyed_from_held_note();
        assert_eq!(Sidechains::for_project(s.project()).order, vec![1, 0]);
        run(
            &mut s,
            Command::SetTrackVolume {
                track: a,
                volume_db: -144.0,
            },
        );
        let (pa, pb) = key_peaks(&s, a, b, fx);
        assert!(pa < 1e-5, "source fader down: {pa}");
        assert!(pb > 0.01, "key is pre-fader: {pb}");
    }

    #[test]
    fn a_sidechain_loop_keys_the_earlier_track_with_silence() {
        let (mut s, a, b, fx) = keyed_from_held_note();
        let back = run(
            &mut s,
            Command::AddEffect {
                track: Some(a),
                kind: "fx.bitcrush".into(),
                name: None,
                index: None,
            },
        )[0];
        // Commands refuse to close a loop; a project saved before they did may still hold one.
        let mut p = s.project().clone();
        let d = p.track_mut(a).unwrap().bus.effects.iter_mut();
        d.filter(|d| d.id == back)
            .for_each(|d| d.sidechain = Some(b));
        let s = Session::new(p);
        let sc = Sidechains::for_project(s.project());
        assert_eq!(sc.order, vec![0, 1], "loop: project order");
        assert_eq!(sc.keys.len(), 2);
        let (pa, pb) = key_peaks(&s, a, b, fx);
        assert!(pa > 0.01);
        assert_eq!(pb, 0.0, "B renders first, so its key from A is silence");
    }

    #[test]
    fn returns_render_after_the_tracks_that_send_to_them() {
        let (mut s, t, ret) = with_return(0.0, false);
        run(
            &mut s,
            Command::MoveTrack {
                track: ret,
                index: 0,
            },
        );
        assert_eq!(Sidechains::for_project(s.project()).order, vec![1, 0]);
        let (track, r, master) = peaks(&s, t, ret);
        assert!((r - track).abs() < 1e-6 && track > 0.01);
        assert!((master - 2.0 * track).abs() < 1e-5);
    }

    /// Clicks once per note, `latency` frames after the note-on, and reports that latency.
    struct Click {
        latency: usize,
        countdown: Option<usize>,
    }

    static CLICK: DeviceInfo = DeviceInfo {
        kind: "synth.test_click",
        name: "Click",
        role: studio_device::DeviceRole::Instrument,
        category: "Test",
        description: "A single sample per note, after a fixed latency.",
        params: &[],
    };

    impl Instrument for Click {
        fn info(&self) -> &'static DeviceInfo {
            &CLICK
        }
        fn set_param(&mut self, _: &str, _: f32) {}
        fn note_on(&mut self, _: u8, _: f32) {
            self.countdown = Some(self.latency);
        }
        fn note_off(&mut self, _: u8) {}
        fn all_notes_off(&mut self) {}
        fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
            for (l, r) in left.iter_mut().zip(right.iter_mut()) {
                match self.countdown {
                    Some(0) => {
                        *l += 1.0;
                        *r += 1.0;
                        self.countdown = None;
                    }
                    Some(n) => self.countdown = Some(n - 1),
                    None => {}
                }
            }
        }
        fn latency(&self) -> usize {
            self.latency
        }
    }

    #[test]
    fn instrument_latency_holds_back_the_other_tracks() {
        const N: usize = 100;
        let (mut s, _, slow) = held_note();
        let t = run(
            &mut s,
            Command::AddTrack {
                name: "B".into(),
                kind: TrackKind::Instrument,
                color: None,
                index: None,
            },
        )[0];
        let plain = run(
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
        let mut sy = Syncer::new(48_000.0);
        let mut r = Renderer::new(48_000.0);
        drop(r.apply(sy.prepare(s.project())));
        for (id, latency) in [(slow, N), (plain, 0)] {
            r.instruments.insert(
                id,
                Box::new(Click {
                    latency,
                    countdown: None,
                }),
            );
        }
        // The lanes point at the devices `apply` installed: relink them to the clicks.
        r.link_lanes();
        let (mut l, mut rr) = ([0f32; BLOCK], [0f32; BLOCK]);
        r.render_block(0.0, &mut l, &mut rr);
        assert_eq!(r.latency(), N);
        let clicks: Vec<usize> = (0..BLOCK).filter(|&i| l[i] != 0.0).collect();
        assert_eq!(clicks, vec![N], "both clicks land together, N frames late");
    }

    fn lane(s: &mut Session, target: studio_core::AutomationTarget, points: &[(f64, f32)]) -> Id {
        let points = points
            .iter()
            .map(|&(beat, value)| studio_core::AutomationPoint {
                beat,
                value,
                curve: 0.0,
                shape: studio_core::CurveShape::Linear,
            })
            .collect();
        run(s, Command::AddAutomationLane { target, points })[0]
    }

    #[test]
    fn a_track_volume_lane_fades_the_track_out() {
        let (mut s, t, _) = held_note();
        // 120 bpm: one second is two beats.
        lane(
            &mut s,
            studio_core::AutomationTarget::TrackVolume { track: t },
            &[(0.25, 0.0), (1.75, -40.0)],
        );
        let out = crate::render(s.project(), 48_000, 0.0, Some(1.0));
        let (head, tail) = (peak(&out.left[2400..9600]), peak(&out.left[45_000..]));
        assert!(head > 0.05, "head {head}");
        assert!(tail < head * 0.05, "head {head} tail {tail}");
        // Gain is ramped within blocks: no step bigger than the signal itself makes.
        assert!(out.left.iter().all(|x| x.is_finite()));
    }

    #[test]
    fn a_device_param_lane_changes_the_sound_and_undo_brings_it_back() {
        let (mut s, _, d) = held_note();
        let loud = peak(&crate::render(s.project(), 48_000, 0.0, Some(0.5)).left);
        let target = studio_core::AutomationTarget::DeviceParam {
            device: d,
            param: "gain".into(),
        };
        // Below the param's range: clamped to its minimum (-48 dB).
        let l = lane(&mut s, target, &[(0.0, -100.0)]);
        let quiet = peak(&crate::render(s.project(), 48_000, 0.0, Some(0.5)).left);
        assert!(quiet < loud * 0.05, "loud {loud} quiet {quiet}");
        assert!(quiet > 0.0);

        run(&mut s, Command::RemoveAutomationLane { lane: l });
        let back = peak(&crate::render(s.project(), 48_000, 0.0, Some(0.5)).left);
        assert!((back - loud).abs() < 1e-6, "loud {loud} back {back}");
        s.undo(&Actor::agent("test"), Source::Api);
        let again = peak(&crate::render(s.project(), 48_000, 0.0, Some(0.5)).left);
        assert_eq!(again, quiet);
    }

    #[test]
    fn automation_plays_only_with_the_transport_and_lets_go_when_removed() {
        let (mut s, t, d) = held_note();
        lane(
            &mut s,
            studio_core::AutomationTarget::TrackVolume { track: t },
            &[(0.0, -60.0)],
        );
        let gain = lane(
            &mut s,
            studio_core::AutomationTarget::DeviceParam {
                device: d,
                param: "gain".into(),
            },
            &[(0.0, -48.0)],
        );
        let mut sy = Syncer::new(48_000.0);
        let mut r = Renderer::new(48_000.0);
        drop(r.apply(sy.prepare(s.project())));
        let mut played = 0f32;
        for i in 0..20 {
            played = block(&mut r, i as f64 * 0.0213);
        }
        assert_eq!(r.automation.applied()[0], Some(-48.0));
        // A new manual value reaches the synth, but the next block automates it again.
        run(
            &mut s,
            Command::SetParam {
                device: d,
                param: "gain".into(),
                value: 0.0,
            },
        );
        drop(r.apply(sy.prepare(s.project())));
        assert!(r.automation.applied()[0].is_some_and(f32::is_nan));
        played = played.max(block(&mut r, 0.5));
        assert_eq!(r.automation.applied()[0], Some(-48.0));
        // Stopped: the fader and the synth's own gain are back.
        r.panic();
        r.note_on(t, 57, 1.0);
        let (mut l, mut rr) = ([0f32; BLOCK], [0f32; BLOCK]);
        let mut idle = 0f32;
        for _ in 0..20 {
            l.fill(0.0);
            r.render_idle(&mut l, &mut rr);
            idle = peak(&l);
        }
        assert!(idle > played * 100.0, "played {played} idle {idle}");
        assert_eq!(r.automation.applied()[0], None);

        // A lane removed while it plays gives the param back at once.
        block(&mut r, 0.0);
        assert_eq!(r.automation.applied()[0], Some(-48.0));
        run(&mut s, Command::RemoveAutomationLane { lane: gain });
        drop(r.apply(sy.prepare(s.project())));
        assert!(r.automation.applied().is_empty());
    }

    /// Clicks on every beat while the transport plays, from the position it is told (a stand-in
    /// for a step sequencer), and keeps every position it was told.
    struct Ticker {
        told: std::sync::Arc<std::sync::Mutex<Vec<Option<f64>>>>,
        beats: Option<f64>,
        bpm: f64,
    }

    static TICKER: DeviceInfo = DeviceInfo {
        kind: "synth.test_ticker",
        name: "Ticker",
        role: studio_device::DeviceRole::Instrument,
        category: "Test",
        description: "A click on every beat while the transport plays.",
        params: &[],
    };

    impl Instrument for Ticker {
        fn info(&self) -> &'static DeviceInfo {
            &TICKER
        }
        fn set_param(&mut self, _: &str, _: f32) {}
        fn note_on(&mut self, _: u8, _: f32) {}
        fn note_off(&mut self, _: u8) {}
        fn all_notes_off(&mut self) {}
        fn set_tempo(&mut self, bpm: f32) {
            self.bpm = bpm as f64;
        }
        fn set_position(&mut self, beats: Option<f64>) {
            self.told.lock().unwrap().push(beats);
            self.beats = beats;
        }
        fn sequences(&self) -> bool {
            true
        }
        fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
            let Some(beats) = &mut self.beats else {
                return;
            };
            let step = self.bpm / 60.0 / 48_000.0;
            let beat = (1.0 / step).round() as u64;
            for (l, r) in left.iter_mut().zip(right.iter_mut()) {
                if (*beats / step).round() as u64 % beat == 0 {
                    *l += 1.0;
                    *r += 1.0;
                }
                *beats += step;
            }
        }
    }

    #[test]
    fn instruments_hear_where_the_transport_is_and_sequencers_never_sleep() {
        let mut s = Session::new(Project::default());
        let t = run(
            &mut s,
            Command::AddTrack {
                name: "Drums".into(),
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
        let mut r = Renderer::new(48_000.0);
        drop(r.apply(Syncer::new(48_000.0).prepare(s.project())));
        let told = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        r.instruments.insert(
            d,
            Box::new(Ticker {
                told: told.clone(),
                beats: None,
                bpm: 120.0,
            }),
        );
        r.link_lanes();
        // Stopped for 11 s: silent long enough to sleep.
        let idle = 11 * 48_000 / BLOCK;
        for _ in 0..idle {
            let (mut l, mut rr) = ([0f32; BLOCK], [0f32; BLOCK]);
            r.render_idle(&mut l, &mut rr);
        }
        let sleep_after = (SLEEP_AFTER_SECONDS * 48_000.0) as u32;
        assert!(r.tracks[0].asleep(sleep_after));
        // Then 12 s at 120 bpm, with no clips at all.
        let bpf = 120.0 / 60.0 / 48_000.0;
        let blocks = 12 * 48_000 / BLOCK;
        let mut clicks = Vec::new();
        for b in 0..blocks {
            let (mut l, mut rr) = ([0f32; BLOCK], [0f32; BLOCK]);
            r.render_block(b as f64 * BLOCK as f64 * bpf, &mut l, &mut rr);
            clicks.extend((0..BLOCK).filter(|&i| l[i] != 0.0).map(|i| b * BLOCK + i));
        }
        let (mut l, mut rr) = ([0f32; BLOCK], [0f32; BLOCK]);
        r.render_idle(&mut l, &mut rr);
        assert_eq!(peak(&l), 0.0, "stopped: no clicks");

        let told = told.lock().unwrap();
        assert_eq!(told.len(), idle + blocks + 1);
        assert!(told[..idle].iter().all(Option::is_none));
        let told = &told[idle..];
        for (b, beats) in told[..blocks].iter().enumerate() {
            let want = b as f64 * BLOCK as f64 * bpf;
            assert!(
                beats.is_some_and(|x| (x - want).abs() < 1e-9),
                "{b}: {beats:?}"
            );
        }
        assert_eq!(told[blocks], None, "told the transport stopped");
        // One click per beat (every 24000 frames): the transport woke the sleeping track.
        let want: Vec<usize> = (0..24).map(|b| b * 24_000).collect();
        assert_eq!(clicks, want);
    }

    /// Golden: every frame of an automated track is the plain render times the lane's gain at
    /// that frame's beat, for every shape (sample-accurate, not ramped per block).
    #[test]
    fn volume_lanes_play_sample_accurately_in_every_shape() {
        use studio_core::{AutomationPoint, AutomationTarget, CurveShape};
        let shapes = [
            CurveShape::Linear,
            CurveShape::Exponential,
            CurveShape::SCurve,
            CurveShape::Step,
            CurveShape::Bezier,
        ];
        for shape in shapes {
            for curve in [0.0, 0.7, -0.5] {
                let (mut s, t, _) = held_note();
                let plain = crate::render(s.project(), 48_000, 0.0, Some(1.0));
                // 120 bpm: beat b is at frame b * 24000. Points off the block grid.
                let points = vec![
                    AutomationPoint {
                        beat: 0.1,
                        value: 0.0,
                        curve,
                        shape,
                    },
                    AutomationPoint {
                        beat: 1.3,
                        value: -30.0,
                        curve: 0.0,
                        shape: CurveShape::Linear,
                    },
                ];
                run(
                    &mut s,
                    Command::AddAutomationLane {
                        target: AutomationTarget::TrackVolume { track: t },
                        points,
                    },
                );
                let auto = crate::render(s.project(), 48_000, 0.0, Some(1.0));
                for i in (0..48_000).step_by(7) {
                    let beat = i as f64 / 24_000.0;
                    let db = if beat <= 0.1 {
                        0.0
                    } else if beat >= 1.3 {
                        -30.0
                    } else {
                        let u = ((beat - 0.1) / 1.2) as f32;
                        -30.0 * crate::automation::shaped(shape, curve, u)
                    };
                    let g = db_to_gain(db);
                    let want = plain.left[i] * g;
                    assert!(
                        (auto.left[i] - want).abs() <= 1e-5 + want.abs() * 1e-4,
                        "{shape:?} {curve} frame {i}: {} vs {want}",
                        auto.left[i]
                    );
                }
            }
        }
    }

    #[test]
    fn a_step_lane_jumps_on_the_exact_frame() {
        use studio_core::{AutomationPoint, AutomationTarget, CurveShape};
        let (mut s, t, _) = held_note();
        let at = |beat, value| AutomationPoint {
            beat,
            value,
            curve: 0.0,
            shape: CurveShape::Step,
        };
        // Frame 12_345 is beat 12_345 / 24_000, mid-block.
        let jump = 12_345.0 / 24_000.0;
        run(
            &mut s,
            Command::AddAutomationLane {
                target: AutomationTarget::TrackVolume { track: t },
                points: vec![at(0.0, 0.0), at(jump, -144.0)],
            },
        );
        let out = crate::render(s.project(), 48_000, 0.0, Some(0.5));
        let loud = out.left[12_300..12_345]
            .iter()
            .fold(0f32, |m, x| m.max(x.abs()));
        assert!(loud > 0.01, "{loud}");
        let late: Vec<usize> = (12_345..out.left.len())
            .filter(|&i| out.left[i].abs() > 1e-6)
            .take(5)
            .collect();
        // Within one frame of the point (beats add up block by block in f64).
        assert!(late.iter().all(|&i| i <= 12_345), "{late:?}");
    }

    #[test]
    fn a_moving_device_lane_updates_within_the_block_and_meters_see_the_whole_block() {
        use studio_core::{AutomationPoint, AutomationTarget};
        let (mut s, _, d) = held_note();
        let p = |beat, value| AutomationPoint {
            beat,
            value,
            curve: 0.0,
            shape: studio_core::CurveShape::Step,
        };
        // Silent for the first half of the first block, loud after: a per-block update would
        // keep the whole first block silent.
        let half = 128.0 / 24_000.0;
        run(
            &mut s,
            Command::AddAutomationLane {
                target: AutomationTarget::DeviceParam {
                    device: d,
                    param: "gain".into(),
                },
                points: vec![p(0.0, -48.0), p(half, 0.0)],
            },
        );
        let mut syncer = Syncer::new(48_000.0);
        let mut r = Renderer::new(48_000.0);
        drop(r.apply(syncer.prepare(s.project())));
        let (mut l, mut rr) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
        r.render_block(0.0, &mut l, &mut rr);
        let first = l[..128].iter().fold(0f32, |m, x| m.max(x.abs()));
        let second = l[128..].iter().fold(0f32, |m, x| m.max(x.abs()));
        assert!(second > first * 4.0, "first {first} second {second}");
        let peak = r.master_level().peak[0];
        assert!((peak - second).abs() < 1e-6, "meter {peak} vs {second}");
    }

    /// `frames` frames of the project, rendered in blocks of `chunk` frames.
    fn in_blocks(s: &Session, frames: usize, chunk: usize) -> Vec<f32> {
        let mut r = Renderer::new(48_000.0);
        drop(r.apply(Syncer::new(48_000.0).prepare(s.project())));
        let bpf = s.project().tempo_bpm / 60.0 / 48_000.0;
        let mut out = Vec::new();
        for pos in (0..frames).step_by(chunk) {
            let (mut l, mut rr) = (vec![0f32; chunk], vec![0f32; chunk]);
            r.render_block(pos as f64 * bpf, &mut l, &mut rr);
            out.extend_from_slice(&l);
        }
        out
    }

    /// A device param ramping through the first beat of the render, rendered as whole blocks
    /// (the moving device's chain steps through them) and as sub-blocks (every device sees
    /// them): the same sound, to float rounding.
    fn moving_param_matches_sub_blocks(mut s: Session, device: Id, param: &str) {
        use studio_core::{AutomationPoint, AutomationTarget, CurveShape};
        let point = |beat, value| AutomationPoint {
            beat,
            value,
            curve: 0.0,
            shape: CurveShape::Linear,
        };
        run(
            &mut s,
            Command::AddAutomationLane {
                target: AutomationTarget::DeviceParam {
                    device,
                    param: param.into(),
                },
                points: vec![point(0.0, 0.0), point(1.0, 1.0)],
            },
        );
        let whole = in_blocks(&s, 25_600, BLOCK);
        let sub = in_blocks(&s, 25_600, AUTOMATION_STEP);
        assert!(peak(&whole) > 0.01, "the render is audible");
        let diff = whole
            .iter()
            .zip(&sub)
            .fold(0f32, |m, (a, b)| m.max((a - b).abs()));
        assert!(diff < 1e-5, "{param}: largest difference {diff}");
    }

    #[test]
    fn a_moving_instrument_param_renders_the_same_in_whole_and_sub_blocks() {
        let (s, _, d) = held_note();
        moving_param_matches_sub_blocks(s, d, "gain");
    }

    #[test]
    fn a_moving_param_under_a_flat_clip_envelope_renders_the_same_in_whole_and_sub_blocks() {
        use studio_core::{AutomationPoint, AutomationTarget, ClipEnvelopeMode, CurveShape};
        let mut s = Session::new(Project::default());
        let (t, _, fx) = chord_through(&mut s, "synth.basic", "fx.drive");
        let clip = s.project().clips.iter().find(|c| c.track == t).unwrap().id;
        let point = |beat, value| AutomationPoint {
            beat,
            value,
            curve: 0.0,
            shape: CurveShape::Linear,
        };
        let drive = AutomationTarget::DeviceParam {
            device: fx,
            param: "drive".into(),
        };
        run(
            &mut s,
            Command::AddAutomationLane {
                target: drive.clone(),
                points: vec![point(0.0, 0.0), point(1.0, 1.0)],
            },
        );
        run(
            &mut s,
            Command::SetClipEnvelope {
                clip,
                target: drive,
                points: vec![point(0.0, 0.6), point(4.0, 0.6)],
                mode: ClipEnvelopeMode::Absolute,
            },
        );
        let whole = in_blocks(&s, 25_600, BLOCK);
        let sub = in_blocks(&s, 25_600, AUTOMATION_STEP);
        let diff = whole
            .iter()
            .zip(&sub)
            .fold(0f32, |m, (a, b)| m.max((a - b).abs()));
        assert!(diff < 1e-5, "largest difference {diff}");
    }

    #[test]
    fn a_moving_effect_param_renders_the_same_in_whole_and_sub_blocks() {
        let mut s = Session::new(Project::default());
        let (_, _, fx) = chord_through(&mut s, "synth.basic", "fx.drive");
        moving_param_matches_sub_blocks(s, fx, "drive");
    }

    /// A track playing one note on the instrument `kind`.
    fn on_a_note(s: &mut Session, kind: &str) {
        let t = run(
            s,
            Command::AddTrack {
                name: kind.into(),
                kind: TrackKind::Instrument,
                color: None,
                index: None,
            },
        )[0];
        run(
            s,
            Command::SetInstrument {
                track: t,
                kind: kind.into(),
                name: None,
            },
        );
        let c = run(
            s,
            Command::AddMidiClip {
                track: t,
                start: 0.0,
                length: 16.0,
                name: None,
            },
        )[0];
        run(
            s,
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
    }

    /// Every built-in device, on a note, rendered in whole blocks and in sub-blocks: the output
    /// of a device must not depend on the block size, or a moving device elsewhere in the mix
    /// would change the other tracks' sound. Returns the devices that differ, with the largest
    /// difference.
    fn block_size_differences(kinds: &[(&str, bool)]) -> (Vec<(String, f32)>, Vec<String>) {
        let mut out = Vec::new();
        let mut silent = Vec::new();
        for &(kind, is_fx) in kinds {
            let mut s = Session::new(Project::default());
            if is_fx {
                chord_through(&mut s, "synth.basic", kind);
            } else {
                on_a_note(&mut s, kind);
            }
            let whole = in_blocks(&s, 9_600, BLOCK);
            let sub = in_blocks(&s, 9_600, AUTOMATION_STEP);
            if !is_fx && peak(&whole) == 0.0 {
                // Makes no sound without its plugin (see `studio_synths`).
                silent.push(kind.to_string());
                continue;
            }
            let diff = whole
                .iter()
                .zip(&sub)
                .fold(0f32, |m, (a, b)| m.max((a - b).abs()));
            if diff > 1e-5 {
                out.push((kind.to_string(), diff));
            }
        }
        (out, silent)
    }

    #[test]
    fn every_built_in_effect_renders_the_same_in_whole_and_sub_blocks() {
        let kinds: Vec<(&str, bool)> = studio_fx::infos().map(|i| (i.kind, true)).collect();
        let (differing, _) = block_size_differences(&kinds);
        assert!(differing.is_empty(), "block size changes: {differing:?}");
    }

    #[test]
    fn every_built_in_instrument_renders_the_same_in_whole_and_sub_blocks() {
        let kinds: Vec<(&str, bool)> = studio_synths::infos().map(|i| (i.kind, false)).collect();
        let (differing, silent) = block_size_differences(&kinds);
        assert!(differing.is_empty(), "block size changes: {differing:?}");
        // Silent on one note: the plugin host needs its plugin, the drum kits and the slicer
        // need samples or a pattern. Their block size is not covered here.
        let needs_more = [
            "synth.external",
            "synth.drumsampler",
            "synth.drummachine",
            "synth.slicer",
        ];
        assert!(
            silent.iter().all(|k| needs_more.contains(&k.as_str())),
            "silent: {silent:?}"
        );
    }

    #[test]
    fn a_channel_in_off_plays_its_manual_values() {
        use studio_core::{AutomationMode, AutomationTarget};
        let (mut s, t, d) = held_note();
        let plain = crate::render(s.project(), 48_000, 0.0, Some(0.5));
        lane(
            &mut s,
            AutomationTarget::TrackVolume { track: t },
            &[(0.0, -60.0)],
        );
        lane(
            &mut s,
            AutomationTarget::TrackPan { track: t },
            &[(0.0, 1.0)],
        );
        lane(
            &mut s,
            AutomationTarget::DeviceParam {
                device: d,
                param: "gain".into(),
            },
            &[(0.0, -48.0)],
        );
        lane(&mut s, AutomationTarget::MasterVolume, &[(0.0, -30.0)]);
        let read = crate::render(s.project(), 48_000, 0.0, Some(0.5));
        assert!(peak(&read.left) < peak(&plain.left) * 0.01);

        let mode = |track, mode| Command::SetAutomationMode { track, mode };
        run(&mut s, mode(Some(t), AutomationMode::Off));
        // The track's lanes are off; the master's still plays (-30 dB).
        let track_off = crate::render(s.project(), 48_000, 0.0, Some(0.5));
        let g = db_to_gain(-30.0);
        for i in (0..24_000).step_by(11) {
            let want = plain.left[i] * g;
            assert!((track_off.left[i] - want).abs() <= 1e-6 + want.abs() * 1e-4);
        }
        run(&mut s, mode(None, AutomationMode::Off));
        let all_off = crate::render(s.project(), 48_000, 0.0, Some(0.5));
        assert_eq!(all_off.left, plain.left);
        assert_eq!(all_off.right, plain.right);
        // Back to Read: the lanes play again.
        run(&mut s, mode(Some(t), AutomationMode::Read));
        run(&mut s, mode(None, AutomationMode::Read));
        assert_eq!(
            crate::render(s.project(), 48_000, 0.0, Some(0.5)).left,
            read.left
        );
    }

    #[test]
    fn a_volume_lane_in_trim_rides_on_the_fader() {
        use studio_core::{AutomationMode, AutomationTarget};
        let (mut s, t, _) = held_note();
        let plain = crate::render(s.project(), 48_000, 0.0, Some(1.0));
        lane(
            &mut s,
            AutomationTarget::TrackVolume { track: t },
            &[(0.0, 0.0), (1.0, -12.0)],
        );
        run(
            &mut s,
            Command::SetAutomationMode {
                track: Some(t),
                mode: AutomationMode::Trim,
            },
        );
        for fader in [0.0f32, -6.0, 3.0] {
            run(
                &mut s,
                Command::SetTrackVolume {
                    track: t,
                    volume_db: fader,
                },
            );
            let out = crate::render(s.project(), 48_000, 0.0, Some(1.0));
            // 120 bpm: beat b is frame b * 24000.
            for i in (0..48_000).step_by(13) {
                let beat = i as f64 / 24_000.0;
                let lane_db = -12.0 * beat.min(1.0) as f32;
                // The plain render played the fader at 0 dB.
                let want = plain.left[i] * db_to_gain(fader + lane_db);
                assert!(
                    (out.left[i] - want).abs() <= 1e-5 + want.abs() * 1e-4,
                    "fader {fader} frame {i}: {} vs {want}",
                    out.left[i]
                );
            }
        }
    }

    /// Golden: a send lane fades the return in and out frame by frame. With an empty return
    /// at unity and the post-fader send's track at 0 dB, the master is the track's own render
    /// times 1 + the send's gain at that frame. Off plays the send's own level; Trim adds it.
    #[test]
    fn a_send_lane_fades_the_return_in_and_out_sample_accurately() {
        use studio_core::{AutomationMode, AutomationTarget};
        let (mut s, t, _) = held_note();
        let plain = crate::render(s.project(), 48_000, 0.0, Some(1.0));
        let ret = run(
            &mut s,
            Command::AddTrack {
                name: "Return".into(),
                kind: TrackKind::Return,
                color: None,
                index: None,
            },
        )[0];
        let send = |s: &mut Session, level_db| {
            run(
                s,
                Command::SetSend {
                    track: t,
                    target: ret,
                    level_db,
                    pre_fader: false,
                },
            );
        };
        send(&mut s, -6.0);
        // In from silence, up to 0 dB, out again; points off the block grid.
        lane(
            &mut s,
            AutomationTarget::SendLevel {
                track: t,
                target: ret,
            },
            &[(0.1, -60.0), (0.9, 0.0), (1.7, -60.0)],
        );
        let lane_db = |beat: f64| -> f32 {
            let b = beat.clamp(0.1, 1.7);
            if b <= 0.9 {
                -60.0 + 60.0 * ((b - 0.1) / 0.8) as f32
            } else {
                -60.0 * ((b - 0.9) / 0.8) as f32
            }
        };
        let check = |out: &crate::Stereo, db: &dyn Fn(f64) -> f32, what: &str| {
            for i in (0..48_000).step_by(11) {
                // 120 bpm: beat b is frame b * 24000.
                let beat = i as f64 / 24_000.0;
                let want = plain.left[i] * (1.0 + db_to_gain(db(beat)));
                assert!(
                    (out.left[i] - want).abs() <= 1e-5 + want.abs() * 1e-4,
                    "{what} frame {i}: {} vs {want}",
                    out.left[i]
                );
            }
        };
        let out = crate::render(s.project(), 48_000, 0.0, Some(1.0));
        check(&out, &lane_db, "read");
        let mode = |s: &mut Session, mode| {
            run(
                s,
                Command::SetAutomationMode {
                    track: Some(t),
                    mode,
                },
            );
        };
        mode(&mut s, AutomationMode::Off);
        let out = crate::render(s.project(), 48_000, 0.0, Some(1.0));
        check(&out, &|_| -6.0, "off");
        mode(&mut s, AutomationMode::Trim);
        let out = crate::render(s.project(), 48_000, 0.0, Some(1.0));
        check(&out, &|b| (lane_db(b) - 6.0).max(-144.0), "trim");
        // Removing the send takes the lane with it.
        run(
            &mut s,
            Command::RemoveSend {
                track: t,
                target: ret,
            },
        );
        assert!(s.project().automation.is_empty());
        let out = crate::render(s.project(), 48_000, 0.0, Some(1.0));
        assert_eq!(out.left, plain.left);
    }
}

#[cfg(test)]
mod live_voice_tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use studio_device::{DeviceInfo, DeviceRole};

    static REC: DeviceInfo = DeviceInfo {
        kind: "synth.test_rec",
        name: "Rec",
        role: DeviceRole::Instrument,
        category: "Test",
        description: "Records its note events.",
        params: &[],
    };

    struct Rec {
        log: Arc<Mutex<Vec<(bool, u8)>>>,
    }

    impl Instrument for Rec {
        fn info(&self) -> &'static DeviceInfo {
            &REC
        }
        fn set_param(&mut self, _: &str, _: f32) {}
        fn note_on(&mut self, pitch: u8, _: f32) {
            self.log.lock().unwrap().push((true, pitch));
        }
        fn note_off(&mut self, pitch: u8) {
            self.log.lock().unwrap().push((false, pitch));
        }
        fn all_notes_off(&mut self) {}
        fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
            left.fill(0.0);
            right.fill(0.0);
        }
    }

    #[test]
    fn the_cap_releases_the_oldest_held_note_and_keeps_the_rest() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut inst = Rec { log: log.clone() };
        let mut v = LiveVoices {
            limit: Some(2),
            ..Default::default()
        };
        for pitch in [60u8, 62, 64] {
            voice_note_on(&mut inst, &mut v, pitch, 1.0);
        }
        // The third note takes the oldest voice, 60.
        assert_eq!(
            *log.lock().unwrap(),
            vec![(true, 60), (true, 62), (false, 60), (true, 64)]
        );
        // A key already held retriggers its own voice: no other note goes.
        voice_note_on(&mut inst, &mut v, 62, 1.0);
        assert_eq!(log.lock().unwrap().len(), 5);
        // A released key frees its voice for the next note.
        voice_note_off(&mut inst, &mut v, 64);
        voice_note_on(&mut inst, &mut v, 67, 1.0);
        assert_eq!(log.lock().unwrap()[5..], [(false, 64), (true, 67)]);
    }

    #[test]
    fn a_cap_lowered_mid_hold_brings_the_held_notes_down_to_it() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut inst = Rec { log: log.clone() };
        let mut v = LiveVoices::default();
        for pitch in [60u8, 62, 64, 65, 67, 69, 70, 71] {
            voice_note_on(&mut inst, &mut v, pitch, 1.0);
        }
        v.limit = Some(4);
        voice_note_on(&mut inst, &mut v, 72, 1.0);
        assert_eq!(v.held.iter().filter(|&&stamp| stamp != 0).count(), 4);
        // The oldest five go (60 to 67), the newest four stay.
        assert!(v.held[72] != 0 && v.held[71] != 0 && v.held[67] == 0);
    }

    #[test]
    fn a_cap_set_while_notes_sound_counts_them() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut inst = Rec { log: log.clone() };
        // Uncapped: four notes sound.
        let mut v = LiveVoices::default();
        for pitch in [60u8, 62, 64, 65] {
            voice_note_on(&mut inst, &mut v, pitch, 1.0);
        }
        // The cap arrives with them held: the next note releases the oldest of the four.
        v.limit = Some(4);
        voice_note_on(&mut inst, &mut v, 67, 1.0);
        assert_eq!(log.lock().unwrap()[4..], [(false, 60), (true, 67)]);
    }

    #[test]
    fn a_device_that_steals_its_own_voices_and_an_uncapped_one_see_every_note() {
        for (limit, native) in [(Some(2), true), (None, false)] {
            let log = Arc::new(Mutex::new(Vec::new()));
            let mut inst = Rec { log: log.clone() };
            let mut v = LiveVoices {
                limit,
                native,
                ..Default::default()
            };
            for pitch in [60u8, 62, 64] {
                voice_note_on(&mut inst, &mut v, pitch, 1.0);
            }
            assert_eq!(
                log.lock().unwrap().len(),
                3,
                "limit {limit:?} native {native}"
            );
        }
    }
}
