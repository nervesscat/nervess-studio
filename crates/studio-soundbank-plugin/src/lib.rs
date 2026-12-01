//! Nervess Soundbank: an instrument plugin that browses the studio's soundbank library,
//! downloads a bank when asked, and plays it (SF2 presets, SFZ regions with velocity layers,
//! round robins and loops, WAV folders) through the studio's own multisampler.
//!
//! One shared library, two formats: the CLAP entry (`clap_entry`) and the VST3 factory
//! (`GetPluginFactory`). Both are thin: [`core::Core`] holds the parameters, state and worker,
//! [`core::Engine`] is the audio thread's half. See `docs/developer/soundbanks.md`.

mod clap_plugin;
pub mod core;
pub mod locate;
mod vst3_plugin;

pub use clap_plugin::*;

#[cfg(test)]
mod tests;
