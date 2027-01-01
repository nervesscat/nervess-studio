//! A session: the open project, its undo history, and the hook every executed action goes through.

use crate::command::{apply, Command, CommandError, Outcome};
use crate::history::{History, Step};
use crate::model::Project;
use serde::{Deserialize, Serialize};

/// Who made a change. The action log keeps it so agents can tell the human's taste from their own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Actor {
    pub kind: ActorKind,
    /// "human", or the agent's name (e.g. the MCP client's name).
    pub name: String,
}

impl Actor {
    pub fn human() -> Self {
        Self {
            kind: ActorKind::Human,
            name: "human".into(),
        }
    }

    pub fn agent(name: impl Into<String>) -> Self {
        Self {
            kind: ActorKind::Agent,
            name: name.into(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActorKind {
    Human,
    Agent,
}

/// Where an action came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Ui,
    Mcp,
    Api,
    Script,
}

/// One thing that happened to the session, as the action log records it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    Command {
        command: Command,
        outcome: Outcome,
        /// Whether this command joined the undo step of the command logged before it (the
        /// second and later commands of a batch, a further step of a gesture), so a replay of
        /// the log undoes them together as the session did. `None` in logs written before the
        /// session said.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        joins: Option<bool>,
    },
    Rejected {
        command: Command,
        error: String,
    },
    Undo,
    Redo,
    /// Something that is not an edit but says something about taste: playing, auditioning,
    /// rendering, soloing a preset, listening to a section. `what` is a short kind, `detail` free.
    Event {
        what: String,
        detail: serde_json::Value,
    },
}

/// Receives every action as it happens. The action log implements it; tests can use a Vec.
pub trait ActionSink: Send {
    fn record(&mut self, actor: &Actor, source: Source, action: &Action, project: &Project);
}

impl ActionSink for Vec<(Actor, Source, Action)> {
    fn record(&mut self, actor: &Actor, source: Source, action: &Action, _project: &Project) {
        self.push((actor.clone(), source, action.clone()));
    }
}

const HISTORY_LIMIT: usize = 500;
/// How many revisions [`Session::is_state_of`] remembers.
const STATES_KEPT: usize = 4096;

pub struct Session {
    project: Project,
    /// The states undo goes back to, each with the step that left it and its state id; newest
    /// last.
    undo: Vec<(Project, Step, u64)>,
    /// The states redo goes forward to, each with the step that makes it and its state id; next
    /// last.
    redo: Vec<(Project, Step, u64)>,
    /// Which state the project is in: a new id for every change, the same id again when undo or
    /// redo come back to a state. Ids are never reused.
    state: u64,
    next_state: u64,
    /// The state each recent revision left, oldest first, so a revision (the one last saved) can
    /// be compared with the current state.
    states: std::collections::VecDeque<(u64, u64)>,
    /// Whether older steps fell off [`HISTORY_LIMIT`].
    truncated: bool,
    sink: Option<Box<dyn ActionSink>>,
    /// Bumped on every change, so clients can tell whether their copy is current.
    revision: u64,
    /// The gesture the last change belonged to and the revision it left: a further step of the
    /// same gesture at that revision joins its undo step.
    gesture: Option<(String, u64)>,
}

impl Session {
    pub fn new(project: Project) -> Self {
        Self {
            project,
            undo: Vec::new(),
            redo: Vec::new(),
            truncated: false,
            state: 0,
            next_state: 1,
            states: std::collections::VecDeque::from([(0, 0)]),
            sink: None,
            revision: 0,
            gesture: None,
        }
    }

    pub fn with_sink(mut self, sink: Box<dyn ActionSink>) -> Self {
        self.sink = Some(sink);
        self
    }

    /// A copy of this session's project at its revision, for a read-only tool that runs without
    /// the lock on the studio's session. It has no history, and its events go to `sink`, which
    /// the caller then replays into this session. The revision is kept, so anything named by it
    /// (a render's file) is named as it would be on the session itself.
    pub fn snapshot(&self, sink: Box<dyn ActionSink>) -> Session {
        Session {
            project: self.project.clone(),
            undo: Vec::new(),
            redo: Vec::new(),
            truncated: false,
            state: self.state,
            next_state: self.next_state,
            states: std::collections::VecDeque::from([(self.revision, self.state)]),
            sink: Some(sink),
            revision: self.revision,
            gesture: None,
        }
    }

