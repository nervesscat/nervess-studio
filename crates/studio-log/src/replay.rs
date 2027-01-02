//! Replaying the action log on a shadow project, so every entry can be read in context: the
//! project before and after it (what kind of device an id was, what value a parameter had
//! before a tweak, which track a clip is on) and, for undo/redo, which step it reverted.
//!
//! The log records commands, not states, so the shadow is rebuilt by applying each logged
//! command with [`studio_core::apply`]. It starts from an empty project and resets whenever an
//! event carries a full project snapshot (`session_start`, `project_loaded`, `logging_resumed`, `log_forgotten`: `detail.project`).
//! When the server restarted without such an event, a fresh project is detected from the ids a
//! command created (the log says `created: [1]`, the shadow would have allocated 57) and the
//! shadow resets to an empty project. Anything else that fails to apply leaves the shadow
//! unchanged and marks the visit out of sync, so readers can weigh it less.
//!
//! Undo steps: [`Session::execute_batch`](studio_core::Session::execute_batch) and gestures log
//! one entry per command but undo them as one step. Each command entry says whether it joined
//! the step before it (`joins`); in logs written before it did, consecutive commands from the
//! same actor and source within the same millisecond are taken as one step.

use crate::Entry;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use studio_core::{apply, Action, Actor, Command, Id, Project, Source};

/// Index of a step in [`Replay::steps`].
pub type StepId = usize;

/// Events whose `detail.project` is a full project snapshot the shadow resets to.
pub const SNAPSHOT_EVENTS: &[&str] = &[
    "session_start",
    "project_loaded",
    crate::privacy::RESUMED_EVENT,
    crate::privacy::FORGOTTEN_EVENT,
];

/// Undo history kept by the shadow, like the session's own limit.
const HISTORY_LIMIT: usize = 500;

/// One undoable step: a single command or a batch.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub id: StepId,
    pub actor: Actor,
    pub source: Source,
    /// Sequence numbers of the commands in this step, in order.
    pub seqs: Vec<u64>,
    pub at_ms: u64,
    /// The seq of the undo that currently has this step reverted (cleared by a redo).
    pub undone_by: Option<u64>,
}

/// What an entry did to the shadow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VisitKind {
    /// A command applied. `in_sync` is false when the shadow could not reproduce it.
    Applied { step: StepId, in_sync: bool },
    /// A rejected command: nothing changed.
    Rejected,
    /// An undo; `step` is the step it reverted (None if the shadow had no history).
    Undo { step: Option<StepId> },
    /// A redo; `step` is the step it re-applied.
    Redo { step: Option<StepId> },
    /// A non-edit event; `reset` when it carried a project snapshot.
    Event { reset: bool },
}

/// One entry, read in context.
pub struct Visit<'a> {
    pub entry: &'a Entry,
    pub kind: VisitKind,
    /// The shadow project before the entry.
    pub before: &'a Project,
    /// The shadow project after it.
    pub after: &'a Project,
    kinds: &'a HashMap<Id, String>,
}

impl Visit<'_> {
    /// The kind of a device (`synth.basic`, `fx.bitcrush`...), from the project after or before
    /// this entry, falling back to the kind the id had when it was created anywhere in the log.
    pub fn device_kind(&self, id: Id) -> Option<&str> {
        self.after
            .device(id)
            .or_else(|| self.before.device(id))
            .map(|d| d.kind.as_str())
            .or_else(|| self.kinds.get(&id).map(String::as_str))
    }

    /// The command of this entry, if it is a command or a rejection.
    pub fn command(&self) -> Option<&Command> {
        match &self.entry.action {
            Action::Command { command, .. } | Action::Rejected { command, .. } => Some(command),
            _ => None,
        }
    }

    /// The step this entry belongs to (a command) or acted on (an undo or redo).
    pub fn step(&self) -> Option<StepId> {
        match self.kind {
            VisitKind::Applied { step, .. } => Some(step),
            VisitKind::Undo { step } | VisitKind::Redo { step } => step,
            _ => None,
        }
    }
}

/// Replays entries one at a time; see the module docs.
#[derive(Clone)]
pub struct Replay {
    project: Project,
    /// The project before the entry being fed; shared with the undo step it may start, so
    /// each entry costs one copy of the project.
    before: Arc<Project>,
    undo: VecDeque<(Arc<Project>, StepId)>,
    redo: Vec<(Arc<Project>, StepId)>,
    steps: Vec<Step>,
    /// The step the next command may join (same actor, source and millisecond).
    open: Option<StepId>,
    /// Device id → kind, from every set_instrument / add_effect seen (survives resets).
    kinds: HashMap<Id, String>,
    /// Commands the shadow could not reproduce.
    drift: usize,
}

