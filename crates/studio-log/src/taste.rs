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
    /// How the human received each agent's edits.
    pub agents: Vec<AgentAcceptance>,
    /// What the human said, newest last.
    pub feedback: Vec<Feedback>,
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
}

impl Stats {
    pub fn of(values: &[f64]) -> Option<Stats> {
        let mut v: Vec<f64> = values.iter().copied().filter(|x| x.is_finite()).collect();
        if v.is_empty() {
            return None;
        }
        v.sort_by(f64::total_cmp);
        let n = v.len();
        let median = if n % 2 == 1 {
            v[n / 2]
        } else {
            (v[n / 2 - 1] + v[n / 2]) / 2.0
        };
        Some(Stats {
            count: n,
            min: v[0],
            max: v[n - 1],
            median,
            mean: v.iter().sum::<f64>() / n as f64,
        })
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
        let mut l = Learner::default();
        let mut replay = Replay::new();
        for e in entries {
            let v = replay.feed(e);
            l.visit(&v);
        }
        l.finish(replay.project(), replay.drift())
    }

    /// The part of the profile about one device kind.
    pub fn device(&self, kind: &str) -> Option<&DeviceTaste> {
        self.devices.iter().find(|d| d.kind == kind)
    }
}

/// What became of every agent step, oldest first.
pub fn agent_edit_fates(entries: &[Entry]) -> Vec<EditFate> {
    let mut l = Learner::default();
    let mut replay = Replay::new();
    for e in entries {
        let v = replay.feed(e);
        l.visit(&v);
    }
    l.close_fates();
    l.fates
}

// --- Learning -------------------------------------------------------------------------------

#[derive(Default)]
struct Life {
    kind: String,
    added_by: Option<ActorKind>,
    alive: bool,
    removed_by_undo: bool,
    params: BTreeMap<String, f32>,
    preset: Option<String>,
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

#[derive(Default)]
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
    finals: BTreeMap<String, Project>,
    open: Vec<OpenStep>,
    fates: Vec<EditFate>,
    feedback: Vec<Feedback>,
}