    pub fn project(&self) -> &Project {
        &self.project
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Runs a command atomically: on error nothing changes (the rejection is still logged).
    pub fn execute(
        &mut self,
        actor: &Actor,
        source: Source,
        command: Command,
    ) -> Result<Outcome, CommandError> {
        self.execute_step(actor, source, command, false)
    }

    /// Runs a command as a new undo step, or (`joins`) as part of the step on top of the undo
    /// stack, which then undoes to the state from before that step.
    fn execute_step(
        &mut self,
        actor: &Actor,
        source: Source,
        command: Command,
        joins: bool,
    ) -> Result<Outcome, CommandError> {
        let joins = joins && !self.undo.is_empty();
        let mut next = self.project.clone();
        match apply(&mut next, &command) {
            Ok(outcome) => {
                let prev = std::mem::replace(&mut self.project, next);
                match self.undo.last_mut().filter(|_| joins) {
                    Some((_, step, _)) => step.join(&command),
                    None => self.push_undo(prev, Step::new(actor, source, &[command.clone()])),
                }
                self.redo.clear();
                self.changed_state();
                self.emit(
                    actor,
                    source,
                    Action::Command {
                        command,
                        outcome: outcome.clone(),
                        joins: Some(joins),
                    },
                );
                Ok(outcome)
            }
            Err(e) => {
                self.emit(
                    actor,
                    source,
                    Action::Rejected {
                        command,
                        error: e.to_string(),
                    },
                );
                Err(e)
            }
        }
    }

    /// Like [`Session::execute`], but consecutive commands of the same `gesture` (a knob sweep
    /// from a hardware controller, a fader drag) make one undo step: undo goes back to before the
    /// gesture started. Anything else that changes the session ends the gesture. Every command
    /// is still logged.
    pub fn execute_gesture(
        &mut self,
        actor: &Actor,
        source: Source,
        command: Command,
        gesture: &str,
    ) -> Result<Outcome, CommandError> {
        let joins = self.in_gesture(gesture);
        let out = self.execute_step(actor, source, command, joins);
        if out.is_ok() {
            self.gesture = Some((gesture.to_string(), self.revision));
        }
        out
    }

    /// Runs several commands as one undo step; stops at the first error and rolls all back.
    /// An empty batch changes nothing (no undo step, nothing logged).
    pub fn execute_batch(
        &mut self,
        actor: &Actor,
        source: Source,
        commands: Vec<Command>,
    ) -> Result<Vec<Outcome>, CommandError> {
        self.batch_step(actor, source, commands, false)
    }

    /// Like [`Session::execute_batch`], but batches in a row of the same `gesture` make one undo
    /// step: an edit whose later commands need the ids the earlier ones made.
    pub fn execute_batch_gesture(
        &mut self,
        actor: &Actor,
        source: Source,
        commands: Vec<Command>,
        gesture: &str,
    ) -> Result<Vec<Outcome>, CommandError> {
        let joins = self.in_gesture(gesture);
        let out = self.batch_step(actor, source, commands, joins);
        if out.is_ok() {
            self.gesture = Some((gesture.to_string(), self.revision));
        }
        out
    }

    /// Whether the last change belongs to this gesture, so its next step joins the undo step.
    fn in_gesture(&self, gesture: &str) -> bool {
        matches!(&self.gesture, Some((g, rev)) if g == gesture && *rev == self.revision)
    }

    /// Runs a batch as a new undo step, or (`joins`) as part of the one on top of the undo stack.
    fn batch_step(
        &mut self,
        actor: &Actor,
        source: Source,
        commands: Vec<Command>,
        joins: bool,
    ) -> Result<Vec<Outcome>, CommandError> {
        if commands.is_empty() {
            return Ok(Vec::new());
        }
        let joins = joins && !self.undo.is_empty();
        let mut next = self.project.clone();
        let mut outcomes = Vec::with_capacity(commands.len());
        for c in &commands {
            match apply(&mut next, c) {
                Ok(o) => outcomes.push(o),
                Err(e) => {
                    self.emit(
                        actor,
                        source,
                        Action::Rejected {
                            command: c.clone(),
                            error: e.to_string(),
                        },
                    );
                    return Err(e);
                }
            }
        }
        let prev = std::mem::replace(&mut self.project, next);
        match self.undo.last_mut().filter(|_| joins) {
            Some((_, step, _)) => commands.iter().for_each(|c| step.join(c)),
            None => self.push_undo(prev, Step::new(actor, source, &commands)),
        }
        self.redo.clear();
        self.changed_state();
        for (i, (command, outcome)) in commands
            .into_iter()
            .zip(outcomes.iter().cloned())
            .enumerate()
        {
            self.emit(
                actor,
                source,
                Action::Command {
                    command,
                    outcome,
                    joins: Some(joins || i > 0),
                },
            );
        }
        Ok(outcomes)
    }

    pub fn undo(&mut self, actor: &Actor, source: Source) -> bool {
        let Some((prev, step, id)) = self.undo.pop() else {
            return false;
        };
        let cur = std::mem::replace(&mut self.project, prev);
        self.redo.push((cur, step, self.state));
        self.state = id;
        self.bump();
        self.emit(actor, source, Action::Undo);
        true
    }

    pub fn redo(&mut self, actor: &Actor, source: Source) -> bool {
        let Some((next, step, id)) = self.redo.pop() else {
            return false;
        };
        let cur = std::mem::replace(&mut self.project, next);
        self.push_undo(cur, step);
        self.state = id;
        self.bump();
        self.emit(actor, source, Action::Redo);
        true
    }

    /// Records a non-edit event (play, render, audition...) in the action log.
    pub fn note_event(
        &mut self,
        actor: &Actor,
        source: Source,
        what: &str,
        detail: serde_json::Value,
    ) {
        self.emit(
            actor,
            source,
            Action::Event {
                what: what.into(),
                detail,
            },
        );
    }

    /// Replaces the whole project (open a file, new project). Clears history.
    pub fn load(&mut self, project: Project) {
        self.project = project;
        self.undo.clear();
        self.redo.clear();
        self.truncated = false;
        self.changed_state();
    }

    /// Whether the project is in the state revision `revision` left it in: the same edits, not
    /// just an equal project. Undoing back to a saved revision is that state again; making the
    /// same edit anew is not. `false` for revisions too old to remember (more than a few
    /// thousand changes ago).
    pub fn is_state_of(&self, revision: u64) -> bool {
        let i = self.states.partition_point(|&(r, _)| r < revision);
        self.states
            .get(i)
            .is_some_and(|&(r, s)| r == revision && s == self.state)
    }

    /// The undo history: every step that can be undone or redone, labelled, and where the
    /// session stands.
    pub fn history(&self) -> History {
        let mut steps: Vec<Step> = self.undo.iter().map(|(_, s, _)| s.clone()).collect();
        steps.extend(self.redo.iter().rev().map(|(_, s, _)| s.clone()));
        History {
            position: self.undo.len(),
            steps,
            truncated: self.truncated,
        }
    }

    /// Undoes or redoes until `position` steps of [`Session::history`] are applied (0: all
    /// undone; past the end: all redone). Each step is logged as an undo or redo. Returns how
    /// many steps it moved.
    pub fn jump(&mut self, actor: &Actor, source: Source, position: usize) -> usize {
        let mut moved = 0;
        while self.undo.len() > position && self.undo(actor, source) {
            moved += 1;
        }
        while self.undo.len() < position && self.redo(actor, source) {
            moved += 1;
        }
        moved
    }

    /// What undo would undo: the newest undo step's label.
    pub fn undo_label(&self) -> Option<&str> {
        self.undo.last().map(|(_, s, _)| s.label.as_str())
    }

    /// What redo would redo: the next redo step's label.
    pub fn redo_label(&self) -> Option<&str> {
        self.redo.last().map(|(_, s, _)| s.label.as_str())
    }

    /// Names the newest undo step (a tool that made it from several commands knows what it
    /// was: "Place tracks in stereo"). Returns false when there is none.
    pub fn label_step(&mut self, label: &str) -> bool {
        let Some((_, step, _)) = self.undo.last_mut() else {
            return false;
        };
        step.label = label.into();
        step.named = true;
        true
    }

    /// Does what a logged action did, as the session that logged it did: a command that joined
    /// the previous undo step joins it again, undo and redo undo and redo. Rejected commands and
    /// events change nothing. Returns whether the project changed; a logged command that no
    /// longer applies is an error. Replaying a whole log from the project it started with ends at
    /// the project it ended with.
    pub fn replay(
        &mut self,
        actor: &Actor,
        source: Source,
        action: &Action,
    ) -> Result<bool, CommandError> {
        match action {
            Action::Command { command, joins, .. } => self
                .execute_step(actor, source, command.clone(), joins.unwrap_or(false))
                .map(|_| true),
            Action::Rejected { .. } | Action::Event { .. } => Ok(false),
            Action::Undo => Ok(self.undo(actor, source)),
            Action::Redo => Ok(self.redo(actor, source)),
        }
    }

    /// Pushes the state the project was in (`self.state`) and the step that leaves it.
    fn push_undo(&mut self, prev: Project, step: Step) {
        self.undo.push((prev, step, self.state));
        if self.undo.len() > HISTORY_LIMIT {
            self.undo.remove(0);
            self.truncated = true;
        }
    }

    /// The project changed into a new state.
    fn changed_state(&mut self) {
        self.state = self.next_state;
        self.next_state += 1;
        self.bump();
    }

    /// A new revision, remembered with the state it left.
    fn bump(&mut self) {
        self.revision += 1;
        self.states.push_back((self.revision, self.state));
        if self.states.len() > STATES_KEPT {
            self.states.pop_front();
        }
    }

    fn emit(&mut self, actor: &Actor, source: Source, action: Action) {
        if let Some(sink) = self.sink.as_mut() {
            sink.record(actor, source, &action, &self.project);
        }
    }
}

#[cfg(test)]
mod gesture_tests {
    use crate::*;