impl Default for Replay {
    fn default() -> Self {
        Self::new()
    }
}

impl Replay {
    pub fn new() -> Self {
        Self::from_project(Project::default())
    }

    /// Starts from a known project (e.g. the session's current one when reading only a tail).
    pub fn from_project(project: Project) -> Self {
        Self {
            before: Arc::new(project.clone()),
            project,
            undo: VecDeque::new(),
            redo: Vec::new(),
            steps: Vec::new(),
            open: None,
            kinds: HashMap::new(),
            drift: 0,
        }
    }

    /// The shadow project as it stands.
    pub fn project(&self) -> &Project {
        &self.project
    }

    /// Every step seen so far.
    pub fn steps(&self) -> &[Step] {
        &self.steps
    }

    pub fn step(&self, id: StepId) -> Option<&Step> {
        self.steps.get(id)
    }

    /// How many commands the shadow could not reproduce.
    pub fn drift(&self) -> usize {
        self.drift
    }

    /// Kind of a device id as created anywhere in the log so far.
    pub fn kind_of(&self, id: Id) -> Option<&str> {
        self.kinds.get(&id).map(String::as_str)
    }

    /// Applies one entry to the shadow and returns it in context.
    pub fn feed<'a>(&'a mut self, entry: &'a Entry) -> Visit<'a> {
        self.before = Arc::new(self.project.clone());
        let kind = match &entry.action {
            Action::Command {
                command, outcome, ..
            } => {
                let step = self.step_for(entry);
                let in_sync = self.apply_logged(command, &outcome.created);
                VisitKind::Applied { step, in_sync }
            }
            Action::Rejected { .. } => {
                self.open = None;
                VisitKind::Rejected
            }
            Action::Undo => {
                self.open = None;
                let step = self.undo.pop_back().map(|(prev, sid)| {
                    let cur = std::mem::replace(&mut self.project, unshare(prev));
                    self.redo.push((Arc::new(cur), sid));
                    self.steps[sid].undone_by = Some(entry.seq);
                    sid
                });
                VisitKind::Undo { step }
            }
            Action::Redo => {
                self.open = None;
                let step = self.redo.pop().map(|(next, sid)| {
                    let cur = std::mem::replace(&mut self.project, unshare(next));
                    self.undo.push_back((Arc::new(cur), sid));
                    self.steps[sid].undone_by = None;
                    sid
                });
                VisitKind::Redo { step }
            }
            Action::Event { what, detail } => {
                self.open = None;
                let snapshot = SNAPSHOT_EVENTS
                    .contains(&what.as_str())
                    .then(|| detail.get("project"))
                    .flatten()
                    .and_then(|p| serde_json::from_value::<Project>(p.clone()).ok());
                let reset = snapshot.is_some();
                if let Some(p) = snapshot {
                    self.reset_to(p);
                }
                VisitKind::Event { reset }
            }
        };
        // The entry carries the project's name and tempo after the action: keep them exact.
        self.project.name.clone_from(&entry.project);
        if entry.tempo_bpm > 0.0 {
            self.project.tempo_bpm = entry.tempo_bpm;
        }
        Visit {
            entry,
            kind,
            before: &self.before,
            after: &self.project,
            kinds: &self.kinds,
        }
    }

    /// Replays every entry, calling `f` with each in context. Returns the replay for its steps.
    pub fn run(entries: &[Entry], mut f: impl FnMut(&Visit)) -> Replay {
        let mut r = Replay::new();
        for e in entries {
            let v = r.feed(e);
            f(&v);
        }
        r
    }

    fn reset_to(&mut self, project: Project) {
        self.project = project;
        self.undo.clear();
        self.redo.clear();
        self.open = None;
    }

