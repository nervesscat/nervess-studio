//! Hardware controllers: declarative scripts for common keyboards, pad controllers and fader
//! boxes ([`profile`]), the scripts the studio knows and picking one by port name
//! ([`library`]).

pub mod library;
pub mod profile;

#[cfg(test)]
mod tests;

pub use library::{builtin, Library, GENERIC};
pub use profile::{
    Button, ControlBank, ControlValue, ControllerProfile, EncoderMode, PadBank, ProfileSummary,
    Protocol, StripButton, SurfaceAction, Trigger,
};