    fn session() -> Session {
        Session::new(Project::default())
    }

    fn add_synth_track(s: &mut Session) -> Id {
        s.execute(
            &Actor::human(),
            Source::Ui,
            Command::AddTrack {
                name: "Lead".into(),
                kind: TrackKind::Instrument,
                color: None,
                index: None,
            },
        )
        .unwrap()
        .created[0]
    }

    #[test]
    fn a_gesture_is_one_undo_step_until_something_else_happens() {
        let mut s = session();
        let me = Actor::human();
        let t = add_synth_track(&mut s);
        let vol = |db: f32| Command::SetTrackVolume {
            track: t,
            volume_db: db,
        };
        for db in [-1.0, -2.0, -3.0] {
            s.execute_gesture(&me, Source::Ui, vol(db), "cc:7").unwrap();
        }
        assert_eq!(s.project().track(t).unwrap().bus.volume_db, -3.0);
        // A rejected step leaves the gesture's undo entry alone.
        assert!(s
            .execute_gesture(
                &me,
                Source::Ui,
                Command::SetTrackVolume {
                    track: 999,
                    volume_db: 0.0
                },
                "cc:7"
            )
            .is_err());
        assert!(s.undo(&me, Source::Ui));
        assert_eq!(s.project().track(t).unwrap().bus.volume_db, 0.0);
        assert!(s.redo(&me, Source::Ui));

        // Another edit in between starts a new step.
        s.execute(&me, Source::Ui, vol(-10.0)).unwrap();
        s.execute_gesture(&me, Source::Ui, vol(-4.0), "cc:7")
            .unwrap();
        s.execute_gesture(&me, Source::Ui, vol(-5.0), "cc:7")
            .unwrap();
        assert!(s.undo(&me, Source::Ui));
        assert_eq!(s.project().track(t).unwrap().bus.volume_db, -10.0);
        // After an undo the same gesture does not join the undone step.
        s.execute_gesture(&me, Source::Ui, vol(-6.0), "cc:7")
            .unwrap();
        assert!(s.undo(&me, Source::Ui));
        assert_eq!(s.project().track(t).unwrap().bus.volume_db, -10.0);
    }