    /// The step a command joins: the open one if it continues it, else a new step.
    fn step_for(&mut self, e: &Entry) -> StepId {
        if let Some(sid) = self.open {
            let s = &mut self.steps[sid];
            // The session says whether a command joined the step before it; logs written before
            // it did are read by the time: same actor, source and millisecond.
            let joins = match &e.action {
                Action::Command {
                    joins: Some(joins), ..
                } => *joins,
                _ => s.actor == e.actor && s.source == e.source && s.at_ms == e.at_ms,
            };
            if joins {
                s.seqs.push(e.seq);
                return sid;
            }
        }
        let sid = self.steps.len();
        self.steps.push(Step {
            id: sid,
            actor: e.actor.clone(),
            source: e.source,
            seqs: vec![e.seq],
            at_ms: e.at_ms,
            undone_by: None,
        });
        // `before` is the project as it was before this entry: the state the step undoes to.
        self.undo.push_back((Arc::clone(&self.before), sid));
        if self.undo.len() > HISTORY_LIMIT {
            self.undo.pop_front();
        }
        self.redo.clear();
        self.open = Some(sid);
        sid
    }

    /// Applies a logged command to the shadow. Returns whether the shadow reproduced it.
    fn apply_logged(&mut self, command: &Command, created: &[Id]) -> bool {
        self.remember_kinds(command, created);
        // In place: `apply` leaves the project unchanged when it fails.
        let applied = apply(&mut self.project, command);
        if matches!(&applied, Ok(out) if out.created == created) {
            return true;
        }
        // A fresh project the log never saw being loaded (a server restart): the logged ids
        // match what an empty project would allocate.
        if !created.is_empty() {
            let mut fresh = Project::default();
            if apply(&mut fresh, command).is_ok_and(|o| o.created == created) {
                self.project = fresh;
                self.undo.clear();
                self.redo.clear();
                return true;
            }
        }
        // Not reproduced. What applied (ids may differ) stays, so the rest of the state stays
        // close.
        self.drift += 1;
        false
    }

    fn remember_kinds(&mut self, command: &Command, created: &[Id]) {
        let kind = match command {
            Command::SetInstrument { kind, .. } | Command::AddEffect { kind, .. } => kind,
            _ => return,
        };
        if let Some(&id) = created.first() {
            self.kinds.insert(id, kind.clone());
        }
    }
}

