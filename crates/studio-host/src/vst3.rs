//! VST3 hosting: describing the plugins in a `.vst3` bundle, and running one as a studio device.

use crate::PluginDesc;
use std::path::Path;
use studio_device::{DeviceInfo, Effect, Instrument};

/// The plugins in a `.vst3` bundle, each with its parameters (read from an instance).
pub fn describe(path: &Path) -> Result<Vec<PluginDesc>, String> {
    Err(format!(
        "{}: VST3 hosting is not implemented yet",
        path.display()
    ))
}

/// Loads, initialises and activates an instrument plugin. `info` is its registry info.
pub fn instrument(
    desc: &PluginDesc,
    _info: &'static DeviceInfo,
    _sample_rate: f32,
) -> Result<Box<dyn Instrument>, String> {
    Err(format!(
        "{}: VST3 hosting is not implemented yet",
        desc.name
    ))
}

/// Loads, initialises and activates an effect plugin.
pub fn effect(
    desc: &PluginDesc,
    _info: &'static DeviceInfo,
    _sample_rate: f32,
) -> Result<Box<dyn Effect>, String> {
    Err(format!(
        "{}: VST3 hosting is not implemented yet",
        desc.name
    ))
}