    #[test]
    fn the_log_says_which_commands_join_a_step_and_replays_as_one() {
        let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        struct Sink(std::sync::Arc<std::sync::Mutex<Vec<Action>>>);
        impl ActionSink for Sink {
            fn record(&mut self, _: &Actor, _: Source, a: &Action, _: &Project) {
                self.0.lock().unwrap().push(a.clone());
            }
        }
        let mut s = session().with_sink(Box::new(Sink(log.clone())));
        let me = Actor::human();
        let t = add_synth_track(&mut s);
        let vol = |db: f32| Command::SetTrackVolume {
            track: t,
            volume_db: db,
        };
        s.execute_batch(&me, Source::Mcp, vec![vol(-1.0), vol(-2.0)])
            .unwrap();
        s.execute_gesture(&me, Source::Ui, vol(-3.0), "fader")
            .unwrap();
        s.execute_gesture(&me, Source::Ui, vol(-4.0), "fader")
            .unwrap();
        assert!(s
            .execute_batch(&me, Source::Mcp, vec![])
            .unwrap()
            .is_empty());
        s.undo(&me, Source::Ui);
        let joins: Vec<Option<bool>> = log
            .lock()
            .unwrap()
            .iter()
            .filter_map(|a| match a {
                Action::Command { joins, .. } => Some(*joins),
                _ => None,
            })
            .collect();
        assert_eq!(joins, [false, false, true, false, true].map(Some).to_vec());
        // As JSON a command says it too, and reads back.
        let json = serde_json::to_value(&log.lock().unwrap()[2]).unwrap();
        assert_eq!(json["joins"], true);

        let mut again = session();
        for a in log.lock().unwrap().iter() {
            again.replay(&me, Source::Ui, a).unwrap();
        }
        assert_eq!(again.project(), s.project());
        assert_eq!(again.project().track(t).unwrap().bus.volume_db, -2.0);
        again.undo(&me, Source::Ui);
        assert_eq!(again.project().track(t).unwrap().bus.volume_db, 0.0);
    }

