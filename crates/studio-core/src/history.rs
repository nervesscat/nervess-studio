//! The undo history as clients see it: one labelled step per undo step, who made it and when,
//! and where the session stands among them. [`Session::history`](crate::Session::history) lists
//! it and [`Session::jump`](crate::Session::jump) goes to any point of it.

use crate::command::Command;
use crate::session::{Actor, Source};
use serde::{Deserialize, Serialize};

/// One undo step: a command, a batch, or a gesture's commands.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Step {
    /// What the step did, for a menu or list: "Set track volume", "Add track + 3 more".
    pub label: String,
    pub actor: Actor,
    pub source: Source,
    /// Unix time in milliseconds when the step was made (its last command, for a gesture).
    pub at_ms: u64,
    /// The step's commands, in order (at most [`STEP_COMMANDS`]; `count` says how many).
    pub commands: Vec<Command>,
    pub count: usize,
    /// Whether `label` was given (by [`Session::label_step`](crate::Session::label_step)) rather
    /// than made from the commands.
    #[serde(default)]
    pub named: bool,
}

/// How many of a step's commands it keeps for showing; a long batch keeps its first ones.
pub const STEP_COMMANDS: usize = 32;

impl Step {
    pub(crate) fn new(actor: &Actor, source: Source, commands: &[Command]) -> Self {
        Self {
            label: label(commands),
            actor: actor.clone(),
            source,
            at_ms: now_ms(),
            commands: commands.iter().take(STEP_COMMANDS).cloned().collect(),
            count: commands.len(),
            named: false,
        }
    }

    /// Adds a command to the step (a further step of a gesture).
    pub(crate) fn join(&mut self, command: &Command) {
        if self.commands.len() < STEP_COMMANDS {
            self.commands.push(command.clone());
        }
        self.count += 1;
        self.at_ms = now_ms();
        if !self.named {
            self.label = label_counted(&self.commands, self.count);
        }
    }
}

/// The undo history: the steps that can be undone, oldest first, then those that can be
/// redone, next first. `position` steps are applied: undoing them all gives the project as it
/// was loaded (or as far back as the history reaches).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct History {
    pub position: usize,
    pub steps: Vec<Step>,
    /// Whether steps older than the first fell off the history limit.
    pub truncated: bool,
}

/// A command's type as a phrase: `set_track_volume` → "Set track volume".
pub fn command_label(c: &Command) -> String {
    let ty = serde_json::to_value(c)
        .ok()
        .and_then(|v| v.get("type").and_then(|t| t.as_str()).map(String::from))
        .unwrap_or_default();
    let mut s = ty.replace('_', " ");
    if let Some(first) = s.get(0..1) {
        let upper = first.to_uppercase();
        s.replace_range(0..1, &upper);
    }
    s
}

/// A step's label: its command's, `"<first> ×n"` when every command is of one type (a gesture,
/// a batch of the same edit), else `"<first> + n more"`.
pub fn label(commands: &[Command]) -> String {
    label_counted(commands, commands.len())
}

fn label_counted(commands: &[Command], count: usize) -> String {
    let Some(first) = commands.first() else {
        return String::new();
    };
    let one = command_label(first);
    if count <= 1 {
        return one;
    }
    let same = commands.iter().all(|c| command_label(c) == one);
    if same {
        format!("{one} ×{count}")
    } else {
        format!("{one} + {} more", count - 1)
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}