impl Learner {
    fn visit(&mut self, v: &Visit) {
        let e = v.entry;
        self.entries += 1;
        match self.last_ms {
            None => {
                self.first_ms = e.at_ms;
                self.sessions = 1;
            }
            Some(last) if e.at_ms.saturating_sub(last) > DEFAULT_SESSION_GAP_MS => {
                self.sessions += 1;
                self.keep_final(v.before);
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
        if replaced {
            self.keep_final(v.before);
            self.end_all_lives(v.before);
            self.close_fates();
        }

        match (&e.action, v.kind) {
            (Action::Command { command, outcome }, VisitKind::Applied { step, .. }) => {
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
                        self.begin_life(id, kind, e.actor.kind);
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

    fn begin_life(&mut self, id: Id, kind: &str, by: ActorKind) {
        if let Some(old) = self.lives.remove(&id) {
            self.ended.push(old);
        }
        self.lives.insert(
            id,
            Life {
                kind: kind.to_owned(),
                added_by: Some(by),
                alive: true,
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
    fn end_all_lives(&mut self, project: &Project) {
        for (id, mut life) in self.lives.drain() {
            if life.alive {
                if let Some(d) = project.device(id) {
                    life.params.clone_from(&d.params);
                }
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
                    life.preset = Some(preset.to_owned());
                }
            }
            _ => {}
        }
    }

    fn keep_final(&mut self, project: &Project) {
        if !project.tracks.is_empty() {
            self.finals.insert(project.name.clone(), project.clone());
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

    fn finish(mut self, last: &Project, drift: usize) -> TasteProfile {
        self.keep_final(last);
        self.end_all_lives(last);
        self.close_fates();
        let finals: Vec<&Project> = self.finals.values().collect();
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
            devices: self.device_tastes(),
            tempo: Stats::of(&finals.iter().map(|p| p.tempo_bpm).collect::<Vec<_>>()),
            time_signatures: top(
                &tally(
                    finals
                        .iter()
                        .map(|p| format!("{}/{}", p.time_signature.0, p.time_signature.1)),
                ),
                TOP,
            ),
            notes: note_taste(&finals),
            mix: mix_taste(&finals),
            agents: self.acceptance(),
            feedback,
        }
    }

    fn device_tastes(&self) -> Vec<DeviceTaste> {
        let mut by_kind: BTreeMap<&str, DeviceTaste> = BTreeMap::new();
        let mut settled: HashMap<(&str, &str), Vec<f64>> = HashMap::new();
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
                        .push(*val as f64);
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
                for ((kind, p), vals) in &settled {
                    if *kind == t.kind {
                        t.params.entry((*p).to_owned()).or_default().settled = Stats::of(vals);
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

    fn acceptance(&self) -> Vec<AgentAcceptance> {
        let mut by_agent: BTreeMap<&str, AgentAcceptance> = BTreeMap::new();
        for f in &self.fates {
            let a = by_agent.entry(&f.agent).or_insert_with(|| AgentAcceptance {
                agent: f.agent.clone(),
                ..Default::default()
            });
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
    p.track(track)
        .and_then(|t| t.instrument.as_ref())
        .is_some_and(|d| d.kind.contains("drum") || d.kind.contains("perc"))
}

fn note_taste(finals: &[&Project]) -> NoteTaste {
    let (mut pitches, mut vels, mut lens) = (Vec::new(), Vec::new(), Vec::new());
    let mut all_pc = [0.0f64; 12];
    let mut keys: HashMap<String, usize> = HashMap::new();
    let mut count = 0;
    for p in finals {
        let mut pc = [0.0f64; 12];
        for c in &p.clips {
            let ClipContent::Midi { notes } = &c.content else {
                continue;
            };
            let drums = is_drums(p, c.track);
            for n in notes {
                count += 1;
                vels.push(n.velocity as f64);
                lens.push(n.length);
                if !drums {
                    pitches.push(n.pitch as f64);
                    pc[(n.pitch % 12) as usize] += n.length.max(0.0);
                }
            }
        }
        if let Some(k) = detect_key(&pc) {
            *keys.entry(k.name).or_default() += 1;
        }
        for i in 0..12 {
            all_pc[i] += pc[i];
        }
    }
    let total: f64 = all_pc.iter().sum();
    let pitch = Stats::of(&pitches);
    NoteTaste {
        notes: count,
        lowest: pitch.as_ref().map(|s| note_name(s.min as u8)),
        highest: pitch.as_ref().map(|s| note_name(s.max as u8)),
        pitch,
        velocity: Stats::of(&vels),
        length_beats: Stats::of(&lens),
        pitch_classes: if total > 0.0 {
            all_pc.iter().map(|x| x / total).collect()
        } else {
            Vec::new()
        },
        overall_key: detect_key(&all_pc),
        keys: top(&keys, TOP),
    }
}

fn mix_taste(finals: &[&Project]) -> MixTaste {
    let (mut vols, mut pans, mut fx) = (Vec::new(), Vec::new(), Vec::new());
    let mut chains = HashMap::new();
    let mut master_chains = HashMap::new();
    let mut kinds = HashMap::new();
    let mut master = Vec::new();
    for p in finals {
        for t in &p.tracks {
            vols.push(t.bus.volume_db as f64);
            pans.push(t.bus.pan.abs() as f64);
            fx.push(t.bus.effects.len() as f64);
            if !t.bus.effects.is_empty() {
                *chains.entry(chain(&t.bus.effects)).or_default() += 1;
            }
            for d in &t.bus.effects {
                *kinds.entry(d.kind.clone()).or_default() += 1;
            }
        }
        master.push(p.master.volume_db as f64);
        if !p.master.effects.is_empty() {
            *master_chains.entry(chain(&p.master.effects)).or_default() += 1;
        }
    }
    MixTaste {
        tracks: vols.len(),
        panned_share: ratio(pans.iter().filter(|p| **p > 0.05).count(), pans.len()),
        track_volume_db: Stats::of(&vols),
        pan_abs: Stats::of(&pans),
        effects_per_track: Stats::of(&fx),
        master_volume_db: Stats::of(&master),
        chains: top(&chains, TOP),
        master_chains: top(&master_chains, TOP),
        track_effects: top(&kinds, TOP),
    }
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
                });
            }
        }
    }
    best
}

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
}
