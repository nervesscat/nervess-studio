//! Music theory helpers for agents: scales and modes, chords and progressions, arpeggios, drum
//! patterns, humanise, quantise, transpose, bass lines. Pure functions over notes; the tools in
//! `tools/music.rs` turn their results into commands.

pub mod chord;
pub mod lines;
pub mod progression;
pub mod rhythm;
pub mod scale;
