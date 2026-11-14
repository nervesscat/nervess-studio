//! Performance profiles: the live path's cost knobs, chosen per user (the machine, not the song).
//!
//! The rule: a knob that changes what is heard is a profile knob, and the offline path (render,
//! export, the MCP render tools) never reads one. [`render_with_progress`](crate::render_with_progress)
//! takes no profile, so a render is the same whatever the live profile is.
//!
//! - [`Profile::Balanced`] is the default. It sounds like the engine before profiles, except
//!   that oversampling is capped at 2x and the noise floor of tape, chorus and lofi is gated
//!   while the transport is stopped.
//! - [`Profile::Draft`] trades sound for CPU on a slow laptop: returns and the master chain sleep
//!   once silent, voices are capped at four per instrument, oversampling is off, the noise
//!   floor is gated, and the fast approximations run.
//! - [`Profile::Quality`] and [`Profile::Precise`] are the reference for the live path. Precise
//!   is what render and export always use.
//!
//! [`Knobs`] are read by the live path: the renderer applies the sound knobs to its devices, the
//! server applies the rates and the buffer size, and the UI applies `ui_fps`.

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

/// A named set of live-path settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
pub enum Profile {
    Draft,
    #[default]
    Balanced,
    Quality,
    Precise,
}

/// What a profile sets. Each field is one knob: the live path and the UI read them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Knobs {
    /// Returns and the master chain sleep once their input and output have been silent.
    pub returns_sleep: bool,
    /// The UI's frame-rate cap in frames per second; `None` is the display's rate.
    pub ui_fps: Option<u32>,
    /// Most voices an instrument sounds at once (the oldest is stolen); `None` is the device's own.
    pub voice_cap: Option<usize>,
    /// Most oversampling (1, 2 or 4) the effects run at, whatever they are set to; `None` is
    /// the setting the device has.
    pub oversampling_cap: Option<usize>,
    /// Whether tape hiss, chorus noise and lofi crackle run while the transport is stopped.
    /// Off gates them then (they fade out and stay silent).
    pub noise_while_stopped: bool,
    /// Whether the master's spectrum is analysed while no spectrum view is shown.
    pub spectrum_when_hidden: bool,
    /// Meter frames per second while there is something to show.
    pub meter_hz: u32,
    /// Transport frames per second while playing.
    pub transport_hz: u32,
    /// The audio buffer in frames. Changing it restarts the output (a short dropout).
    pub buffer_frames: u32,
    /// Whether the fast approximations (`log`, `sin`, `powf` in the drive and the oscillators)
    /// replace the exact ones on the live path.
    pub fast_math: bool,
}

impl Profile {
    /// All four, from the lightest to the most exact.
    pub const ALL: [Profile; 4] = [
        Profile::Draft,
        Profile::Balanced,
        Profile::Quality,
        Profile::Precise,
    ];

    /// The name the settings file, the API and the MCP tools use.
    pub fn name(self) -> &'static str {
        match self {
            Profile::Draft => "draft",
            Profile::Balanced => "balanced",
            Profile::Quality => "quality",
            Profile::Precise => "precise",
        }
    }

    /// The profile a name stands for (case-insensitive), if any.
    pub fn parse(name: &str) -> Option<Profile> {
        Profile::ALL
            .into_iter()
            .find(|p| p.name().eq_ignore_ascii_case(name.trim()))
    }

    /// The knob values of this profile.
    pub fn knobs(self) -> Knobs {
        match self {
            Profile::Draft => Knobs {
                returns_sleep: true,
                ui_fps: Some(20),
                voice_cap: Some(4),
                oversampling_cap: Some(1),
                noise_while_stopped: false,
                spectrum_when_hidden: false,
                meter_hz: 10,
                transport_hz: 15,
                buffer_frames: 1024,
                fast_math: true,
            },
            Profile::Balanced => Knobs {
                returns_sleep: false,
                ui_fps: Some(30),
                voice_cap: None,
                oversampling_cap: Some(2),
                noise_while_stopped: false,
                spectrum_when_hidden: false,
                meter_hz: 20,
                transport_hz: 30,
                buffer_frames: 256,
                fast_math: false,
            },
            Profile::Quality | Profile::Precise => Knobs {
                returns_sleep: false,
                ui_fps: None,
                voice_cap: None,
                oversampling_cap: None,
                noise_while_stopped: true,
                spectrum_when_hidden: true,
                meter_hz: 20,
                transport_hz: 30,
                buffer_frames: 256,
                fast_math: false,
            },
        }
    }

    fn code(self) -> u8 {
        match self {
            Profile::Draft => 0,
            Profile::Balanced => 1,
            Profile::Quality => 2,
            Profile::Precise => 3,
        }
    }

    fn from_code(code: u8) -> Profile {
        match code {
            0 => Profile::Draft,
            2 => Profile::Quality,
            3 => Profile::Precise,
            _ => Profile::Balanced,
        }
    }
}

/// The live profile, shared between the control side (which sets it) and the audio thread
/// (which reads it at each callback). Setting and reading are single atomic operations.
#[derive(Clone, Debug)]
pub struct LiveProfile(Arc<AtomicU8>);

impl Default for LiveProfile {
    fn default() -> Self {
        LiveProfile::new(Profile::default())
    }
}

impl LiveProfile {
    pub fn new(profile: Profile) -> Self {
        LiveProfile(Arc::new(AtomicU8::new(profile.code())))
    }

    pub fn get(&self) -> Profile {
        Profile::from_code(self.0.load(Ordering::Relaxed))
    }

    pub fn set(&self, profile: Profile) {
        self.0.store(profile.code(), Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip_and_balanced_is_the_default() {
        for p in Profile::ALL {
            assert_eq!(Profile::parse(p.name()), Some(p));
            assert_eq!(Profile::from_code(p.code()), p);
        }
        assert_eq!(Profile::parse(" Draft "), Some(Profile::Draft));
        assert_eq!(Profile::parse("loud"), None);
        assert_eq!(Profile::default(), Profile::Balanced);
        assert_eq!(LiveProfile::default().get(), Profile::Balanced);
    }

    #[test]
    fn only_draft_lets_returns_sleep() {
        let on: Vec<_> = Profile::ALL
            .into_iter()
            .filter(|p| p.knobs().returns_sleep)
            .collect();
        assert_eq!(on, vec![Profile::Draft]);
    }

    #[test]
    fn the_knob_table_matches_the_design() {
        let (d, b, q) = (
            Profile::Draft.knobs(),
            Profile::Balanced.knobs(),
            Profile::Quality.knobs(),
        );
        assert_eq!(d.voice_cap, Some(4));
        assert_eq!(b.voice_cap, None);
        assert_eq!((d.meter_hz, b.meter_hz, q.meter_hz), (10, 20, 20));
        assert_eq!(
            (d.transport_hz, b.transport_hz, q.transport_hz),
            (15, 30, 30)
        );
        assert_eq!(
            (d.buffer_frames, b.buffer_frames, q.buffer_frames),
            (1024, 256, 256)
        );
        // Quality and Precise are the reference: no cap, every noise model and the spectrum on.
        assert_eq!(Profile::Quality.knobs(), Profile::Precise.knobs());
        assert_eq!(q.voice_cap, None);
        assert_eq!(q.oversampling_cap, None);
        assert!(q.noise_while_stopped && q.spectrum_when_hidden && !q.fast_math);
        // Balanced differs from the reference only in the two knobs that change what is heard.
        assert!(!b.noise_while_stopped && b.oversampling_cap == Some(2) && b.voice_cap.is_none());
    }
}
