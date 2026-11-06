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
}

impl Session {
    pub fn new(project: Project) -> Self {
        Self {
            project,
            undo: Vec::new(),
            redo: Vec::new(),
            sink: None,
            revision: 0,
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
