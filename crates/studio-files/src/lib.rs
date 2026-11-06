//! Files of nervess-studio: project documents (JSON with a format version, autosave, recent
//! projects), MIDI file import/export, and bouncing the mix or per-track stems to WAV.
//!
//! No HTTP here: `studio-server` and the MCP tools call into this crate.

pub mod bounce;
pub mod midi;
pub mod project;