/// The project an undo or redo step holds, copied only if the replay still shares it.
fn unshare(p: Arc<Project>) -> Project {
    Arc::try_unwrap(p).unwrap_or_else(|p| (*p).clone())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use studio_core::{Outcome, TrackKind};

    /// A sink that keeps entries as the log would write them, at a fixed time.
    pub(crate) struct Shared(pub std::sync::Arc<std::sync::Mutex<Vec<Entry>>>, pub u64);

    impl studio_core::ActionSink for Shared {
        fn record(&mut self, actor: &Actor, source: Source, action: &Action, project: &Project) {
            let mut v = self.0.lock().unwrap();
            let seq = v.len() as u64 + 1;
            v.push(Entry {
                seq,
                at_ms: self.1,
                actor: actor.clone(),
                source,
                action: action.clone(),
                project: project.name.clone(),
                tempo_bpm: project.tempo_bpm,
            });
        }
    }

    fn entry(seq: u64, at_ms: u64, actor: Actor, action: Action) -> Entry {
        Entry {
            seq,
            at_ms,
            actor,
            source: Source::Ui,
            action,
            project: "Untitled".into(),
            tempo_bpm: 120.0,
        }
    }

    fn cmd(command: Command, created: Vec<Id>) -> Action {
        Action::Command {
            command,
            outcome: Outcome {
                created,
                removed: None,
            },
            joins: None,
        }
    }

    fn add_track() -> Command {
        Command::AddTrack {
            name: "t".into(),
            kind: TrackKind::Instrument,
            color: None,
            index: None,
        }
    }

    #[test]
    fn device_kinds_and_previous_values_are_known() {
        let h = Actor::human();
        let log = vec![
            entry(1, 10, h.clone(), cmd(add_track(), vec![1])),
            entry(
                2,
                20,
                h.clone(),
                cmd(
                    Command::SetInstrument {
                        track: 1,
                        kind: "synth.basic".into(),
                        name: None,
                    },
                    vec![2],
                ),
            ),
            entry(
                3,
                30,
                h.clone(),
                cmd(
                    Command::SetParam {
                        device: 2,
                        param: "cutoff".into(),
                        value: 0.3,
                    },
                    vec![],
                ),
            ),
            entry(
                4,
                40,
                h.clone(),
                cmd(
                    Command::SetParam {
                        device: 2,
                        param: "cutoff".into(),
                        value: 0.6,
                    },
                    vec![],
                ),
            ),
        ];
        let mut seen = Vec::new();
        let r = Replay::run(&log, |v| {
            assert!(matches!(v.kind, VisitKind::Applied { in_sync: true, .. }));
            if let Some(Command::SetParam { device, .. }) = v.command() {
                let prev = v
                    .before
                    .device(*device)
                    .and_then(|d| d.params.get("cutoff"))
                    .copied();
                seen.push((v.device_kind(*device).map(str::to_owned), prev));
            }
        });
        assert_eq!(
            seen,
            vec![
                (Some("synth.basic".into()), None),
                (Some("synth.basic".into()), Some(0.3))
            ]
        );
        assert_eq!(r.steps().len(), 4);
        assert_eq!(r.drift(), 0);
    }

    #[test]
    fn undo_names_the_step_and_batches_undo_together() {
        let (h, a) = (Actor::human(), Actor::agent("claude"));
        let log = vec![
            entry(1, 10, h.clone(), cmd(add_track(), vec![1])),
            // An agent batch: two commands, same ms.
            entry(2, 20, a.clone(), cmd(add_track(), vec![2])),
            entry(3, 20, a.clone(), cmd(add_track(), vec![3])),
            entry(4, 30, h.clone(), Action::Undo),
            entry(5, 31, h.clone(), Action::Redo),
            entry(6, 32, h.clone(), Action::Undo),
        ];
        let mut tracks_after = Vec::new();
        let mut undone = Vec::new();
        let r = Replay::run(&log, |v| {
            tracks_after.push(v.after.tracks.len());
            if let VisitKind::Undo { step } = v.kind {
                undone.push(step);
            }
        });
        assert_eq!(tracks_after, vec![1, 2, 3, 1, 3, 1]);
        assert_eq!(undone, vec![Some(1), Some(1)]);
        assert_eq!(r.steps()[1].actor, a);
        assert_eq!(r.steps()[1].seqs, vec![2, 3]);
        assert_eq!(r.steps()[1].undone_by, Some(6));
        assert_eq!(r.steps()[0].undone_by, None);
    }

    #[test]
    fn restarts_and_snapshots_reset_the_shadow() {
        let h = Actor::human();
        let mut p = Project::default();
        apply(&mut p, &add_track()).unwrap();
        apply(&mut p, &add_track()).unwrap();
        let snap = serde_json::json!({ "project": p });
        let log = vec![
            entry(1, 10, h.clone(), cmd(add_track(), vec![1])),
            entry(2, 20, h.clone(), cmd(add_track(), vec![2])),
            // Server restarted with an empty project: ids start again at 1.
            entry(3, 30, h.clone(), cmd(add_track(), vec![1])),
            entry(
                4,
                40,
                h.clone(),
                Action::Event {
                    what: "session_start".into(),
                    detail: snap,
                },
            ),
            entry(5, 50, h.clone(), cmd(add_track(), vec![3])),
            entry(6, 60, h.clone(), Action::Undo),
            // Nothing left to undo after the snapshot reset.
            entry(7, 70, h.clone(), Action::Undo),
        ];
        let mut counts = Vec::new();
        let r = Replay::run(&log, |v| counts.push((v.after.tracks.len(), v.kind)));
        assert_eq!(counts[2].0, 1);
        assert!(matches!(
            counts[2].1,
            VisitKind::Applied { in_sync: true, .. }
        ));
        assert_eq!(counts[3], (2, VisitKind::Event { reset: true }));
        assert_eq!(counts[4].0, 3);
        assert_eq!(counts[5].0, 2);
        assert_eq!(counts[6], (2, VisitKind::Undo { step: None }));
        assert_eq!(r.drift(), 0);
    }

    #[test]
    fn a_real_session_log_replays_in_sync() {
        let shared = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut s = studio_core::Session::new(Project::default())
            .with_sink(Box::new(Shared(shared.clone(), 5)));
        let h = Actor::human();
        let t = s.execute(&h, Source::Ui, add_track()).unwrap().created[0];
        s.execute_batch(
            &Actor::agent("claude"),
            Source::Mcp,
            vec![
                Command::SetInstrument {
                    track: t,
                    kind: "synth.basic".into(),
                    name: None,
                },
                Command::SetTrackVolume {
                    track: t,
                    volume_db: -6.0,
                },
            ],
        )
        .unwrap();
        s.undo(&h, Source::Ui);
        let log = shared.lock().unwrap().clone();
        let mut out_of_sync = 0;
        let r = Replay::run(&log, |v| {
            if matches!(v.kind, VisitKind::Applied { in_sync: false, .. }) {
                out_of_sync += 1;
            }
        });
        assert_eq!(out_of_sync, 0);
        assert_eq!(r.project(), s.project());
    }
}
