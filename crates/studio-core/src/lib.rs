//! The project model and the command layer of nervess-studio.
//!
//! Everything that edits a project goes through [`Session::execute`] with a [`Command`]: the UI,
//! the MCP server, scripts. That single path gives undo/redo, atomic edits and a complete action
//! log for free. No audio code lives here.

pub mod command;
pub mod links;
pub mod live;
pub mod model;
pub mod session;
pub mod warp;

pub use command::{apply, Command, CommandError, NoteSpec, NoteTransform, Outcome};
pub use model::*;
pub use session::{Action, ActionSink, Actor, ActorKind, Session, Source};
pub use warp::{Warp, WarpMap, WarpMarker, WarpMode};

#[cfg(test)]
mod tests;