    #[test]
    fn the_history_labels_each_step_and_jumps_anywhere() {
        let mut s = session();
        let me = Actor::human();
        let t = add_synth_track(&mut s);
        let vol = |db: f32| Command::SetTrackVolume {
            track: t,
            volume_db: db,
        };
        for db in [-1.0, -2.0, -3.0] {
            s.execute_gesture(&me, Source::Ui, vol(db), "fader")
                .unwrap();
        }
        s.execute_batch(
            &Actor::agent("bot"),
            Source::Mcp,
            vec![vol(-4.0), Command::SetTempo { bpm: 90.0 }],
        )
        .unwrap();
        let h = s.history();
        let labels: Vec<&str> = h.steps.iter().map(|x| x.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "Add track",
                "Set track volume ×3",
                "Set track volume + 1 more"
            ]
        );
        assert_eq!((h.position, h.steps[1].count), (3, 3));
        assert_eq!(h.steps[2].actor, Actor::agent("bot"));
        assert!(!h.truncated);

        assert_eq!(s.jump(&me, Source::Ui, 1), 2);
        assert_eq!(s.project().track(t).unwrap().bus.volume_db, 0.0);
        assert_eq!(s.history().steps.len(), 3, "undone steps stay to redo");
        assert_eq!(s.jump(&me, Source::Ui, 2), 1);
        assert_eq!(s.project().track(t).unwrap().bus.volume_db, -3.0);
        assert_eq!(s.jump(&me, Source::Ui, 2), 0);

