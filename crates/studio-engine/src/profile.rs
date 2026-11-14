//! Performance profiles: the live path's cost knobs, chosen per user (the machine, not the song).
//!
//! The rule: a knob that changes what is heard is a profile knob, and the offline path (render,
//! export, the MCP render tools) never reads one. [`render_with_progress`](crate::render_with_progress)
//! takes no profile, so a render is the same whatever the live profile is.
//!
//! - [`Profile::Balanced`] is the default and sounds exactly as the engine did before profiles.
//! - [`Profile::Draft`] trades sound for CPU on a slow laptop: returns and the master chain sleep
//!   once silent, so their state freezes while silent.
//! - [`Profile::Quality`] and [`Profile::Precise`] are the reference for the live path. Precise
//!   is what render and export always use.
//!
//! [`Knobs`] are read by the live renderer (`returns_sleep`) and reported to the UI, which applies
//! `ui_fps` to its frame loop.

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

/// What a profile sets. Each field is one knob: the live renderer and the UI read them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Knobs {
    /// Returns and the master chain sleep once their input and output have been silent.
    pub returns_sleep: bool,
    /// The UI's frame-rate cap in frames per second; `None` is the display's rate.
    pub ui_fps: Option<u32>,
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
            },
            Profile::Balanced => Knobs {
                returns_sleep: false,
                ui_fps: Some(30),
            },
            Profile::Quality | Profile::Precise => Knobs {
                returns_sleep: false,
                ui_fps: None,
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
}
