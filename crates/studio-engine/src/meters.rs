//! Level meters shared between the audio thread (writer) and any number of readers.
//!
//! Lock-free: every value is an atomic. The audio thread publishes each block's levels with a
//! meter ballistic (instant attack, exponential fall), so readers can poll at any rate and see a
//! steady meter without missing peaks.

use crate::renderer::Level;
use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};
use studio_core::Id;

/// Tracks the meters can show; tracks past this are not metered.
pub const MAX_TRACKS: usize = 256;

/// Seconds for a meter to fall by 20 dB.
const FALL_SECONDS: f32 = 0.6;

#[derive(Default)]
struct AtomicLevel {
    peak: [AtomicU32; 2],
    rms: [AtomicU32; 2],
}

impl AtomicLevel {
    fn publish(&self, level: &Level, fall: f32) {
        for ch in 0..2 {
            let held = f32::from_bits(self.peak[ch].load(Relaxed)) * fall;
            self.peak[ch].store(level.peak[ch].max(held).to_bits(), Relaxed);
            let held = f32::from_bits(self.rms[ch].load(Relaxed)) * fall;
            self.rms[ch].store(level.rms[ch].max(held).to_bits(), Relaxed);
        }
    }

    fn read(&self) -> Level {
        let get = |a: &[AtomicU32; 2]| [0, 1].map(|ch| f32::from_bits(a[ch].load(Relaxed)));
        Level {
            peak: get(&self.peak),
            rms: get(&self.rms),
        }
    }

    fn clear(&self) {
        for ch in 0..2 {
            self.peak[ch].store(0, Relaxed);
            self.rms[ch].store(0, Relaxed);
        }
    }
}

#[derive(Default)]
struct TrackSlot {
    id: AtomicU64,
    level: AtomicLevel,
}

/// Per-track and master meters, plus a clip indicator for the master.
pub struct Meters {
    master: AtomicLevel,
    tracks: Box<[TrackSlot]>,
    count: AtomicUsize,
    clipped: AtomicBool,
}

impl Default for Meters {
    fn default() -> Self {
        Self {
            master: AtomicLevel::default(),
            tracks: (0..MAX_TRACKS).map(|_| TrackSlot::default()).collect(),
            count: AtomicUsize::new(0),
            clipped: AtomicBool::new(false),
        }
    }
}

/// What the meters show right now: linear levels (1.0 = 0 dBFS).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct MeterFrame {
    /// Peak (left, right) per track, by track id.
    pub tracks: BTreeMap<Id, [f32; 2]>,
    pub master: [f32; 2],
}

/// Meters with RMS as well as peak.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MeterLevels {
    pub tracks: Vec<(Id, Level)>,
    pub master: Level,
    /// The master went over 0 dBFS since the last [`Meters::reset_clip`].
    pub clipped: bool,
}

impl Meters {
    /// The fall factor per block of `frames` frames.
    pub(crate) fn fall(frames: usize, sample_rate: f32) -> f32 {
        // 20 dB = a factor of 10 over FALL_SECONDS.
        0.1f32.powf(frames as f32 / (sample_rate * FALL_SECONDS))
    }

    /// Audio thread: publishes one block's levels. Does not allocate.
    pub(crate) fn publish(
        &self,
        tracks: impl Iterator<Item = (Id, Level)>,
        master: Level,
        fall: f32,
    ) {
        let mut n = 0;
        for (slot, (id, level)) in self.tracks.iter().zip(tracks) {
            if slot.id.swap(id, Relaxed) != id {
                slot.level.clear();
            }
            slot.level.publish(&level, fall);
            n += 1;
        }
        self.count.store(n, Relaxed);
        self.master.publish(&master, fall);
        if master.peak[0] > 1.0 || master.peak[1] > 1.0 {
            self.clipped.store(true, Relaxed);
        }
    }

    /// Audio thread: lets every meter fall (transport stopped, nothing rendered).
    pub(crate) fn clear(&self) {
        for slot in self.tracks.iter() {
            slot.level.clear();
        }
        self.master.clear();
    }

    /// Peaks, as streamed to the UI.
    pub fn frame(&self) -> MeterFrame {
        let n = self.count.load(Relaxed).min(MAX_TRACKS);
        MeterFrame {
            tracks: self.tracks[..n]
                .iter()
                .map(|s| (s.id.load(Relaxed), s.level.read().peak))
                .collect(),
            master: self.master.read().peak,
        }
    }

    pub fn levels(&self) -> MeterLevels {
        let n = self.count.load(Relaxed).min(MAX_TRACKS);
        MeterLevels {
            tracks: self.tracks[..n]
                .iter()
                .map(|s| (s.id.load(Relaxed), s.level.read()))
                .collect(),
            master: self.master.read(),
            clipped: self.clipped.load(Relaxed),
        }
    }

    pub fn reset_clip(&self) {
        self.clipped.store(false, Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meters_hold_peaks_and_fall() {
        let m = Meters::default();
        let loud = Level {
            peak: [0.8, 0.4],
            rms: [0.5, 0.2],
        };
        let fall = Meters::fall(256, 48_000.0);
        m.publish([(7, loud)].into_iter(), loud, fall);
        assert_eq!(m.frame().tracks[&7], [0.8, 0.4]);
        for _ in 0..10 {
            m.publish([(7, Level::default())].into_iter(), Level::default(), fall);
        }
        let p = m.frame().tracks[&7][0];
        assert!(p < 0.8 && p > 0.3, "{p}");
        assert!(!m.levels().clipped);
        let hot = Level {
            peak: [1.2, 0.0],
            rms: [0.9, 0.0],
        };
        m.publish(std::iter::empty(), hot, fall);
        assert!(m.levels().clipped);
        assert!(m.frame().tracks.is_empty());
    }
}
