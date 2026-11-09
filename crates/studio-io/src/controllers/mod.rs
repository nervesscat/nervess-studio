//! Hardware controllers: declarative scripts for common keyboards, pad controllers and fader
//! boxes ([`profile`]), the scripts the studio knows and picking one by port name
//! ([`library`]), what their actions do in the studio ([`surface`]: the focused device, the
//! track bank, the drum pads, the transport) and soft takeover ([`pickup`]).

pub mod feedback;
pub mod hui;
pub mod library;
pub mod mcu;
pub mod pickup;
pub mod profile;
pub mod surface;
pub mod velocity;

#[cfg(test)]
mod tests;

pub use library::{builtin, Library, GENERIC};
pub use pickup::{Pickup, Takeover};
pub use profile::{
    Button, ControlBank, ControlValue, ControllerProfile, EncoderMode, PadBank, ProfileSummary,
    Protocol, StripButton, SurfaceAction, Trigger,
};
pub use surface::{Focus, Outcome, Surface, SurfaceView, TransportAction};
pub use velocity::VelocityCurve;
