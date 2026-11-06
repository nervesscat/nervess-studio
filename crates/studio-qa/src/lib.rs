//! Sound-quality measurements for the built-in instruments and effects.
//!
//! Agents cannot listen, so every device is measured the way an audio engineer would check it on
//! a bench: aliasing of high notes, clicks on note on/off, DC offset, stereo phase, envelope
//! timing, zipper noise on fast parameter moves, filter slopes and self-oscillation tracking,
//! reverb and delay tails. The measurements live here; the thresholds live in `tests/`, and
//! `cargo run -p studio-qa --bin sound-report` writes them all to `docs/sound-quality.md`.
//!
//! Everything renders offline under [`studio_dsp::FlushDenormals`], as the engine does.

pub mod checks;
pub mod fx_alias;
pub mod hardware;
pub mod limits;
pub mod measure;
pub mod render;
pub mod spectrum;
pub mod timing;
pub mod tuning;

pub use measure::*;
pub use render::*;
pub use spectrum::*;

/// The sample rate measurements run at unless they say otherwise.
pub const SR: f32 = 48_000.0;