        assert_eq!(s.undo_label(), Some("Set track volume ×3"));
        assert_eq!(s.redo_label(), Some("Set track volume + 1 more"));
        assert!(s.label_step("Fader ride"));
        assert_eq!(s.history().steps[1].label, "Fader ride");
        // A named step keeps its name through undo and redo.
        s.undo(&me, Source::Ui);
        s.redo(&me, Source::Ui);
        assert_eq!(s.history().steps[1].label, "Fader ride");

        s.load(Project::default());
        assert_eq!(s.history().steps.len(), 0);
        assert!(!s.label_step("nothing"));
    }

    #[test]
    fn the_history_says_when_old_steps_fell_off() {
        let mut s = session();
        let me = Actor::human();
        for i in 0..super::HISTORY_LIMIT + 2 {
            s.execute(
                &me,
                Source::Ui,
                Command::SetTempo {
                    bpm: 60.0 + i as f64 % 100.0,
                },
            )
            .unwrap();
        }
        let h = s.history();
        assert_eq!(
            (h.position, h.steps.len()),
            (super::HISTORY_LIMIT, super::HISTORY_LIMIT)
        );
        assert!(h.truncated);
    }

    #[test]
    fn undo_back_to_a_revision_is_its_state_again() {
        let mut s = session();
        let me = Actor::human();
        let t = add_synth_track(&mut s);
        let saved = s.revision();
        assert!(s.is_state_of(saved));
        let vol = |db: f32| Command::SetTrackVolume {
            track: t,
            volume_db: db,
        };
        s.execute(&me, Source::Ui, vol(-3.0)).unwrap();
        assert!(!s.is_state_of(saved));
        s.undo(&me, Source::Ui);
        assert!(s.is_state_of(saved), "undone back to it");
        s.redo(&me, Source::Ui);
        assert!(!s.is_state_of(saved));
        s.undo(&me, Source::Ui);
        // The same project made anew is another state: there is no telling it is equal without
        // comparing, and the saved file's history is gone.
        s.execute(&me, Source::Ui, vol(0.0)).unwrap();
        assert!(!s.is_state_of(saved));

        // A gesture's further steps change the state, and undo comes back from all of them.
        let before = s.revision();
        s.execute_gesture(&me, Source::Ui, vol(-1.0), "fader")
            .unwrap();
        let mid = s.revision();
        s.execute_gesture(&me, Source::Ui, vol(-2.0), "fader")
            .unwrap();
        assert!(!s.is_state_of(mid));
        s.undo(&me, Source::Ui);
        assert!(s.is_state_of(before));
        // A load is a new state; unknown revisions are no state.
        s.load(Project::default());
        assert!(!s.is_state_of(before));
        assert!(s.is_state_of(s.revision()));
        assert!(!s.is_state_of(s.revision() + 5));
    }
}

#[cfg(test)]
mod snapshot_tests {
    use crate::*;

    #[test]
    fn a_snapshot_has_the_project_and_revision_and_logs_to_its_own_sink() {
        let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        struct Sink(std::sync::Arc<std::sync::Mutex<Vec<Action>>>);
        impl ActionSink for Sink {
            fn record(&mut self, _: &Actor, _: Source, a: &Action, _: &Project) {
                self.0.lock().unwrap().push(a.clone());
            }
        }
        let mut s = Session::new(Project::default());
        let me = Actor::human();
        s.execute(
            &me,
            Source::Ui,
            Command::AddTrack {
                name: "Lead".into(),
                kind: TrackKind::Instrument,
                color: None,
                index: None,
            },
        )
        .unwrap();
        let mut copy = s.snapshot(Box::new(Sink(log.clone())));
        assert_eq!(copy.revision(), s.revision());
        assert_eq!(copy.project(), s.project());
        assert!(!copy.can_undo(), "a snapshot has no history");
        copy.note_event(&me, Source::Mcp, "render", serde_json::json!({}));
        assert_eq!(copy.revision(), s.revision(), "an event is not a change");
        assert_eq!(
            log.lock().unwrap().len(),
            1,
            "the event went to the snapshot's sink"
        );
    }
}
