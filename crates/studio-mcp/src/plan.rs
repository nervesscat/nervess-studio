//! Building several commands into one undoable step.
//!
//! A tool that needs ids from its own earlier commands (add a track, then put an instrument on
//! it, then a clip on it) pushes them into a [`Plan`]. Each push is applied right away to a
//! scratch copy of the project, so it is validated early and its created ids are known; then
//! [`Plan::commit`] runs them all through `Session::execute_batch`, as one undo step that the
//! action log records like any other edit. `apply` is deterministic, so the ids the session
//! allocates are the ones the scratch copy allocated.

use crate::Ctx;
use serde_json::{json, Value};
use studio_core::{apply, Command, Id, Outcome, Project, Source};

pub struct Plan {
    scratch: Project,
    commands: Vec<Command>,
}

impl Plan {
    pub fn new(ctx: &Ctx) -> Self {
        Self {
            scratch: ctx.session.project().clone(),
            commands: Vec::new(),
        }
    }

    /// Adds a command; fails (and adds nothing) if it would be rejected.
    pub fn push(&mut self, command: Command) -> Result<Outcome, String> {
        let outcome = apply(&mut self.scratch, &command).map_err(|e| e.to_string())?;
        self.commands.push(command);
        Ok(outcome)
    }

    /// Adds a command that creates one thing and returns its id.
    pub fn create(&mut self, command: Command) -> Result<Id, String> {
        self.push(command)?
            .created
            .first()
            .copied()
            .ok_or_else(|| "command created nothing".to_string())
    }

    /// The project as it will be once the plan is committed.
    pub fn project(&self) -> &Project {
        &self.scratch
    }

    pub fn is_empty(&self) -> bool {
        self.commands.is_empty()
    }

    pub fn len(&self) -> usize {
        self.commands.len()
    }

    /// Runs every command as one undo step. An empty plan changes nothing.
    pub fn commit(self, ctx: &mut Ctx) -> Result<Vec<Outcome>, String> {
        if self.commands.is_empty() {
            return Ok(Vec::new());
        }
        let actor = ctx.actor.clone();
        ctx.session
            .execute_batch(&actor, Source::Mcp, self.commands)
            .map_err(|e| e.to_string())
    }
}

/// Runs commands as one undo step (no ids needed in between).
pub fn run(ctx: &mut Ctx, commands: Vec<Command>) -> Result<Vec<Outcome>, String> {
    let mut plan = Plan::new(ctx);
    for c in commands {
        plan.push(c)?;
    }
    plan.commit(ctx)
}

/// The usual reply of an editing tool: what it made plus the new revision.
pub fn reply(ctx: &Ctx, mut v: Value) -> Value {
    if !v.is_object() {
        v = json!({ "result": v });
    }
    v["revision"] = json!(ctx.session.revision());
    v
}
