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
        let mut next = self.project.clone();
        match apply(&mut next, &command) {
            Ok(outcome) => {
                let prev = std::mem::replace(&mut self.project, next);
                self.undo.push(prev);
                if self.undo.len() > HISTORY_LIMIT {
                    self.undo.remove(0);
                }
                self.redo.clear();
                self.revision += 1;
                self.emit(
                    actor,
                    source,
                    Action::Command {
                        command,
                        outcome: outcome.clone(),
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
        let joins = matches!(&self.gesture, Some((g, rev)) if g == gesture && *rev == self.revision)
            && !self.undo.is_empty();
        let before = joins.then(|| self.undo.pop()).flatten();
        let out = self.execute(actor, source, command);
        match (&out, before) {
            (Ok(_), Some(before)) => {
                // Replace this step's undo entry with the state from before the gesture.
                self.undo.pop();
                self.undo.push(before);
            }
            // Rejected: put the gesture's undo entry back as it was.
            (Err(_), Some(before)) => self.undo.push(before),
            _ => {}
        }
        if out.is_ok() {
            self.gesture = Some((gesture.to_string(), self.revision));
        }
        out
    }

    /// Runs several commands as one undo step; stops at the first error and rolls all back.
    pub fn execute_batch(
        &mut self,
        actor: &Actor,
        source: Source,
        commands: Vec<Command>,
    ) -> Result<Vec<Outcome>, CommandError> {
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
        self.undo.push(prev);
        self.redo.clear();
        self.revision += 1;
        for (command, outcome) in commands.into_iter().zip(outcomes.iter().cloned()) {
            self.emit(actor, source, Action::Command { command, outcome });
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
        self.undo.push(cur);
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
}
