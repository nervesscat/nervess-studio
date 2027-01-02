//! The human's taste, learnt from the action log: what agents read before they make music for
//! this person.
//!
//! The log is replayed ([`crate::replay`]) once, and three things are collected on the way:
//!
//! - **Device lives.** Every instrument or effect from its creation to its removal (by a command
//!   or an undo) or to the end of the log. Kept devices tell which kinds the human likes and
//!   where their parameters settled; removed ones what did not stay. `preset_load` events
//!   (`detail: {device, kind, preset}`) tie presets to those lives.
//! - **Final states.** The project as it was at the end of each working session (sessions split
//!   at 30-minute gaps), last one per project name: tempos, time signatures, notes (range,
//!   velocity, lengths, key) and the mix (levels, pan, effect chains) the human left behind.
//! - **Agent edits' fates.** Each undoable step an agent made ends up kept, adjusted (the human
//!   changed the same value to something else), reverted (set back to what it was, or what it
//!   created removed), undone by the human, or withdrawn (undone by an agent).
//!
//! `feedback` events (`detail: {text, about?, sentiment?}`) are what the human said in words.

use crate::query::{command_type, DEFAULT_SESSION_GAP_MS};
use crate::replay::{Replay, StepId, Visit, VisitKind};
use crate::Entry;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use studio_core::{Action, ActorKind, ClipContent, Command, Device, Id, Project};

/// Agent steps whose fate is still tracked; older ones are taken as kept.
const OPEN_STEPS_LIMIT: usize = 2_000;
/// Feedback entries kept in the profile, newest last.
const FEEDBACK_LIMIT: usize = 50;
/// Entries of the "most common" lists (effect chains, keys...).
const TOP: usize = 10;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TasteProfile {
    pub span: Span,
    /// Per device kind, most used first.
    pub devices: Vec<DeviceTaste>,
    /// Tempos of the projects as left.
    pub tempo: Option<Stats>,
    /// `"4/4"` → projects.
    pub time_signatures: Vec<Count>,
    pub notes: NoteTaste,
    pub mix: MixTaste,
    /// Per track role (bass, lead, pad, drums...: read from track names), most tracks first:
    /// the instruments, chains, levels and note ranges the human uses for that part.
    #[serde(default)]
    pub roles: Vec<RoleTaste>,
    /// How the human received each agent's edits.
    pub agents: Vec<AgentAcceptance>,
    /// What the human said, newest last.
    pub feedback: Vec<Feedback>,
    /// How the human edits agents' values afterwards, per key (most adjusted first).
    #[serde(default)]
    pub adjustments: Vec<crate::adjust::AdjustHabit>,
}

/// What the profile was learnt from.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Span {
    pub entries: usize,
    pub first_ms: u64,
    pub last_ms: u64,
    pub sessions: usize,
    /// Projects whose final state was read.
    pub projects: usize,
    pub human_actions: usize,
    pub agent_actions: usize,
    /// Commands the human runs most, by type.
    pub human_commands: Vec<Count>,
    /// Events the human triggered (play, preset_browse...), by kind.
    pub human_events: Vec<Count>,
    /// Commands the replay could not reproduce (the profile is less exact when > 0).
    pub drift: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Count {
    pub name: String,
    pub count: usize,
}

/// Summary of a set of numbers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Stats {
    pub count: usize,
    pub min: f64,
    pub max: f64,
    pub median: f64,
    pub mean: f64,
    /// The median with recent values weighing more (see [`RECENCY_HALF_LIFE_MS`]): where the
    /// human is now rather than on average.
    #[serde(default)]
    pub recent: f64,
    /// Recency-weighted evidence: `count` when every value is new, less when they are old.
    #[serde(default)]
    pub weight: f64,
}

impl Stats {
    pub fn of(values: &[f64]) -> Option<Stats> {
        let v: Vec<(f64, f64)> = values.iter().map(|x| (*x, 1.0)).collect();
        Stats::weighted(&v)
    }

    /// Summary of `(value, weight)` pairs: count, range, median and mean as if unweighted;
    /// `recent` is the weighted median and `weight` the sum of weights.
    pub fn weighted(values: &[(f64, f64)]) -> Option<Stats> {
        let mut v: Vec<(f64, f64)> = values
            .iter()
            .copied()
            .filter(|(x, w)| x.is_finite() && w.is_finite() && *w >= 0.0)
            .collect();
        if v.is_empty() {
            return None;
        }
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        let n = v.len();
        let median = if n % 2 == 1 {
            v[n / 2].0
        } else {
            (v[n / 2 - 1].0 + v[n / 2].0) / 2.0
        };
        let weight: f64 = v.iter().map(|(_, w)| w).sum();
        Some(Stats {
            count: n,
            min: v[0].0,
            max: v[n - 1].0,
            median,
            mean: v.iter().map(|(x, _)| x).sum::<f64>() / n as f64,
            recent: weighted_median(&v, weight).unwrap_or(median),
            weight,
        })
    }
}

/// The weighted median of pairs sorted by value.
fn weighted_median(sorted: &[(f64, f64)], total: f64) -> Option<f64> {
    if total <= 0.0 {
        return None;
    }
    let mut acc = 0.0;
    for (i, (x, w)) in sorted.iter().enumerate() {
        acc += w;
        if (acc - total / 2.0).abs() <= 1e-12 * total {
            // Exactly half: between this value and the next weighted one.
            let next = sorted[i + 1..].iter().find(|(_, w)| *w > 0.0);
            return Some(next.map_or(*x, |(y, _)| (x + y) / 2.0));
        }
        if acc > total / 2.0 {
            return Some(*x);
        }
    }
    sorted.last().map(|(x, _)| *x)
}

/// Evidence halves in weight every 30 days, counted back from the newest entry of the log (so
/// a profile does not fade while the studio is not used).
pub const RECENCY_HALF_LIFE_MS: u64 = 30 * 24 * 3600 * 1000;

/// Weights evidence by its age relative to the newest entry.
#[derive(Debug, Clone, Copy)]
pub struct Recency {
    pub now_ms: u64,
    pub half_life_ms: u64,
}

impl Recency {
    pub fn new(now_ms: u64) -> Recency {
        Recency {
            now_ms,
            half_life_ms: RECENCY_HALF_LIFE_MS,
        }
    }

