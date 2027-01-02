//! The project model and the command layer of nervess-studio.
//!
//! Everything that edits a project goes through [`Session::execute`] with a [`Command`]: the UI,
//! the MCP server, scripts. That single path gives undo/redo, atomic edits and a complete action
//! log for free. No audio code lives here.

pub mod audio_clip;
pub mod automation;
pub mod command;
pub mod comp;
pub mod controllers;
mod envelopes;
pub mod history;
pub mod links;
pub mod live;
pub mod model;
pub mod range;
pub mod routing;
pub mod session;
pub mod warp;

pub use audio_clip::{AudioClipProps, AudioClipPropsChange, FadeCurve, GainPoint, NormalizeMode};
pub use command::{apply, Command, CommandError, NoteSpec, NoteTransform, Outcome, CHORD_SPREAD};
pub use history::{History, Step};
pub use model::*;
pub use session::{Action, ActionSink, Actor, ActorKind, Session, Source};
pub use warp::{Warp, WarpMap, WarpMarker, WarpMode};

#[cfg(test)]
mod bounce_tests;
#[cfg(test)]
mod meter_tests;
#[cfg(test)]
mod tests;

#[cfg(test)]
mod channel_tests;
mod routing_tests;
mod track_delay_tests;
