//! A session: the open project, its undo history, and the hook every executed action goes through.

use crate::command::{apply, Command, CommandError, Outcome};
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

pub struct Session {
    project: Project,
    undo: Vec<Project>,
    redo: Vec<Project>,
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
            sink: None,
            revision: 0,
            gesture: None,
        }
    }

    pub fn with_sink(mut self, sink: Box<dyn ActionSink>) -> Self {
        self.sink = Some(sink);
        self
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
                if !joins {
                    self.push_undo(prev);
                }
                self.redo.clear();
                self.revision += 1;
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
        let joins =
            matches!(&self.gesture, Some((g, rev)) if g == gesture && *rev == self.revision);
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
        if commands.is_empty() {
            return Ok(Vec::new());
        }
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
        self.push_undo(prev);
        self.redo.clear();
        self.revision += 1;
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
                    joins: Some(i > 0),
                },
            );
        }
        Ok(outcomes)
    }

    pub fn undo(&mut self, actor: &Actor, source: Source) -> bool {
        let Some(prev) = self.undo.pop() else {
            return false;
        };
        let cur = std::mem::replace(&mut self.project, prev);
        self.redo.push(cur);
        self.revision += 1;
        self.emit(actor, source, Action::Undo);
        true
    }

    pub fn redo(&mut self, actor: &Actor, source: Source) -> bool {
        let Some(next) = self.redo.pop() else {
            return false;
        };
        let cur = std::mem::replace(&mut self.project, next);
        self.push_undo(cur);
        self.revision += 1;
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
        self.revision += 1;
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

    fn push_undo(&mut self, prev: Project) {
        self.undo.push(prev);
        if self.undo.len() > HISTORY_LIMIT {
            self.undo.remove(0);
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
}