    /// 1 for now, 0.5 one half-life before, never above 1.
    pub fn weight(&self, at_ms: u64) -> f64 {
        let age = self.now_ms.saturating_sub(at_ms) as f64;
        0.5f64.powf(age / self.half_life_ms.max(1) as f64)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DeviceTaste {
    pub kind: String,
    pub added: usize,
    pub added_by_human: usize,
    pub added_by_agent: usize,
    /// Still there at the end of the log (or of its project).
    pub kept: usize,
    /// Removed by a command.
    pub removed: usize,
    /// Removed by an undo.
    pub undone: usize,
    /// kept / (kept + removed + undone).
    pub kept_ratio: f64,
    /// The same with recent lives weighing more: whether the human keeps it these days.
    #[serde(default)]
    pub recent_kept_ratio: f64,
    /// When a device of this kind was last added, kept or removed (Unix ms).
    #[serde(default)]
    pub last_used_ms: u64,
    /// Where parameters settled on kept devices, plus how often the human turned each.
    pub params: BTreeMap<String, ParamTaste>,
    pub presets: Vec<PresetTaste>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ParamTaste {
    /// Final values on kept devices that had it set.
    pub settled: Option<Stats>,
    /// set_param / set_params touching it by the human.
    pub human_tweaks: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PresetTaste {
    pub name: String,
    pub browsed: usize,
    pub loaded: usize,
    /// Loaded last on a device that was kept.
    pub kept: usize,
    /// Loaded last on a device that was removed.
    pub removed: usize,
    /// Loaded, then swapped for another preset on the same device: tried and not kept.
    #[serde(default)]
    pub replaced: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NoteTaste {
    /// Notes in the projects as left (drum tracks left out of pitch and key).
    pub notes: usize,
    pub pitch: Option<Stats>,
    pub lowest: Option<String>,
    pub highest: Option<String>,
    pub velocity: Option<Stats>,
    pub length_beats: Option<Stats>,
    /// Share of note time per pitch class, C first.
    pub pitch_classes: Vec<f64>,
    /// Key of all kept notes together.
    pub overall_key: Option<Key>,
    /// Keys of single projects, most common first.
    pub keys: Vec<Count>,
    /// Scales of single projects on their key's tonic (`"A dorian"`, `"E minor pentatonic"`),
    /// most common first: the mode the notes keep to, beyond major or minor.
    #[serde(default)]
    pub scales: Vec<Count>,
    /// Ranges per instrument kind, most notes first.
    #[serde(default)]
    pub by_instrument: Vec<NoteRange>,
}

/// The notes played on one instrument kind or track role.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NoteRange {
    /// An instrument kind (`synth.mono`) or a role (`bass`).
    pub name: String,
    pub notes: usize,
    pub lowest: Option<String>,
    pub highest: Option<String>,
    pub pitch: Option<Stats>,
    pub velocity: Option<Stats>,
    pub length_beats: Option<Stats>,
}

/// One kind of part (bass, lead, pad, drums...), from the tracks whose name says it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RoleTaste {
    pub role: String,
    /// Tracks with this role in the projects as left.
    pub tracks: usize,
    /// Instrument kinds on those tracks, most common first.
    pub instruments: Vec<Count>,
    /// Their effect chains, most common first.
    pub chains: Vec<Count>,
    pub volume_db: Option<Stats>,
    pub pan: Option<Stats>,
    pub notes: NoteRange,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Key {
    /// `"A minor"`.
    pub name: String,
    /// Pitch class of the tonic, 0 = C.
    pub tonic: u8,
    /// `major` or `minor`.
    pub scale: String,
    /// Correlation with the key profile, -1 to 1; above ~0.7 is a clear key.
    pub confidence: f64,
    /// Share of note time on the key's scale (natural minor for minor keys): 1 is strictly
    /// diatonic, lower means chromatic notes or another mode.
    #[serde(default)]
    pub in_key: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MixTaste {
    pub tracks: usize,
    pub track_volume_db: Option<Stats>,
    /// |pan| of tracks.
    pub pan_abs: Option<Stats>,
    /// Share of tracks panned off centre.
    pub panned_share: f64,
    pub effects_per_track: Option<Stats>,
    pub master_volume_db: Option<Stats>,
    /// Track effect chains, `"fx.eq > fx.comp"`, most common first.
    pub chains: Vec<Count>,
    pub master_chains: Vec<Count>,
    /// Effect kinds on tracks, most common first.
    pub track_effects: Vec<Count>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Fates {
    pub steps: usize,
    pub kept: usize,
    pub adjusted: usize,
    pub reverted: usize,
    pub undone: usize,
    pub withdrawn: usize,
}

impl Fates {
    fn add(&mut self, f: Fate) {
        match f {
            Fate::Withdrawn => {
                self.withdrawn += 1;
                return;
            }
            Fate::Kept => self.kept += 1,
            Fate::Adjusted => self.adjusted += 1,
            Fate::Reverted => self.reverted += 1,
            Fate::Undone => self.undone += 1,
        }
        self.steps += 1;
    }

    /// Steps kept as they were, of those the human judged (withdrawn ones left out).
    pub fn acceptance(&self) -> f64 {
        ratio(self.kept, self.steps)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AgentAcceptance {
    pub agent: String,
    #[serde(flatten)]
    pub fates: Fates,
    /// kept / steps.
    pub acceptance: f64,
    /// (kept + adjusted) / steps: the edit stayed in some form.
    pub survival: f64,
    /// Acceptance with recent steps weighing more: how this agent is doing lately.
    #[serde(default)]
    pub recent_acceptance: f64,
    /// When this agent last made an edit (Unix ms).
    #[serde(default)]
    pub last_ms: u64,
    /// Per command type (the first command of each step).
    pub by_command: BTreeMap<String, Fates>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fate {
    Kept,
    Adjusted,
    Reverted,
    Undone,
    Withdrawn,
}

/// What became of one agent step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EditFate {
    /// Seq of the step's first command.
    pub seq: u64,
    pub at_ms: u64,
    pub agent: String,
    pub command_type: String,
    pub commands: usize,
    /// What it touched, e.g. `fx.delay` or `track 3`.
    pub about: String,
    pub fate: Fate,
    /// Seq of the human action that decided it (none when kept).
    pub decided_by: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Feedback {
    pub seq: u64,
    pub at_ms: u64,
    /// Who logged it (an agent relaying the human's words, or the UI).
    pub by: String,
    pub text: String,
    pub about: Option<String>,
    pub sentiment: Option<String>,
}

impl Feedback {
    /// Reads a `feedback` event.
    pub fn from_entry(e: &Entry) -> Option<Feedback> {
        let Action::Event { what, detail } = &e.action else {
            return None;
        };
        if what != "feedback" {
            return None;
        }
        let s = |k: &str| detail.get(k).and_then(|v| v.as_str()).map(str::to_owned);
        Some(Feedback {
            seq: e.seq,
            at_ms: e.at_ms,
            by: e.actor.name.clone(),
            text: s("text")?,
            about: s("about"),
            sentiment: s("sentiment"),
        })
    }
}

impl TasteProfile {
    /// Learns the profile from a whole log, oldest entry first.
    pub fn build(entries: &[Entry]) -> TasteProfile {
        let mut b = TasteBuilder::default();
        b.catch_up(entries);
        b.profile()
    }

    /// The part of the profile about one device kind.
    pub fn device(&self, kind: &str) -> Option<&DeviceTaste> {
        self.devices.iter().find(|d| d.kind == kind)
    }
}

/// What became of every agent step, oldest first.
pub fn agent_edit_fates(entries: &[Entry]) -> Vec<EditFate> {
    let mut b = TasteBuilder::default();
    b.catch_up(entries);
    b.fates()
}

/// A profile learnt incrementally: keep one around and [`TasteBuilder::catch_up`] with the
/// whole log each time; only entries it has not seen are replayed, unless the log was rewritten
/// under it (a forget, a rotation dropping the oldest file), which starts it over.
#[derive(Clone, Default)]
pub struct TasteBuilder {
    replay: Replay,
    learner: Learner,
    /// (seq, at_ms) of every entry fed, in order: how a rewritten log is told apart.
    fed: Vec<(u64, u64)>,
    /// Which entries are learnt from; the others are only replayed.
    scope: Scope,
    /// Whether the last entry fed was in scope.
    inside: bool,
}

/// Which entries of the log a profile learns from: one project or a few (a genre is the
/// projects tagged with it), and only what came after a reset. Entries outside it are still
/// replayed, so the project state stays right, but teach nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Scope {
    /// Only entries logged in these projects (by name); empty: every project.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub projects: Vec<String>,
    /// Only entries logged at or after this (Unix ms).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since_ms: Option<u64>,
}

impl Scope {
    /// Every entry.
    pub fn all() -> Scope {
        Scope::default()
    }

    pub fn is_all(&self) -> bool {
        self.projects.is_empty() && self.since_ms.is_none()
    }

    /// Whether `e` is learnt from.
    pub fn admits(&self, e: &Entry) -> bool {
        self.since_ms.is_none_or(|t| e.at_ms >= t)
            && (self.projects.is_empty() || self.projects.iter().any(|p| *p == e.project))
    }

    fn keeps_project(&self, name: &str) -> bool {
        self.projects.is_empty() || self.projects.iter().any(|p| p == name)
    }
}

impl TasteBuilder {
    /// A builder that learns only from the entries `scope` admits.
    pub fn scoped(scope: Scope) -> TasteBuilder {
        let mut b = TasteBuilder {
            scope,
            ..Default::default()
        };
        // After a reset a project counts only once it is worked on again: its state as it
        // stands still holds what was done before.
        b.learner.require_edit = b.scope.since_ms.is_some();
        b
    }

    pub fn scope(&self) -> &Scope {
        &self.scope
    }

    /// Entries learnt from so far.
    pub fn fed(&self) -> usize {
        self.fed.len()
    }

    /// Learns from one more entry, the next in the log.
    pub fn feed(&mut self, e: &Entry) {
        let v = self.replay.feed(e);
        let admit = self.scope.admits(e);
        if admit {
            self.learner.visit(&v);
        } else if self.inside {
            // Leaving the scope is a project boundary: what was there was kept as it was.
            self.learner.leave(v.before);
        }
        self.inside = admit;
        self.fed.push((e.seq, e.at_ms));
    }

    /// Brings the builder up to `entries`, the whole log oldest first: feeds only the new tail
    /// when what it learnt from is still the log's start, else learns everything again.
    pub fn catch_up(&mut self, entries: &[Entry]) {
        let n = self.fed.len();
        let same_start = n <= entries.len()
            && n.checked_sub(1).is_none_or(|last| {
                // The first and last entries learnt from are where they were, and so is one in
                // the middle: cheap, and a forget or a rotation moves at least one of them.
                [0, n / 2, last].iter().all(|&i| {
                    let e = &entries[i];
                    self.fed[i] == (e.seq, e.at_ms)
                })
            });
        if !same_start {
            *self = TasteBuilder::scoped(std::mem::take(&mut self.scope));
        }
        for e in &entries[self.fed.len()..] {
            self.feed(e);
        }
    }

    /// The profile as of the entries fed so far.
    pub fn profile(&self) -> TasteProfile {
        let mut l = self.learner.clone();
        // A project loaded into the scope ended one outside it: that one is not learnt from.
        l.finals.retain(|name, _| self.scope.keeps_project(name));
        let last = self.inside.then(|| self.replay.project());
        l.finish(last, self.replay.drift())
    }

    /// What became of every agent step fed so far, oldest first.
    pub fn fates(&self) -> Vec<EditFate> {
        let mut l = self.learner.clone();
        l.close_fates();
        l.fates
    }
}

// --- Learning -------------------------------------------------------------------------------

#[derive(Clone, Default)]
struct Life {
    kind: String,
    added_by: Option<ActorKind>,
    alive: bool,
    removed_by_undo: bool,
    params: BTreeMap<String, f32>,
    preset: Option<String>,
    /// When it was added, last seen alive at the end of its project, or removed.
    ended_ms: u64,
}

#[derive(Debug, Clone, PartialEq)]
enum Field {
    Tempo,
    MasterVolume,
    TrackVolume(Id),
    TrackPan(Id),
    TrackMute(Id),
    Param(Id, String),
    Bypass(Id),
}

#[derive(Clone)]
struct OpenStep {
    step: StepId,
    seq: u64,
    at_ms: u64,
    agent: String,
    command_type: String,
    commands: usize,
    about: String,
    created: HashSet<Id>,
    /// Value each touched field had before the agent changed it (None: unset / default).
    fields: Vec<(Field, Option<f64>)>,
    undone_by: Option<(ActorKind, u64)>,
    reverted: Option<u64>,
    adjusted: Option<u64>,
}

impl OpenStep {
    fn fate(&self) -> (Fate, Option<u64>) {
        match (self.undone_by, self.reverted, self.adjusted) {
            (Some((ActorKind::Human, s)), _, _) => (Fate::Undone, Some(s)),
            (Some((ActorKind::Agent, s)), _, _) => (Fate::Withdrawn, Some(s)),
            (None, Some(s), _) => (Fate::Reverted, Some(s)),
            (None, None, Some(s)) => (Fate::Adjusted, Some(s)),
            _ => (Fate::Kept, None),
        }
    }
}

#[derive(Clone, Default)]
struct Learner {
    entries: usize,
    first_ms: u64,
    last_ms: Option<u64>,
    sessions: usize,
    human_actions: usize,
    agent_actions: usize,
    human_commands: HashMap<String, usize>,
    human_events: HashMap<String, usize>,
    lives: HashMap<Id, Life>,
    ended: Vec<Life>,
    /// kind → param → human tweaks.
    tweaks: HashMap<String, HashMap<String, usize>>,
    /// kind → preset → (browsed, loaded).
    presets: HashMap<String, HashMap<String, (usize, usize)>>,
    /// (kind, preset) → times another preset was loaded over it on the same device.
    replaced: HashMap<(String, String), usize>,
    /// Project name → the project as last left, and when.
    finals: BTreeMap<String, (Project, u64)>,
    open: Vec<OpenStep>,
    fates: Vec<EditFate>,
    feedback: Vec<Feedback>,
    /// Agent values the human changed to others.
    adjustments: Vec<crate::adjust::Adjustment>,
    /// Keep a project's final state only once it was edited in scope (after a reset).
    require_edit: bool,
    /// Projects (by name) a command was applied to.
    edited: HashSet<String>,
}

impl Learner {
    fn visit(&mut self, v: &Visit) {
        let e = v.entry;
        self.entries += 1;
        let prev_ms = self.last_ms.unwrap_or(e.at_ms);
        // Nothing was learnt before the first entry (of a scope): nothing to keep at its start.
        let first = self.last_ms.is_none();
        match self.last_ms {
            None => {
                self.first_ms = e.at_ms;
                self.sessions = 1;
            }
            Some(last) if e.at_ms.saturating_sub(last) > DEFAULT_SESSION_GAP_MS => {
                self.sessions += 1;
                self.keep_final(v.before, last);
            }
            _ => {}
        }
        self.last_ms = Some(e.at_ms);
        let human = e.actor.kind == ActorKind::Human;
        if human {
            self.human_actions += 1;
        } else {
            self.agent_actions += 1;
        }

        // A project replaced under the log (a load, or a restart the replay detected): what was
        // there was kept, not removed.
        let replaced = match v.kind {
            VisitKind::Event { reset } => reset,
            VisitKind::Applied { .. } => v.after.next_id < v.before.next_id,
            _ => false,
        };
        if replaced && !first {
            self.keep_final(v.before, prev_ms);
            self.end_all_lives(v.before, prev_ms);
            self.close_fates();
        }

        match (&e.action, v.kind) {
            (
                Action::Command {
                    command, outcome, ..
                },
                VisitKind::Applied { step, .. },
            ) => {
                self.edited.insert(v.after.name.clone());
                let ctype = command_type(command);
                if human {
                    *self.human_commands.entry(ctype.clone()).or_default() += 1;
                    self.count_tweaks(v, command);
                    self.judge_agent_steps(v, command);
                } else {
                    self.track_agent_step(v, step, command, &ctype, &outcome.created);
                }
                if let Command::SetInstrument { kind, .. } | Command::AddEffect { kind, .. } =
                    command
                {
                    if let Some(&id) = outcome.created.first() {
                        self.begin_life(id, kind, e.actor.kind, e.at_ms);
                    }
                }
                if !replaced {
                    self.diff_lives(v, false);
                }
            }
            (Action::Undo, VisitKind::Undo { step }) => {
                if let Some(s) = step.and_then(|s| self.open.iter_mut().find(|o| o.step == s)) {
                    s.undone_by = Some((e.actor.kind, e.seq));
                }
                self.diff_lives(v, true);
            }
            (Action::Redo, VisitKind::Redo { step }) => {
                if let Some(s) = step.and_then(|s| self.open.iter_mut().find(|o| o.step == s)) {
                    s.undone_by = None;
                }
                self.diff_lives(v, false);
            }
            (Action::Event { what, detail }, _) => {
                if human {
                    *self.human_events.entry(what.clone()).or_default() += 1;
                }
                self.note_preset(what, detail);
                if let Some(f) = Feedback::from_entry(e) {
                    self.feedback.push(f);
                }
            }
            _ => {}
        }
    }

    fn begin_life(&mut self, id: Id, kind: &str, by: ActorKind, at_ms: u64) {
        if let Some(old) = self.lives.remove(&id) {
            self.ended.push(old);
        }
        self.lives.insert(
            id,
            Life {
                kind: kind.to_owned(),
                added_by: Some(by),
                alive: true,
                ended_ms: at_ms,
                ..Default::default()
            },
        );
    }

    /// Devices that vanished or came back with this entry.
    fn diff_lives(&mut self, v: &Visit, by_undo: bool) {
        let before = device_map(v.before);
        let after = device_map(v.after);
        for (id, life) in self.lives.iter_mut() {
            match (before.get(id), after.get(id)) {
                (Some(d), None) if life.alive => {
                    life.alive = false;
                    life.removed_by_undo = by_undo;
                    life.params.clone_from(&d.params);
                    life.ended_ms = v.entry.at_ms;
                }
                (None, Some(_)) if !life.alive => {
                    life.alive = true;
                    life.removed_by_undo = false;
                }
                _ => {}
            }
        }
    }

    /// Ends every life at a project boundary: what was alive was kept as `project` has it.
    fn end_all_lives(&mut self, project: &Project, at_ms: u64) {
        for (id, mut life) in self.lives.drain() {
            if life.alive {
                if let Some(d) = project.device(id) {
                    life.params.clone_from(&d.params);
                }
                life.ended_ms = life.ended_ms.max(at_ms);
            }
            self.ended.push(life);
        }
    }

    fn count_tweaks(&mut self, v: &Visit, command: &Command) {
        let (device, params): (Id, Vec<&String>) = match command {
            Command::SetParam { device, param, .. } => (*device, vec![param]),
            Command::SetParams { device, params } => (*device, params.keys().collect()),
            _ => return,
        };
        let Some(kind) = v.device_kind(device) else {
            return;
        };
        let per = self.tweaks.entry(kind.to_owned()).or_default();
        for p in params {
            *per.entry(p.clone()).or_default() += 1;
        }
    }

    fn note_preset(&mut self, what: &str, detail: &serde_json::Value) {
        let s = |k: &str| detail.get(k).and_then(|v| v.as_str());
        let (Some(kind), Some(preset)) = (s("kind"), s("preset")) else {
            return;
        };
        let counts = self
            .presets
            .entry(kind.to_owned())
            .or_default()
            .entry(preset.to_owned())
            .or_default();
        match what {
            "preset_browse" => counts.0 += 1,
            "preset_load" => {
                counts.1 += 1;
                let device = detail.get("device").and_then(|d| d.as_u64());
                if let Some(life) = device.and_then(|d| self.lives.get_mut(&d)) {
                    if let Some(old) = life.preset.replace(preset.to_owned()) {
                        if old != preset {
                            *self.replaced.entry((kind.to_owned(), old)).or_default() += 1;
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn keep_final(&mut self, project: &Project, at_ms: u64) {
        if self.require_edit && !self.edited.contains(&project.name) {
            return;
        }
        if !project.tracks.is_empty() {
            self.finals
                .insert(project.name.clone(), (project.clone(), at_ms));
        }
    }

    // --- Agent steps ---

    fn track_agent_step(
        &mut self,
        v: &Visit,
        step: StepId,
        command: &Command,
        ctype: &str,
        created: &[Id],
    ) {
        let e = v.entry;
        let i = match self.open.iter().position(|o| o.step == step) {
            Some(i) => i,
            None => {
                if self.open.len() >= OPEN_STEPS_LIMIT {
                    let old = self.open.remove(0);
                    self.close(old);
                }
                self.open.push(OpenStep {
                    step,
                    seq: e.seq,
                    at_ms: e.at_ms,
                    agent: e.actor.name.clone(),
                    command_type: ctype.to_owned(),
                    commands: 0,
                    about: about(v, command),
                    created: HashSet::new(),
                    fields: Vec::new(),
                    undone_by: None,
                    reverted: None,
                    adjusted: None,
                });
                self.open.len() - 1
            }
        };
        let s = &mut self.open[i];
        s.commands += 1;
        s.created.extend(created.iter().copied());
        for f in fields(command) {
            if !s.fields.iter().any(|(g, _)| *g == f) {
                let prev = value_of(v.before, &f);
                s.fields.push((f, prev));
            }
        }
    }

    /// A human command: does it change back, change, or remove what an agent did?
    fn judge_agent_steps(&mut self, v: &Visit, command: &Command) {
        if self.open.is_empty() {
            return;
        }
        let seq = v.entry.seq;
        let touched = fields(command);
        let gone: HashSet<Id> = if self.open.iter().any(|o| !o.created.is_empty()) {
            let after = ids_of(v.after);
            ids_of(v.before).difference(&after).copied().collect()
        } else {
            HashSet::new()
        };
        // One human edit is one adjustment, however many agent steps touched the field.
        let mut recorded: Vec<Field> = Vec::new();
        for s in self.open.iter_mut().filter(|s| s.undone_by.is_none()) {
            if s.created.iter().any(|id| gone.contains(id)) {
                s.reverted.get_or_insert(seq);
            }
            for f in &touched {
                if let Some(i) = s.fields.iter().position(|(g, _)| g == f) {
                    let (_, prev) = s.fields.remove(i);
                    let now = value_of(v.after, f);
                    if approx_eq(prev, now) {
                        s.reverted.get_or_insert(seq);
                    } else {
                        s.adjusted.get_or_insert(seq);
                        // What the agent left, and what the human made of it.
                        if recorded.contains(f) {
                            continue;
                        }
                        recorded.push(f.clone());
                        if let (Some(key), Some(from), Some(to)) =
                            (adjust_key(v, f), value_of(v.before, f), now)
                        {
                            let abs = |x: f64| {
                                if matches!(f, Field::TrackPan(_)) {
                                    x.abs()
                                } else {
                                    x
                                }
                            };
                            self.adjustments.push(crate::adjust::Adjustment {
                                key,
                                agent: s.agent.clone(),
                                from: abs(from),
                                to: abs(to),
                                at_ms: v.entry.at_ms,
                            });
                        }
                    }
                }
            }
        }
    }

    fn close(&mut self, s: OpenStep) {
        let (fate, decided_by) = s.fate();
        self.fates.push(EditFate {
            seq: s.seq,
            at_ms: s.at_ms,
            agent: s.agent,
            command_type: s.command_type,
            commands: s.commands,
            about: s.about,
            fate,
            decided_by,
        });
    }

    fn close_fates(&mut self) {
        for s in std::mem::take(&mut self.open) {
            self.close(s);
        }
        self.fates.sort_by_key(|f| f.seq);
    }

    /// The log leaves the scope: ends the scoped project's lives and agent steps as `project`
    /// has them.
    fn leave(&mut self, project: &Project) {
        let at = self.last_ms.unwrap_or(0);
        self.keep_final(project, at);
        self.end_all_lives(project, at);
        self.close_fates();
    }

    /// The profile; `last` is the project as it is now, when the log ends inside the scope.
    fn finish(mut self, last: Option<&Project>, drift: usize) -> TasteProfile {
        let now = self.last_ms.unwrap_or(0);
        if let Some(last) = last {
            self.keep_final(last, now);
            self.end_all_lives(last, now);
        }
        self.close_fates();
        let r = Recency::new(now);
        let finals: Vec<(&Project, f64)> = self
            .finals
            .values()
            .map(|(p, at)| (p, r.weight(*at)))
            .collect();
        let mut feedback = std::mem::take(&mut self.feedback);
        feedback.drain(..feedback.len().saturating_sub(FEEDBACK_LIMIT));
        TasteProfile {
            span: Span {
                entries: self.entries,
                first_ms: self.first_ms,
                last_ms: self.last_ms.unwrap_or(0),
                sessions: self.sessions,
                projects: finals.len(),
                human_actions: self.human_actions,
                agent_actions: self.agent_actions,
                human_commands: top(&self.human_commands, usize::MAX),
                human_events: top(&self.human_events, usize::MAX),
                drift,
            },
            devices: self.device_tastes(&r),
            tempo: Stats::weighted(
                &finals
                    .iter()
                    .map(|(p, w)| (p.tempo_bpm, *w))
                    .collect::<Vec<_>>(),
            ),
            time_signatures: top(
                &tally(
                    finals
                        .iter()
                        .map(|(p, _)| format!("{}/{}", p.time_signature.0, p.time_signature.1)),
                ),
                TOP,
            ),
            notes: note_taste(&finals),
            mix: mix_taste(&finals),
            roles: role_tastes(&finals),
            agents: self.acceptance(&r),
            feedback,
            adjustments: crate::adjust::habits(&self.adjustments, now),
        }
    }

    fn device_tastes(&self, r: &Recency) -> Vec<DeviceTaste> {
        let mut by_kind: BTreeMap<&str, DeviceTaste> = BTreeMap::new();
        let mut settled: HashMap<(&str, &str), Vec<(f64, f64)>> = HashMap::new();
        // kind → (weighted kept, weighted judged).
        let mut recent: HashMap<&str, (f64, f64)> = HashMap::new();
        let mut preset_fate: HashMap<(&str, &str), (usize, usize)> = HashMap::new();
        for life in &self.ended {
            let t = by_kind.entry(&life.kind).or_insert_with(|| DeviceTaste {
                kind: life.kind.clone(),
                ..Default::default()
            });
            match life.added_by {
                Some(ActorKind::Human) => t.added_by_human += 1,
                Some(ActorKind::Agent) => t.added_by_agent += 1,
                None => {}
            }
            t.added += 1;
            t.last_used_ms = t.last_used_ms.max(life.ended_ms);
            let w = r.weight(life.ended_ms);
            let rk = recent.entry(&life.kind).or_default();
            rk.1 += w;
            if life.alive {
                rk.0 += w;
            }
            let pf = life
                .preset
                .as_deref()
                .map(|p| preset_fate.entry((&life.kind, p)).or_default());
            if life.alive {
                t.kept += 1;
                for (p, val) in &life.params {
                    settled
                        .entry((&life.kind, p))
                        .or_default()
                        .push((*val as f64, w));
                }
                if let Some(pf) = pf {
                    pf.0 += 1;
                }
            } else {
                if life.removed_by_undo {
                    t.undone += 1;
                } else {
                    t.removed += 1;
                }
                if let Some(pf) = pf {
                    pf.1 += 1;
                }
            }
        }
        for kind in self.presets.keys() {
            by_kind.entry(kind).or_insert_with(|| DeviceTaste {
                kind: kind.clone(),
                ..Default::default()
            });
        }
        for (kind, per) in &self.tweaks {
            let t = by_kind.entry(kind).or_insert_with(|| DeviceTaste {
                kind: kind.clone(),
                ..Default::default()
            });
            for (p, n) in per {
                t.params.entry(p.clone()).or_default().human_tweaks = *n;
            }
        }
        let mut out: Vec<DeviceTaste> = by_kind
            .into_values()
            .map(|mut t| {
                t.kept_ratio = ratio(t.kept, t.kept + t.removed + t.undone);
                if let Some((kept, judged)) = recent.get(t.kind.as_str()) {
                    t.recent_kept_ratio = if *judged > 0.0 { kept / judged } else { 0.0 };
                }
                for ((kind, p), vals) in &settled {
                    if *kind == t.kind {
                        t.params.entry((*p).to_owned()).or_default().settled =
                            Stats::weighted(vals);
                    }
                }
                if let Some(presets) = self.presets.get(&t.kind) {
                    t.presets = presets
                        .iter()
                        .map(|(name, (browsed, loaded))| {
                            let (kept, removed) = preset_fate
                                .get(&(t.kind.as_str(), name.as_str()))
                                .copied()
                                .unwrap_or_default();
                            PresetTaste {
                                name: name.clone(),
                                browsed: *browsed,
                                loaded: *loaded,
                                kept,
                                removed,
                                replaced: self
                                    .replaced
                                    .get(&(t.kind.clone(), name.clone()))
                                    .copied()
                                    .unwrap_or(0),
                            }
                        })
                        .collect();
                    t.presets.sort_by(|a, b| {
                        (b.kept, b.loaded, b.browsed)
                            .cmp(&(a.kept, a.loaded, a.browsed))
                            .then_with(|| a.name.cmp(&b.name))
                    });
                }
                t
            })
            .collect();
        out.sort_by(|a, b| {
            (b.added, b.kept)
                .cmp(&(a.added, a.kept))
                .then_with(|| a.kind.cmp(&b.kind))
        });
        out
    }

    fn acceptance(&self, r: &Recency) -> Vec<AgentAcceptance> {
        let mut by_agent: BTreeMap<&str, AgentAcceptance> = BTreeMap::new();
        // agent → (weighted kept, weighted judged).
        let mut recent: HashMap<&str, (f64, f64)> = HashMap::new();
        for f in &self.fates {
            let a = by_agent.entry(&f.agent).or_insert_with(|| AgentAcceptance {
                agent: f.agent.clone(),
                ..Default::default()
            });
            a.last_ms = a.last_ms.max(f.at_ms);
            if f.fate != Fate::Withdrawn {
                let w = r.weight(f.at_ms);
                let rk = recent.entry(&f.agent).or_default();
                rk.1 += w;
                if f.fate == Fate::Kept {
                    rk.0 += w;
                }
            }
            a.fates.add(f.fate);
            a.by_command
                .entry(f.command_type.clone())
                .or_default()
                .add(f.fate);
        }
        by_agent
            .into_values()
            .map(|mut a| {
                a.acceptance = a.fates.acceptance();
                a.survival = ratio(a.fates.kept + a.fates.adjusted, a.fates.steps);
                if let Some((kept, judged)) = recent.get(a.agent.as_str()) {
                    a.recent_acceptance = if *judged > 0.0 { kept / judged } else { 0.0 };
                }
                a
            })
            .collect()
    }
}

// --- Reading projects ------------------------------------------------------------------------

fn device_map(p: &Project) -> HashMap<Id, &Device> {
    let mut m = HashMap::new();
    for t in &p.tracks {
        if let Some(d) = &t.instrument {
            m.insert(d.id, d);
        }
        for d in &t.bus.effects {
            m.insert(d.id, d);
        }
    }
    for d in &p.master.effects {
        m.insert(d.id, d);
    }
    m
}

/// Every id in a project: tracks, clips, notes, devices.
fn ids_of(p: &Project) -> HashSet<Id> {
    let mut s: HashSet<Id> = device_map(p).into_keys().collect();
    s.extend(p.tracks.iter().map(|t| t.id));
    for c in &p.clips {
        s.insert(c.id);
        if let ClipContent::Midi { notes } = &c.content {
            s.extend(notes.iter().map(|n| n.id));
        }
    }
    s
}

/// The scalar values a command sets.
fn fields(c: &Command) -> Vec<Field> {
    let f = match c {
        Command::SetTempo { .. } => Field::Tempo,
        Command::SetMasterVolume { .. } => Field::MasterVolume,
        Command::SetTrackVolume { track, .. } => Field::TrackVolume(*track),
        Command::SetTrackPan { track, .. } => Field::TrackPan(*track),
        Command::SetTrackMute { track, .. } => Field::TrackMute(*track),
        Command::SetBypass { device, .. } => Field::Bypass(*device),
        Command::SetParam { device, param, .. } => Field::Param(*device, param.clone()),
        Command::SetParams { device, params } => {
            return params
                .keys()
                .map(|p| Field::Param(*device, p.clone()))
                .collect()
        }
        _ => return Vec::new(),
    };
    vec![f]
}

/// The key an adjustment of `f` is learnt under; none for switches (mute, bypass).
fn adjust_key(v: &Visit, f: &Field) -> Option<String> {
    Some(match f {
        Field::Tempo => "tempo".into(),
        Field::MasterVolume => "mix:master_level".into(),
        Field::TrackVolume(_) => "mix:level".into(),
        Field::TrackPan(_) => "mix:width".into(),
        Field::Param(d, p) => format!("param:{}/{p}", v.device_kind(*d)?),
        Field::TrackMute(_) | Field::Bypass(_) => return None,
    })
}

fn value_of(p: &Project, f: &Field) -> Option<f64> {
    let b = |x: bool| if x { 1.0 } else { 0.0 };
    match f {
        Field::Tempo => Some(p.tempo_bpm),
        Field::MasterVolume => Some(p.master.volume_db as f64),
        Field::TrackVolume(t) => p.track(*t).map(|t| t.bus.volume_db as f64),
        Field::TrackPan(t) => p.track(*t).map(|t| t.bus.pan as f64),
        Field::TrackMute(t) => p.track(*t).map(|t| b(t.mute)),
        Field::Bypass(d) => p.device(*d).map(|d| b(d.bypass)),
        Field::Param(d, name) => p
            .device(*d)
            .and_then(|d| d.params.get(name))
            .map(|v| *v as f64),
    }
}

fn approx_eq(a: Option<f64>, b: Option<f64>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => (a - b).abs() <= 1e-4 * a.abs().max(b.abs()).max(1.0),
        (None, None) => true,
        _ => false,
    }
}

/// A short name for what a command touches.
fn about(v: &Visit, c: &Command) -> String {
    if let Command::SetInstrument { kind, .. } | Command::AddEffect { kind, .. } = c {
        return kind.clone();
    }
    let json = serde_json::to_value(c).unwrap_or_default();
    let id = |k: &str| json.get(k).and_then(|x| x.as_u64());
    if let Some(d) = id("device") {
        let kind = v.device_kind(d).unwrap_or("device");
        return match c {
            Command::SetParam { param, .. } => format!("{kind} {param}"),
            _ => kind.to_owned(),
        };
    }
    if let Some(t) = id("track") {
        return format!("track {t}");
    }
    if let Some(c) = id("clip") {
        return format!("clip {c}");
    }
    "project".into()
}

fn is_drums(p: &Project, track: Id) -> bool {
    p.track(track).is_some_and(|t| {
        t.instrument
            .as_ref()
            .is_some_and(|d| d.kind.contains("drum") || d.kind.contains("perc"))
            || role_of(&t.name) == Some("drums")
    })
}

/// Words in track names that say which part a track plays, first match wins.
const ROLE_WORDS: &[(&str, &[&str])] = &[
    (
        "drums",
        &[
            "drum", "kick", "snare", "hat", "hihat", "perc", "beat", "909", "clap", "tom",
            "cymbal", "ride",
        ],
    ),
    ("bass", &["bass", "sub", "low end"]),
    ("lead", &["lead", "melody", "solo", "hook", "topline"]),
    (
        "pad",
        &["pad", "string", "atmo", "ambient", "drone", "choir"],
    ),
    ("chords", &["chord", "stab"]),
    (
        "keys",
        &[
            "key", "piano", "organ", "rhodes", "ep", "epiano", "clav", "wurli",
        ],
    ),
    ("arp", &["arp", "sequence", "seq"]),
    ("pluck", &["pluck", "bell", "mallet", "marimba"]),
    ("vocal", &["vox", "vocal", "voice"]),
    ("fx", &["fx", "riser", "sweep", "noise", "impact"]),
];

/// The role a track name says it plays (`"Sub Bass 2"` → `bass`), if any. Words match whole
/// (`"ep"`, `"seq"`) or as a prefix of a longer word (`"strings"`, `"chords"`, `"drums"`).
pub fn role_of(track_name: &str) -> Option<&'static str> {
    let name = track_name.to_lowercase();
    let words: Vec<&str> = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    ROLE_WORDS.iter().find_map(|(role, keys)| {
        let hit = keys.iter().any(|k| {
            if k.contains(' ') {
                name.contains(k)
            } else {
                words.iter().any(|w| word_matches(w, k))
            }
        });
        hit.then_some(*role)
    })
}

/// Short keys match whole words, or with a plural or a number (`"hats"`, `"ep2"`); longer ones
/// also start longer words (`"strings"`).
fn word_matches(word: &str, key: &str) -> bool {
    match word.strip_prefix(key) {
        None => false,
        Some(rest) if key.len() <= 3 => rest == "s" || rest.chars().all(|c| c.is_ascii_digit()),
        Some(_) => true,
    }
}

/// Notes gathered with the weight of the project they came from.
#[derive(Default)]
struct NoteSet {
    pitches: Vec<(f64, f64)>,
    vels: Vec<(f64, f64)>,
    lens: Vec<(f64, f64)>,
    count: usize,
}

impl NoteSet {
    fn add(&mut self, n: &studio_core::Note, w: f64, pitched: bool) {
        self.count += 1;
        self.vels.push((n.velocity as f64, w));
        self.lens.push((n.length, w));
        if pitched {
            self.pitches.push((n.pitch as f64, w));
        }
    }

    fn range(&self, name: &str) -> NoteRange {
        let pitch = Stats::weighted(&self.pitches);
        NoteRange {
            name: name.to_owned(),
            notes: self.count,
            lowest: pitch.as_ref().map(|s| note_name(s.min as u8)),
            highest: pitch.as_ref().map(|s| note_name(s.max as u8)),
            pitch,
            velocity: Stats::weighted(&self.vels),
            length_beats: Stats::weighted(&self.lens),
        }
    }
}

fn note_taste(finals: &[(&Project, f64)]) -> NoteTaste {
    let mut all = NoteSet::default();
    let mut by_kind: BTreeMap<String, NoteSet> = BTreeMap::new();
    let mut all_pc = [0.0f64; 12];
    let mut keys: HashMap<String, usize> = HashMap::new();
    let mut scales: HashMap<String, usize> = HashMap::new();
    for (p, w) in finals {
        let mut pc = [0.0f64; 12];
        // The notes at the earliest start: where the song sets its key.
        let mut opening: (f64, Vec<u8>) = (f64::INFINITY, Vec::new());
        for c in &p.clips {
            let ClipContent::Midi { notes } = &c.content else {
                continue;
            };
            let drums = is_drums(p, c.track);
            let kind = p
                .track(c.track)
                .and_then(|t| t.instrument.as_ref())
                .map(|d| d.kind.clone());
            for n in notes {
                all.add(n, *w, !drums);
                if let Some(k) = &kind {
                    // Drum notes pick sounds, not pitches: their range is still worth knowing.
                    by_kind.entry(k.clone()).or_default().add(n, *w, true);
                }
                if !drums {
                    pc[(n.pitch % 12) as usize] += n.length.max(0.0);
                    let at = c.start + n.start;
                    if at < opening.0 - 1e-9 {
                        opening = (at, Vec::new());
                    }
                    if at <= opening.0 + 1e-9 {
                        opening.1.push(n.pitch);
                    }
                }
            }
        }
        let bass = opening_root(&opening.1);
        if let Some(k) = detect_key_with_bass(&pc, bass) {
            if let Some((tonic, sc)) = scale_centre(&pc, k.tonic, bass) {
                *scales
                    .entry(format!("{} {}", NOTE_NAMES[tonic as usize], sc.name))
                    .or_default() += 1;
            }
            *keys.entry(k.name).or_default() += 1;
        }
        for i in 0..12 {
            all_pc[i] += pc[i] * w;
        }
    }
    let total: f64 = all_pc.iter().sum();
    let mut by_instrument: Vec<NoteRange> = by_kind.iter().map(|(k, set)| set.range(k)).collect();
    by_instrument.sort_by(|a, b| b.notes.cmp(&a.notes).then_with(|| a.name.cmp(&b.name)));
    let r = all.range("");
    NoteTaste {
        notes: r.notes,
        lowest: r.lowest,
        highest: r.highest,
        pitch: r.pitch,
        velocity: r.velocity,
        length_beats: r.length_beats,
        pitch_classes: if total > 0.0 {
            all_pc.iter().map(|x| x / total).collect()
        } else {
            Vec::new()
        },
        overall_key: overall_key(&all_pc, &keys),
        keys: top(&keys, TOP),
        scales: top(&scales, TOP),
        by_instrument,
    }
}

fn mix_taste(finals: &[(&Project, f64)]) -> MixTaste {
    let (mut vols, mut pans, mut fx) = (Vec::new(), Vec::new(), Vec::new());
    let mut chains = HashMap::new();
    let mut master_chains = HashMap::new();
    let mut kinds = HashMap::new();
    let mut master = Vec::new();
    for (p, w) in finals {
        for t in &p.tracks {
            vols.push((t.bus.volume_db as f64, *w));
            pans.push((t.bus.pan.abs() as f64, *w));
            fx.push((t.bus.effects.len() as f64, *w));
            if !t.bus.effects.is_empty() {
                *chains.entry(chain(&t.bus.effects)).or_default() += 1;
            }
            for d in &t.bus.effects {
                *kinds.entry(d.kind.clone()).or_default() += 1;
            }
        }
        master.push((p.master.volume_db as f64, *w));
        if !p.master.effects.is_empty() {
            *master_chains.entry(chain(&p.master.effects)).or_default() += 1;
        }
    }
    MixTaste {
        tracks: vols.len(),
        panned_share: ratio(pans.iter().filter(|p| p.0 > 0.05).count(), pans.len()),
        track_volume_db: Stats::weighted(&vols),
        pan_abs: Stats::weighted(&pans),
        effects_per_track: Stats::weighted(&fx),
        master_volume_db: Stats::weighted(&master),
        chains: top(&chains, TOP),
        master_chains: top(&master_chains, TOP),
        track_effects: top(&kinds, TOP),
    }
}

fn role_tastes(finals: &[(&Project, f64)]) -> Vec<RoleTaste> {
    #[derive(Default)]
    struct Acc {
        tracks: usize,
        instruments: HashMap<String, usize>,
        chains: HashMap<String, usize>,
        vols: Vec<(f64, f64)>,
        pans: Vec<(f64, f64)>,
        notes: NoteSet,
    }
    let mut roles: BTreeMap<&'static str, Acc> = BTreeMap::new();
    for (p, w) in finals {
        for t in &p.tracks {
            let Some(role) = role_of(&t.name) else {
                continue;
            };
            let a = roles.entry(role).or_default();
            a.tracks += 1;
            if let Some(d) = &t.instrument {
                *a.instruments.entry(d.kind.clone()).or_default() += 1;
            }
            if !t.bus.effects.is_empty() {
                *a.chains.entry(chain(&t.bus.effects)).or_default() += 1;
            }
            a.vols.push((t.bus.volume_db as f64, *w));
            a.pans.push((t.bus.pan as f64, *w));
            for c in p.clips.iter().filter(|c| c.track == t.id) {
                if let ClipContent::Midi { notes } = &c.content {
                    for n in notes {
                        a.notes.add(n, *w, true);
                    }
                }
            }
        }
    }
    let mut out: Vec<RoleTaste> = roles
        .into_iter()
        .map(|(role, a)| RoleTaste {
            role: role.to_owned(),
            tracks: a.tracks,
            instruments: top(&a.instruments, TOP),
            chains: top(&a.chains, TOP),
            volume_db: Stats::weighted(&a.vols),
            pan: Stats::weighted(&a.pans),
            notes: a.notes.range(role),
        })
        .collect();
    out.sort_by(|a, b| b.tracks.cmp(&a.tracks).then_with(|| a.role.cmp(&b.role)));
    out
}

fn chain(effects: &[Device]) -> String {
    effects
        .iter()
        .map(|d| d.kind.as_str())
        .collect::<Vec<_>>()
        .join(" > ")
}

const NOTE_NAMES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

/// MIDI note name, 60 = C4.
pub fn note_name(pitch: u8) -> String {
    format!(
        "{}{}",
        NOTE_NAMES[(pitch % 12) as usize],
        pitch as i32 / 12 - 1
    )
}

/// Krumhansl-Kessler key profiles.
const MAJOR: [f64; 12] = [
    6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88,
];
const MINOR: [f64; 12] = [
    6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17,
];

/// The best-fitting key for a pitch-class weight histogram (C first), if it has enough to go on.
pub fn detect_key(pc: &[f64; 12]) -> Option<Key> {
    if pc.iter().filter(|x| **x > 0.0).count() < 3 {
        return None;
    }
    let mut best: Option<Key> = None;
    for (scale, profile) in [("major", &MAJOR), ("minor", &MINOR)] {
        for tonic in 0..12 {
            let rotated: Vec<f64> = (0..12).map(|i| profile[(i + 12 - tonic) % 12]).collect();
            let r = correlation(pc, &rotated);
            if best.as_ref().is_none_or(|b| r > b.confidence) {
                best = Some(Key {
                    name: format!("{} {scale}", NOTE_NAMES[tonic]),
                    tonic: tonic as u8,
                    scale: scale.into(),
                    confidence: r,
                    in_key: 0.0,
                });
            }
        }
    }
    let total: f64 = pc.iter().sum();
    best.map(|mut k| {
        let steps = if k.scale == "major" {
            &MAJOR_SCALE
        } else {
            &MINOR_SCALE
        };
        let on: f64 = steps.iter().map(|s| pc[(k.tonic as usize + s) % 12]).sum();
        k.in_key = if total > 0.0 { on / total } else { 0.0 };
        k
    })
}

/// Scales a project's notes are matched against, as steps from the tonic. Smaller ones first
/// within a family, so a tune that keeps to five notes reads as pentatonic.
pub const SCALES: &[(&str, &[usize])] = &[
    ("major pentatonic", &[0, 2, 4, 7, 9]),
    ("minor pentatonic", &[0, 3, 5, 7, 10]),
    ("blues", &[0, 3, 5, 6, 7, 10]),
    ("major", &MAJOR_SCALE),
    ("minor", &MINOR_SCALE),
    ("dorian", &[0, 2, 3, 5, 7, 9, 10]),
    ("phrygian", &[0, 1, 3, 5, 7, 8, 10]),
    ("lydian", &[0, 2, 4, 6, 7, 9, 11]),
    ("mixolydian", &[0, 2, 4, 5, 7, 9, 10]),
    ("harmonic minor", &[0, 2, 3, 5, 7, 8, 11]),
    ("melodic minor", &[0, 2, 3, 5, 7, 9, 11]),
];

/// The scale a set of notes keeps to.
#[derive(Debug, Clone, PartialEq)]
pub struct ScaleFit {
    pub name: &'static str,
    /// Share of note time on the scale, 0 to 1.
    pub coverage: f64,
}

/// Note time off a scale that still counts as keeping to it (passing notes).
const SCALE_SLACK: f64 = 0.03;

/// The smallest scale on `tonic` that covers the notes (pitch-class weights, C first) as well
/// as the best one does, give or take passing notes. `None` with fewer than three pitch
/// classes, or when no scale covers 90% of the note time (chromatic music).
pub fn detect_scale(pc: &[f64; 12], tonic: u8) -> Option<ScaleFit> {
    let total: f64 = pc.iter().sum();
    if total <= 0.0 || pc.iter().filter(|x| **x > 0.0).count() < 3 {
        return None;
    }
    let fits: Vec<ScaleFit> = SCALES
        .iter()
        .map(|(name, steps)| ScaleFit {
            name,
            coverage: steps
                .iter()
                .map(|s| pc[(tonic as usize + s) % 12])
                .sum::<f64>()
                / total,
        })
        .collect();
    let best = fits.iter().map(|f| f.coverage).fold(0.0, f64::max);
    if best < 0.9 {
        return None;
    }
    let size = |f: &ScaleFit| {
        SCALES
            .iter()
            .find(|(n, _)| *n == f.name)
            .map_or(12, |(_, s)| s.len())
    };
    fits.into_iter()
        .filter(|f| f.coverage >= best - SCALE_SLACK)
        // The fewest notes that explain the tune; list order breaks ties (major, minor first).
        .min_by_key(|f| size(f))
}

/// The tonal centre and scale of a tune in `key_tonic`: the key's tonic, unless the first bass
/// note (a pitch class) is a mode of the same notes that fits as well and weighs more than the
/// key's tonic. D dorian has C major's notes; a tune that starts on D and dwells there reads as
/// D dorian, not C major.
pub fn scale_centre(pc: &[f64; 12], key_tonic: u8, bass: Option<u8>) -> Option<(u8, ScaleFit)> {
    let at_key = detect_scale(pc, key_tonic);
    let Some(b) = bass.filter(|b| *b != key_tonic && pc[*b as usize] > pc[key_tonic as usize])
    else {
        return at_key.map(|f| (key_tonic, f));
    };
    match (detect_scale(pc, b), &at_key) {
        (Some(m), Some(k)) if m.coverage >= k.coverage - SCALE_SLACK => Some((b, m)),
        (Some(m), None) => Some((b, m)),
        _ => at_key.map(|f| (key_tonic, f)),
    }
}

/// The pitch class a song opens on: the root of its first chord, whichever note of it is lowest (an
/// A minor with C at the bottom is still A), else the lowest note.
fn opening_root(pitches: &[u8]) -> Option<u8> {
    let lowest = pitches.iter().min()? % 12;
    let has = |pc: u8| pitches.iter().any(|p| p % 12 == pc % 12);
    (0..12)
        .map(|i| lowest + i)
        .find(|r| has(*r) && has(r + 7) && (has(r + 3) || has(r + 4)))
        .or(Some(lowest))
        .map(|r| r % 12)
}

/// The key of all the songs together. Their notes alone do not tell a minor key from its relative
/// major (A minor / C major); the songs, each read with its bass, do: the one more of them are in.
fn overall_key(pc: &[f64; 12], keys: &HashMap<String, usize>) -> Option<Key> {
    let best = detect_key(pc)?;
    let relative = (best.tonic + if best.scale == "major" { 9 } else { 3 }) % 12;
    let other = detect_key_with_bass(pc, Some(relative))?;
    let songs = |k: &Key| keys.get(&k.name).copied().unwrap_or(0);
    Some(if songs(&other) > songs(&best) {
        other
    } else {
        best
    })
}

/// Scores within this of each other are too close to call between a key and its relative.
const RELATIVE_MARGIN: f64 = 0.15;

/// Like [`detect_key`], but a relative major and minor (C major / A minor: the same notes)
/// that fit about as well are told apart by the first bass note, `bass` (a pitch class): the
/// one whose tonic it is wins.
pub fn detect_key_with_bass(pc: &[f64; 12], bass: Option<u8>) -> Option<Key> {
    let best = detect_key(pc)?;
    let Some(bass) = bass.filter(|b| *b != best.tonic) else {
        return Some(best);
    };
    let (tonic, scale, profile, steps) = if best.scale == "major" {
        ((best.tonic + 9) % 12, "minor", &MINOR, &MINOR_SCALE)
    } else {
        ((best.tonic + 3) % 12, "major", &MAJOR, &MAJOR_SCALE)
    };
    if tonic != bass {
        return Some(best);
    }
    let rotated: Vec<f64> = (0..12)
        .map(|i| profile[(i + 12 - tonic as usize) % 12])
        .collect();
    let r = correlation(pc, &rotated);
    if r < best.confidence - RELATIVE_MARGIN {
        return Some(best);
    }
    let total: f64 = pc.iter().sum();
    let on: f64 = steps.iter().map(|s| pc[(tonic as usize + s) % 12]).sum();
    Some(Key {
        name: format!("{} {scale}", NOTE_NAMES[tonic as usize]),
        tonic,
        scale: scale.into(),
        confidence: r,
        in_key: if total > 0.0 { on / total } else { 0.0 },
    })
}

const MAJOR_SCALE: [usize; 7] = [0, 2, 4, 5, 7, 9, 11];
const MINOR_SCALE: [usize; 7] = [0, 2, 3, 5, 7, 8, 10];

fn correlation(a: &[f64], b: &[f64]) -> f64 {
    let n = a.len() as f64;
    let (ma, mb) = (a.iter().sum::<f64>() / n, b.iter().sum::<f64>() / n);
    let (mut num, mut da, mut db) = (0.0, 0.0, 0.0);
    for (x, y) in a.iter().zip(b) {
        num += (x - ma) * (y - mb);
        da += (x - ma).powi(2);
        db += (y - mb).powi(2);
    }
    if da == 0.0 || db == 0.0 {
        0.0
    } else {
        num / (da * db).sqrt()
    }
}

fn ratio(a: usize, b: usize) -> f64 {
    if b == 0 {
        0.0
    } else {
        a as f64 / b as f64
    }
}

fn tally(items: impl Iterator<Item = String>) -> HashMap<String, usize> {
    let mut m = HashMap::new();
    for i in items {
        *m.entry(i).or_default() += 1;
    }
    m
}

fn top(m: &HashMap<String, usize>, n: usize) -> Vec<Count> {
    let mut v: Vec<Count> = m
        .iter()
        .map(|(name, count)| Count {
            name: name.clone(),
            count: *count,
        })
        .collect();
    v.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.name.cmp(&b.name)));
    v.truncate(n);
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};
    use studio_core::{ActionSink, Actor, NoteSpec, Session, Source, TrackKind};

    /// Runs commands through a real session, logging entries at a clock the test moves.
    struct Rig {
        s: Session,
        log: Arc<Mutex<Vec<Entry>>>,
        clock: Arc<AtomicU64>,
    }

    struct Sink(Arc<Mutex<Vec<Entry>>>, Arc<AtomicU64>);

    impl ActionSink for Sink {
        fn record(&mut self, actor: &Actor, source: Source, action: &Action, project: &Project) {
            let mut v = self.0.lock().unwrap();
            let at_ms = self.1.fetch_add(1_000, Ordering::Relaxed);
            let seq = v.len() as u64 + 1;
            v.push(Entry {
                seq,
                at_ms,
                actor: actor.clone(),
                source,
                action: action.clone(),
                project: project.name.clone(),
                tempo_bpm: project.tempo_bpm,
            });
        }
    }

    impl Rig {
        fn new() -> Rig {
            let log = Arc::new(Mutex::new(Vec::new()));
            let clock = Arc::new(AtomicU64::new(1_000_000));
            let s = Session::new(Project::default())
                .with_sink(Box::new(Sink(log.clone(), clock.clone())));
            Rig { s, log, clock }
        }
        fn human(&mut self, c: Command) -> Vec<Id> {
            self.s
                .execute(&Actor::human(), Source::Ui, c)
                .unwrap()
                .created
        }
        fn agent(&mut self, c: Command) -> Vec<Id> {
            self.s
                .execute(&Actor::agent("claude"), Source::Mcp, c)
                .unwrap()
                .created
        }
        fn event(&mut self, what: &str, detail: serde_json::Value) {
            self.s.note_event(&Actor::human(), Source::Ui, what, detail);
        }
        fn track(&mut self) -> Id {
            self.human(Command::AddTrack {
                name: "t".into(),
                kind: TrackKind::Instrument,
                color: None,
                index: None,
            })[0]
        }
        fn entries(&self) -> Vec<Entry> {
            self.log.lock().unwrap().clone()
        }
    }

    fn set_param(device: Id, param: &str, value: f32) -> Command {
        Command::SetParam {
            device,
            param: param.into(),
            value,
        }
    }

    fn add_fx(track: Id, kind: &str) -> Command {
        Command::AddEffect {
            track: Some(track),
            kind: kind.into(),
            name: None,
            index: None,
        }
    }

    #[test]
    fn devices_kept_removed_settled_and_presets() {
        let mut r = Rig::new();
        let t = r.track();
        let synth = r.human(Command::SetInstrument {
            track: t,
            kind: "synth.basic".into(),
            name: None,
        })[0];
        r.event(
            "preset_load",
            serde_json::json!({ "device": synth, "kind": "synth.basic", "preset": "Cold Lead" }),
        );
        r.event(
            "preset_load",
            serde_json::json!({ "device": synth, "kind": "synth.basic", "preset": "Warm Pad" }),
        );
        r.human(set_param(synth, "cutoff", 0.3));
        r.human(set_param(synth, "cutoff", 0.35));
        let reverb = r.agent(add_fx(t, "fx.reverb"))[0];
        r.human(Command::RemoveDevice { device: reverb });
        r.agent(add_fx(t, "fx.delay"));
        r.s.undo(&Actor::human(), Source::Ui);
        r.human(add_fx(t, "fx.eq"));

        let p = TasteProfile::build(&r.entries());
        let synth = p.device("synth.basic").unwrap();
        assert_eq!(
            (synth.added_by_human, synth.kept, synth.kept_ratio),
            (1, 1, 1.0)
        );
        let cutoff = &synth.params["cutoff"];
        assert_eq!(cutoff.human_tweaks, 2);
        assert!((cutoff.settled.as_ref().unwrap().median - 0.35).abs() < 1e-6);
        assert_eq!(synth.presets[0].name, "Warm Pad");
        assert_eq!((synth.presets[0].loaded, synth.presets[0].kept), (1, 1));
        let cold = synth
            .presets
            .iter()
            .find(|p| p.name == "Cold Lead")
            .unwrap();
        assert_eq!(
            (cold.loaded, cold.kept, cold.replaced),
            (1, 0, 1),
            "tried, then swapped"
        );
        let reverb = p.device("fx.reverb").unwrap();
        assert_eq!(
            (reverb.added_by_agent, reverb.removed, reverb.kept),
            (1, 1, 0)
        );
        assert_eq!(p.device("fx.delay").unwrap().undone, 1);
        assert_eq!(p.mix.chains[0].name, "fx.eq");
        assert_eq!(p.span.drift, 0);
    }

    #[test]
    fn agent_edits_are_kept_adjusted_reverted_or_undone() {
        let mut r = Rig::new();
        let t = r.track();
        // Reverted: the human puts the volume back.
        r.agent(Command::SetTrackVolume {
            track: t,
            volume_db: -6.0,
        });
        r.human(Command::SetTrackVolume {
            track: t,
            volume_db: 0.0,
        });
        // Adjusted: the human picks another tempo.
        r.agent(Command::SetTempo { bpm: 140.0 });
        r.human(Command::SetTempo { bpm: 128.0 });
        // Reverted: what the agent created is removed.
        let clip = r.agent(Command::AddMidiClip {
            track: t,
            start: 0.0,
            length: 4.0,
            name: None,
        })[0];
        r.human(Command::RemoveClip { clip });
        // Undone.
        r.agent(Command::SetTrackPan { track: t, pan: 0.5 });
        r.s.undo(&Actor::human(), Source::Ui);
        // Kept.
        r.agent(Command::SetTrackMute {
            track: t,
            mute: true,
        });

        let fates: Vec<Fate> = agent_edit_fates(&r.entries())
            .iter()
            .map(|f| f.fate)
            .collect();
        assert_eq!(
            fates,
            vec![
                Fate::Reverted,
                Fate::Adjusted,
                Fate::Reverted,
                Fate::Undone,
                Fate::Kept
            ]
        );
        let p = TasteProfile::build(&r.entries());
        let a = &p.agents[0];
        assert_eq!(a.agent, "claude");
        assert_eq!((a.fates.steps, a.fates.kept, a.fates.reverted), (5, 1, 2));
        assert!((a.acceptance - 0.2).abs() < 1e-9);
        assert!((a.survival - 0.4).abs() < 1e-9);
        assert_eq!(a.by_command["set_tempo"].adjusted, 1);
    }

    #[test]
    fn notes_tempo_key_and_feedback() {
        let mut r = Rig::new();
        r.human(Command::SetTempo { bpm: 92.0 });
        let t = r.track();
        let clip = r.human(Command::AddMidiClip {
            track: t,
            start: 0.0,
            length: 8.0,
            name: None,
        })[0];
        // A natural minor line around A3.
        let notes = [57, 60, 64, 62, 60, 59, 57, 64, 69, 67, 65, 64, 57]
            .iter()
            .enumerate()
            .map(|(i, &pitch)| NoteSpec {
                pitch,
                start: i as f64 * 0.5,
                length: if pitch == 57 { 1.0 } else { 0.5 },
                velocity: 0.7,
            })
            .collect();
        r.human(Command::AddNotes { clip, notes });
        r.event(
            "feedback",
            serde_json::json!({ "text": "less reverb on pads", "about": "fx.reverb", "sentiment": "dislike" }),
        );
        // A later session on another project, loaded from disk.
        r.clock
            .fetch_add(DEFAULT_SESSION_GAP_MS + 1, Ordering::Relaxed);
        let mut second = Project {
            name: "Second".into(),
            tempo_bpm: 96.0,
            ..Default::default()
        };
        studio_core::apply(
            &mut second,
            &Command::AddTrack {
                name: "bass".into(),
                kind: TrackKind::Instrument,
                color: None,
                index: None,
            },
        )
        .unwrap();
        r.s.load(second.clone());
        r.event("project_loaded", serde_json::json!({ "project": second }));

        let p = TasteProfile::build(&r.entries());
        assert_eq!(p.span.sessions, 2);
        let tempo = p.tempo.unwrap();
        assert_eq!((tempo.count, tempo.min, tempo.max), (2, 92.0, 96.0));
        assert_eq!(p.notes.notes, 13);
        assert_eq!(p.notes.lowest.as_deref(), Some("A3"));
        assert_eq!(p.notes.highest.as_deref(), Some("A4"));
        assert_eq!(p.notes.overall_key.as_ref().unwrap().name, "A minor");
        assert_eq!(p.time_signatures[0].name, "4/4");
        assert_eq!(p.feedback[0].text, "less reverb on pads");
        assert_eq!(p.feedback[0].sentiment.as_deref(), Some("dislike"));
        assert_eq!(note_name(60), "C4");
    }

    const DAY_MS: u64 = 24 * 3600 * 1000;

    #[test]
    fn weighted_stats_and_recency() {
        let st = Stats::weighted(&[(1.0, 0.1), (2.0, 0.1), (10.0, 1.0)]).unwrap();
        assert_eq!((st.count, st.median, st.recent), (3, 2.0, 10.0));
        assert!((st.weight - 1.2).abs() < 1e-9);
        let even = Stats::of(&[1.0, 2.0, 3.0, 4.0]).unwrap();
        assert_eq!((even.median, even.recent, even.weight), (2.5, 2.5, 4.0));
        let r = Recency::new(100 * DAY_MS);
        assert!((r.weight(100 * DAY_MS) - 1.0).abs() < 1e-12);
        assert!((r.weight(70 * DAY_MS) - 0.5).abs() < 1e-9);
        assert!(
            (r.weight(200 * DAY_MS) - 1.0).abs() < 1e-12,
            "the future is not above 1"
        );
    }

    #[test]
    fn recent_habits_weigh_more_than_old_ones() {
        let mut r = Rig::new();
        // Months ago: slow tempo, a reverb removed twice, the agent's edits undone.
        r.human(Command::SetTempo { bpm: 80.0 });
        let t = r.track();
        for _ in 0..2 {
            let rev = r.human(add_fx(t, "fx.reverb"))[0];
            r.human(Command::RemoveDevice { device: rev });
        }
        for bpm in [150.0, 160.0] {
            r.agent(Command::SetTempo { bpm });
            r.s.undo(&Actor::agent("claude"), Source::Mcp);
            r.agent(Command::SetTempo { bpm });
            r.s.undo(&Actor::human(), Source::Ui);
        }
        // Now, another project: fast, a reverb kept, the agent's edit kept.
        r.clock.fetch_add(120 * DAY_MS, Ordering::Relaxed);
        let mut second = Project {
            name: "Now".into(),
            ..Default::default()
        };
        studio_core::apply(
            &mut second,
            &Command::AddTrack {
                name: "pad".into(),
                kind: TrackKind::Instrument,
                color: None,
                index: None,
            },
        )
        .unwrap();
        r.s.load(second.clone());
        r.event("project_loaded", serde_json::json!({ "project": second }));
        r.human(Command::SetTempo { bpm: 128.0 });
        let t2 = r.s.project().tracks[0].id;
        r.human(add_fx(t2, "fx.reverb"));
        r.agent(Command::SetTrackPan {
            track: t2,
            pan: 0.2,
        });

        let p = TasteProfile::build(&r.entries());
        let tempo = p.tempo.clone().unwrap();
        assert_eq!((tempo.count, tempo.median, tempo.recent), (2, 104.0, 128.0));
        assert!(tempo.weight < 1.1, "{}", tempo.weight);
        let reverb = p.device("fx.reverb").unwrap();
        assert!((reverb.kept_ratio - 1.0 / 3.0).abs() < 1e-9);
        assert!(
            reverb.recent_kept_ratio > 0.8,
            "{}",
            reverb.recent_kept_ratio
        );
        assert!(reverb.last_used_ms > 120 * DAY_MS);
        let a = &p.agents[0];
        assert_eq!(
            (a.fates.steps, a.fates.undone, a.fates.withdrawn),
            (3, 2, 2)
        );
        assert!((a.acceptance - 1.0 / 3.0).abs() < 1e-9);
        assert!(a.recent_acceptance > 0.8, "{}", a.recent_acceptance);
        let md = crate::taste_md::to_markdown(&p);
        assert!(md.contains("lately 128"), "{md}");
    }

    #[test]
    fn roles_and_ranges_per_instrument() {
        let mut r = Rig::new();
        let part = |r: &mut Rig, name: &str, kind: &str, pitches: &[u8]| {
            let t = r.human(Command::AddTrack {
                name: name.into(),
                kind: TrackKind::Instrument,
                color: None,
                index: None,
            })[0];
            r.human(Command::SetInstrument {
                track: t,
                kind: kind.into(),
                name: None,
            });
            let clip = r.human(Command::AddMidiClip {
                track: t,
                start: 0.0,
                length: 8.0,
                name: None,
            })[0];
            let notes = pitches
                .iter()
                .enumerate()
                .map(|(i, &pitch)| NoteSpec {
                    pitch,
                    start: i as f64,
                    length: 1.0,
                    velocity: 0.9,
                })
                .collect();
            r.human(Command::AddNotes { clip, notes });
            t
        };
        let bass = part(&mut r, "Sub Bass", "synth.mono", &[33, 36, 40, 31]);
        part(&mut r, "Lead 2", "synth.basic", &[69, 72, 76, 74]);
        part(&mut r, "Drums", "synth.drums", &[36, 38, 42]);
        r.human(Command::SetTrackVolume {
            track: bass,
            volume_db: -4.0,
        });
        r.human(add_fx(bass, "fx.eq"));

        let p = TasteProfile::build(&r.entries());
        let roles: Vec<&str> = p.roles.iter().map(|r| r.role.as_str()).collect();
        assert_eq!(roles, ["bass", "drums", "lead"]);
        let b = &p.roles[0];
        assert_eq!(b.instruments[0].name, "synth.mono");
        assert_eq!(b.chains[0].name, "fx.eq");
        assert_eq!(b.volume_db.as_ref().unwrap().median, -4.0);
        assert_eq!(
            (b.notes.lowest.as_deref(), b.notes.highest.as_deref()),
            (Some("G1"), Some("E2"))
        );
        let mono = p
            .notes
            .by_instrument
            .iter()
            .find(|n| n.name == "synth.mono")
            .unwrap();
        assert_eq!(mono.notes, 4);
        // Drum notes are left out of the overall range and key, but not of their own.
        assert_eq!(p.notes.lowest.as_deref(), Some("G1"));
        assert_eq!(p.notes.highest.as_deref(), Some("E5"));
        assert!(p
            .notes
            .by_instrument
            .iter()
            .any(|n| n.name == "synth.drums"));
        let md = crate::taste_md::to_markdown(&p);
        assert!(md.contains("## Parts"), "{md}");
        assert!(
            md.contains("**bass** (1 track); on `synth.mono` ×1"),
            "{md}"
        );
    }

    #[test]
    fn track_names_say_their_role() {
        let cases = [
            ("Sub Bass 2", Some("bass")),
            ("Bass Drum", Some("drums")),
            ("hi-hats", Some("drums")),
            ("Strings", Some("pad")),
            ("EP", Some("keys")),
            ("Keyboard", None),
            ("Chords", Some("chords")),
            ("Composition", None),
            ("Arp 1", Some("arp")),
            ("Lead Vox", Some("lead")),
            ("Track 3", None),
        ];
        for (name, want) in cases {
            assert_eq!(role_of(name), want, "{name}");
        }
    }

    #[test]
    fn key_reports_how_diatonic_the_notes_are() {
        let mut pc = [0.0; 12];
        for i in MINOR_SCALE {
            pc[(9 + i) % 12] = 1.0;
        }
        pc[9] = 3.0;
        let k = detect_key(&pc).unwrap();
        assert_eq!(k.name, "A minor");
        assert!((k.in_key - 1.0).abs() < 1e-9);
        pc[1] = 1.0; // a C#: not in A natural minor
        assert!(detect_key(&pc).unwrap().in_key < 1.0);
    }

    #[test]
    fn the_first_bass_note_tells_a_minor_from_its_relative_major() {
        // Am F C G, as triads, one bar each: the notes of C major and of A minor alike.
        let mut pc = [0.0; 12];
        for chord in [[9, 0, 4], [5, 9, 0], [0, 4, 7], [7, 11, 2]] {
            for p in chord {
                pc[p] += 4.0;
            }
        }
        assert_eq!(detect_key(&pc).unwrap().name, "C major");
        let k = detect_key_with_bass(&pc, Some(9)).unwrap();
        assert_eq!(k.name, "A minor");
        assert!((k.in_key - 1.0).abs() < 1e-9);
        assert_eq!(detect_key_with_bass(&pc, Some(0)).unwrap().name, "C major");
        assert_eq!(detect_key_with_bass(&pc, Some(7)).unwrap().name, "C major");
        assert_eq!(detect_key_with_bass(&pc, None).unwrap().name, "C major");
        // A clear key does not flip on a stray first note.
        let mut c = [0.0; 12];
        for (i, s) in MAJOR_SCALE.iter().enumerate() {
            c[*s] = if i == 0 || i == 4 { 6.0 } else { 2.0 };
        }
        assert_eq!(detect_key_with_bass(&c, Some(9)).unwrap().name, "C major");
    }

    #[test]
    fn scales_beyond_major_and_minor() {
        let on = |tonic: usize, steps: &[usize]| {
            let mut pc = [0.0; 12];
            for s in steps {
                pc[(tonic + s) % 12] = 1.0;
            }
            pc[tonic] = 2.0;
            pc
        };
        let d_dorian = on(2, &[0, 2, 3, 5, 7, 9, 10]);
        assert_eq!(detect_scale(&d_dorian, 2).unwrap().name, "dorian");
        let g_mixo = on(7, &[0, 2, 4, 5, 7, 9, 10]);
        assert_eq!(detect_scale(&g_mixo, 7).unwrap().name, "mixolydian");
        let e_pent = on(4, &[0, 3, 5, 7, 10]);
        assert_eq!(detect_scale(&e_pent, 4).unwrap().name, "minor pentatonic");
        let a_harm = on(9, &[0, 2, 3, 5, 7, 8, 11]);
        assert_eq!(detect_scale(&a_harm, 9).unwrap().name, "harmonic minor");
        // A rare passing note does not knock a tune off its scale.
        let mut c = on(0, &MAJOR_SCALE);
        c[0] = 40.0;
        c[1] = 0.5;
        assert_eq!(detect_scale(&c, 0).unwrap().name, "major");
        // Every note equally: no scale.
        assert!(detect_scale(&[1.0; 12], 0).is_none());
    }

    #[test]
    fn a_song_opens_on_the_root_of_its_first_chord() {
        assert_eq!(opening_root(&[60, 69, 76]), Some(9)); // A minor over C
        assert_eq!(opening_root(&[60, 64, 67]), Some(0));
        assert_eq!(opening_root(&[43, 48]), Some(7)); // no chord: the lowest
        assert_eq!(opening_root(&[]), None);
    }

    #[test]
    fn the_key_over_all_songs_is_the_one_they_are_read_in() {
        // The notes of C major and A minor, leaning to A: a song that starts on C is in C major.
        let mut pc = [0.0; 12];
        for s in MAJOR_SCALE {
            pc[s] = 1.0;
        }
        for (s, w) in [(0, 2.0), (4, 2.0), (7, 1.5), (9, 2.3)] {
            pc[s] = w;
        }
        assert_eq!(detect_key(&pc).unwrap().name, "A minor");
        let song = detect_key_with_bass(&pc, Some(0)).unwrap().name;
        assert_eq!(song, "C major");
        let keys = HashMap::from([(song, 1)]);
        assert_eq!(overall_key(&pc, &keys).unwrap().name, "C major");
        assert_eq!(overall_key(&pc, &HashMap::new()).unwrap().name, "A minor");
    }

    #[test]
    fn a_tune_that_dwells_on_its_bass_note_reads_in_that_mode() {
        // D dorian: C major's notes, with D (and A) weighing most.
        let mut pc = [0.0; 12];
        for s in MAJOR_SCALE {
            pc[s] = 1.0;
        }
        pc[2] = 6.0;
        pc[9] = 3.0;
        let key = detect_key_with_bass(&pc, Some(2)).unwrap();
        let (tonic, sc) = scale_centre(&pc, key.tonic, Some(2)).unwrap();
        assert_eq!((NOTE_NAMES[tonic as usize], sc.name), ("D", "dorian"));
        // Even when the key reads as the relative major.
        let (tonic, sc) = scale_centre(&pc, 0, Some(2)).unwrap();
        assert_eq!((tonic, sc.name), (2, "dorian"));
        assert_eq!(detect_scale(&pc, 0).unwrap().name, "major");
        // A plain C major tune that happens to start on its G stays in C.
        let mut c = [0.0; 12];
        for s in MAJOR_SCALE {
            c[s] = 1.0;
        }
        c[0] = 6.0;
        c[7] = 3.0;
        let (tonic, sc) = scale_centre(&c, 0, Some(7)).unwrap();
        assert_eq!((tonic, sc.name), (0, "major"));
        // No bass note: the key's tonic.
        assert_eq!(scale_centre(&c, 0, None).unwrap().0, 0);
    }

    #[test]
    fn a_project_in_a_minor_reads_as_a_minor() {
        let mut r = Rig::new();
        let t = r.track();
        r.human(Command::SetInstrument {
            track: t,
            kind: "synth.basic".into(),
            name: None,
        });
        let clip = r.human(Command::AddMidiClip {
            track: t,
            start: 0.0,
            length: 16.0,
            name: None,
        })[0];
        let notes: Vec<NoteSpec> = [[45, 60, 64], [41, 57, 60], [48, 52, 55], [43, 59, 62]]
            .iter()
            .enumerate()
            .flat_map(|(bar, chord)| {
                chord.iter().map(move |p| NoteSpec {
                    pitch: *p,
                    start: bar as f64 * 4.0,
                    length: 4.0,
                    velocity: 0.8,
                })
            })
            .collect();
        r.human(Command::AddNotes { clip, notes });
        let p = TasteProfile::build(&r.entries());
        assert_eq!(p.notes.keys[0].name, "A minor");
        assert_eq!(p.notes.scales[0].name, "A minor");
    }

    #[test]
    fn the_builder_catches_up_incrementally_and_restarts_on_a_rewritten_log() {
        let mut r = Rig::new();
        let t = r.track();
        let synth = r.human(Command::SetInstrument {
            track: t,
            kind: "synth.basic".into(),
            name: None,
        })[0];
        r.human(set_param(synth, "cutoff", 0.3));
        let fx = r.agent(add_fx(t, "fx.delay"))[0];
        let mut b = TasteBuilder::default();
        b.catch_up(&r.entries());
        assert_eq!(b.fed(), 4);
        r.s.undo(&Actor::human(), Source::Ui);
        r.human(set_param(synth, "cutoff", 0.4));
        r.event(
            "feedback",
            serde_json::json!({ "text": "darker", "sentiment": "like" }),
        );
        let all = r.entries();
        b.catch_up(&all);
        assert_eq!(b.fed(), all.len());
        assert_eq!(b.profile(), TasteProfile::build(&all));
        assert_eq!(b.fates(), agent_edit_fates(&all));
        assert_eq!(b.fates()[0].fate, Fate::Undone);
        // Profiles from the builder can be taken again and again.
        assert_eq!(b.profile(), b.profile());
        // A forget drops entries from the middle: the builder starts over.
        let mut forgotten = all.clone();
        forgotten.remove(1);
        b.catch_up(&forgotten);
        assert_eq!(b.fed(), forgotten.len());
        assert_eq!(b.profile(), TasteProfile::build(&forgotten));
        let _ = fx;
    }

    /// Two projects: a techno one at 130 with a delay, then an ambient one at 70 with a reverb
    /// (loaded from disk a session later).
    fn two_projects() -> (Vec<Entry>, u64) {
        let mut r = Rig::new();
        r.human(Command::SetProjectName {
            name: "Techno".into(),
        });
        r.human(Command::SetTempo { bpm: 130.0 });
        let t = r.track();
        let d = r.human(add_fx(t, "fx.delay"))[0];
        r.human(set_param(d, "mix", 0.2));
        r.clock
            .fetch_add(DEFAULT_SESSION_GAP_MS + 1, Ordering::Relaxed);
        let switch = r.clock.load(Ordering::Relaxed);
        let ambient = Project {
            name: "Ambient".into(),
            ..Default::default()
        };
        r.s.load(ambient.clone());
        r.event("project_loaded", serde_json::json!({ "project": ambient }));
        r.human(Command::SetTempo { bpm: 70.0 });
        let t = r.track();
        let v = r.human(add_fx(t, "fx.reverb"))[0];
        r.human(set_param(v, "mix", 0.6));
        (r.entries(), switch)
    }

    #[test]
    fn a_scope_learns_from_its_projects_only() {
        let (entries, switch) = two_projects();
        let all = TasteProfile::build(&entries);
        assert_eq!(all.tempo.as_ref().unwrap().count, 2);
        assert!(all.device("fx.delay").is_some() && all.device("fx.reverb").is_some());

        let only = |scope: Scope| {
            let mut b = TasteBuilder::scoped(scope);
            b.catch_up(&entries);
            b.profile()
        };
        let techno = only(Scope {
            projects: vec!["Techno".into()],
            ..Default::default()
        });
        let tempo = techno.tempo.clone().unwrap();
        assert_eq!((tempo.count, tempo.median), (1, 130.0));
        let delay = techno.device("fx.delay").unwrap();
        assert_eq!(delay.kept, 1, "kept as the project was left");
        assert_eq!(
            delay.params["mix"].settled.as_ref().unwrap().median,
            0.2f32 as f64
        );
        assert!(techno.device("fx.reverb").is_none());

        let ambient = only(Scope {
            projects: vec!["Ambient".into()],
            ..Default::default()
        });
        assert_eq!(ambient.tempo.as_ref().unwrap().median, 70.0);
        assert!(ambient.device("fx.delay").is_none());
        assert_eq!(ambient.device("fx.reverb").unwrap().kept, 1);

        // A reset at the switch forgets the techno habits without touching the log.
        let since = only(Scope {
            since_ms: Some(switch),
            ..Default::default()
        });
        assert_eq!(since.tempo.as_ref().unwrap().median, 70.0);
        assert!(since.device("fx.delay").is_none());
        assert_eq!(since.span.sessions, 1);

        // The everything scope is the plain profile.
        assert_eq!(only(Scope::all()), all);
    }

    #[test]
    fn how_the_human_edits_agents_values_afterwards() {
        let mut r = Rig::new();
        let t = r.track();
        for (agent, human) in [(0.5, 0.3), (0.6, 0.35), (0.45, 0.3)] {
            let fx = r.agent(add_fx(t, "fx.delay"))[0];
            r.agent(set_param(fx, "mix", agent));
            r.human(set_param(fx, "mix", human));
        }
        // An agent level the human brings up, once: not a habit yet.
        r.agent(Command::SetTrackVolume {
            track: t,
            volume_db: -12.0,
        });
        r.human(Command::SetTrackVolume {
            track: t,
            volume_db: -6.0,
        });
        let p = TasteProfile::build(&r.entries());
        assert_eq!(p.adjustments.len(), 1, "{:?}", p.adjustments);
        let h = &p.adjustments[0];
        assert_eq!(
            (h.key.as_str(), h.count, h.direction.as_str()),
            ("param:fx.delay/mix", 3, "down")
        );
        assert!((h.to.median - 0.3).abs() < 1e-6 && (h.from.median - 0.5).abs() < 1e-6);
        assert_eq!(h.agents, ["claude"]);
        let b = crate::brief::brief(&p, &crate::corrections::Corrections::default());
        let f = b.get("adjust:param:fx.delay/mix").unwrap();
        assert!(
            f.text
                .starts_with("you turn agents' values down: 0.5 → 0.3 (3×)"),
            "{}",
            f.text
        );
        let e = crate::brief::explain(&p, &Default::default(), "adjust:param:fx.delay/mix");
        assert!(e.because[0].starts_with("3 agent values changed by the human, down"));
    }

    #[test]
    fn a_reset_does_not_learn_the_open_project_back() {
        let mut r = Rig::new();
        r.human(Command::SetTempo { bpm: 130.0 });
        let t = r.track();
        r.human(add_fx(t, "fx.delay"));
        let reset = r.clock.load(Ordering::Relaxed);
        r.event("play", serde_json::json!({}));
        let since = |entries: &[Entry]| {
            let mut b = TasteBuilder::scoped(Scope {
                since_ms: Some(reset),
                ..Default::default()
            });
            b.catch_up(entries);
            b.profile()
        };
        let p = since(&r.entries());
        assert!(
            p.tempo.is_none() && p.mix.track_effects.is_empty(),
            "{:?}",
            p.tempo
        );
        // Worked on again after the reset, the project counts.
        r.human(Command::SetTempo { bpm: 100.0 });
        assert_eq!(since(&r.entries()).tempo.unwrap().median, 100.0);
    }

    #[test]
    fn one_human_edit_is_one_adjustment() {
        let mut r = Rig::new();
        let t = r.track();
        let fx = r.agent(add_fx(t, "fx.delay"))[0];
        r.agent(set_param(fx, "mix", 0.5));
        r.clock.fetch_add(5, Ordering::Relaxed);
        r.agent(set_param(fx, "mix", 0.6));
        r.human(set_param(fx, "mix", 0.3));
        let p = TasteProfile::build(&r.entries());
        assert!(
            p.adjustments.is_empty(),
            "one edit is no habit: {:?}",
            p.adjustments
        );
    }
}
