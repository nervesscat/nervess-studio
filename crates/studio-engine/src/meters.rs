//! Level meters shared between the audio thread (writer) and any number of readers.
//!
//! Lock-free: every value is an atomic. The audio thread publishes each block's levels with a
//! meter ballistic (instant attack, exponential fall), so readers can poll at any rate and see a
//! steady meter without missing peaks.
//!
//! Each meter also holds its highest peak since the last [`Meters::reset_held`]: the number a
//! mixer shows above a fader, which turns red once it went over 0 dBFS.

use crate::master_analysis::{MasterAnalysis, BANDS};
use crate::renderer::Level;
use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};
use studio_core::Id;

/// Tracks the meters can show; tracks past this are not metered.
pub const MAX_TRACKS: usize = 256;

/// Effects whose gain reduction the meters carry at once; past this they are not metered.
pub const MAX_REDUCTIONS: usize = 64;

/// Seconds for a meter to fall by 20 dB.
const FALL_SECONDS: f32 = 0.6;

#[derive(Default)]
struct AtomicLevel {
    peak: [AtomicU32; 2],
    rms: [AtomicU32; 2],
    /// The highest peak since the last reset; neither falls nor is cleared by a stop.
    held: [AtomicU32; 2],
}

impl AtomicLevel {
    fn publish(&self, level: &Level, fall: f32) {
        for ch in 0..2 {
            let held = f32::from_bits(self.peak[ch].load(Relaxed)) * fall;
            self.peak[ch].store(level.peak[ch].max(held).to_bits(), Relaxed);
            let held = f32::from_bits(self.rms[ch].load(Relaxed)) * fall;
            self.rms[ch].store(level.rms[ch].max(held).to_bits(), Relaxed);
            // A NaN peak must not stick: `f32::max` keeps the other operand.
            let held = f32::from_bits(self.held[ch].load(Relaxed));
            self.held[ch].store(held.max(level.peak[ch]).to_bits(), Relaxed);
        }
    }

    fn held(&self) -> [f32; 2] {
        [0, 1].map(|ch| f32::from_bits(self.held[ch].load(Relaxed)))
    }

    fn reset_held(&self) {
        for ch in 0..2 {
            self.held[ch].store(0, Relaxed);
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

/// [`MasterAnalysis`] as atomics.
struct AtomicAnalysis {
    correlation: AtomicU32,
    balance: AtomicU32,
    width: AtomicU32,
    bands: [AtomicU32; BANDS],
}

impl Default for AtomicAnalysis {
    fn default() -> Self {
        Self {
            correlation: AtomicU32::new(0),
            balance: AtomicU32::new(0),
            width: AtomicU32::new(0),
            bands: std::array::from_fn(|_| AtomicU32::new(0)),
        }
    }
}

impl AtomicAnalysis {
    fn publish(&self, a: &MasterAnalysis) {
        self.correlation.store(a.correlation.to_bits(), Relaxed);
        self.balance.store(a.balance.to_bits(), Relaxed);
        self.width.store(a.width.to_bits(), Relaxed);
        for (slot, v) in self.bands.iter().zip(&a.bands) {
            slot.store(v.to_bits(), Relaxed);
        }
    }

    fn read(&self) -> MasterAnalysis {
        let get = |a: &AtomicU32| f32::from_bits(a.load(Relaxed));
        MasterAnalysis {
            correlation: get(&self.correlation),
            balance: get(&self.balance),
            width: get(&self.width),
            bands: std::array::from_fn(|i| get(&self.bands[i])),
        }
    }
}

#[derive(Default)]
struct TrackSlot {
    id: AtomicU64,
    level: AtomicLevel,
    /// The track's share of the block's time (f32 bits; 1.0 = the whole deadline).
    dsp: AtomicU32,
}

/// One effect's gain reduction (dB, as f32 bits).
#[derive(Default)]
struct ReductionSlot {
    id: AtomicU64,
    db: AtomicU32,
}

/// Per-track and master meters, plus a clip indicator and the stereo/spectrum analysis of the
/// master.
pub struct Meters {
    master: AtomicLevel,
    analysis: AtomicAnalysis,
    tracks: Box<[TrackSlot]>,
    count: AtomicUsize,
    reductions: Box<[ReductionSlot]>,
    reduction_count: AtomicUsize,
    clipped: AtomicBool,
}

impl Default for Meters {
    fn default() -> Self {
        Self {
            master: AtomicLevel::default(),
            analysis: AtomicAnalysis::default(),
            tracks: (0..MAX_TRACKS).map(|_| TrackSlot::default()).collect(),
            count: AtomicUsize::new(0),
            reductions: (0..MAX_REDUCTIONS)
                .map(|_| ReductionSlot::default())
                .collect(),
            reduction_count: AtomicUsize::new(0),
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
    /// RMS (left, right) of the master.
    pub master_rms: [f32; 2],
    pub master_analysis: MasterAnalysis,
    /// RMS (left, right) per track, by track id, for the mixer's RMS and K-scale meters.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub track_rms: BTreeMap<Id, [f32; 2]>,
    /// Gain reduction (dB, > 0) of the effects turning their signal down, by device id;
    /// effects not reducing are left out.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub reduction: BTreeMap<Id, f32>,
    /// Each track's share of the audio deadline (1.0 = all of it), tracks under 0.01% left out.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub dsp: BTreeMap<Id, f32>,
}

/// The highest peak of a meter since the last [`Meters::reset_held`], linear per channel.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct HeldPeak {
    pub peak: [f32; 2],
    /// Either channel went over 0 dBFS.
    pub clipped: bool,
}

impl HeldPeak {
    fn new(peak: [f32; 2]) -> Self {
        Self {
            peak,
            clipped: peak[0] > 1.0 || peak[1] > 1.0,
        }
    }

    /// The louder channel in dBFS (`-inf` for silence), for a readout above a fader.
    pub fn db(&self) -> f32 {
        20.0 * self.peak[0].max(self.peak[1]).log10()
    }
}

/// Every meter's held peak, as a mixer shows them above its faders.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct HeldPeaks {
    pub tracks: BTreeMap<Id, HeldPeak>,
    pub master: HeldPeak,
}

/// Meters with RMS as well as peak.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MeterLevels {
    pub tracks: Vec<(Id, Level)>,
    pub master: Level,
    pub master_analysis: MasterAnalysis,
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
                slot.level.reset_held();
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

    /// Audio thread: publishes the master's latest analysis. Does not allocate.
    pub(crate) fn publish_analysis(&self, analysis: &MasterAnalysis) {
        self.analysis.publish(analysis);
    }

    /// Audio thread: publishes the effects' gain reduction for this block. Does not allocate.
    pub(crate) fn publish_reductions(&self, reductions: impl Iterator<Item = (Id, f32)>) {
        let mut n = 0;
        for (slot, (id, db)) in self.reductions.iter().zip(reductions) {
            slot.id.store(id, Relaxed);
            slot.db.store(db.to_bits(), Relaxed);
            n += 1;
        }
        self.reduction_count.store(n, Relaxed);
    }

    /// Audio thread: each track's rendering cost as a share of the block's duration
    /// (`block_ns`), in the same order as the levels. Does not allocate.
    pub(crate) fn publish_costs(&self, costs: impl Iterator<Item = (Id, f32)>, block_ns: f32) {
        let block_ns = block_ns.max(1.0);
        for (slot, (id, ns)) in self.tracks.iter().zip(costs) {
            if slot.id.load(Relaxed) == id {
                slot.dsp.store((ns / block_ns).to_bits(), Relaxed);
            }
        }
    }

    /// Each track's share of the audio deadline (1.0 = all of it) as last published; tracks
    /// costing under 0.01% are left out.
    pub fn dsp(&self) -> BTreeMap<Id, f32> {
        let n = self.count.load(Relaxed).min(MAX_TRACKS);
        self.tracks[..n]
            .iter()
            .map(|s| (s.id.load(Relaxed), f32::from_bits(s.dsp.load(Relaxed))))
            .filter(|(_, d)| d.is_finite() && *d >= 1e-4)
            .collect()
    }

    /// Audio thread: lets every meter fall (transport stopped, nothing rendered).
    pub(crate) fn clear(&self) {
        for slot in self.tracks.iter() {
            slot.level.clear();
            slot.dsp.store(0, Relaxed);
        }
        self.master.clear();
        self.analysis.publish(&MasterAnalysis::default());
        self.reduction_count.store(0, Relaxed);
    }

    /// Peaks and RMS of every meter, plus the master's analysis, as streamed to the UI.
    pub fn frame(&self) -> MeterFrame {
        let n = self.count.load(Relaxed).min(MAX_TRACKS);
        let master = self.master.read();
        let levels: Vec<(Id, Level)> = self.tracks[..n]
            .iter()
            .map(|s| (s.id.load(Relaxed), s.level.read()))
            .collect();
        MeterFrame {
            tracks: levels.iter().map(|(id, l)| (*id, l.peak)).collect(),
            track_rms: levels.iter().map(|(id, l)| (*id, l.rms)).collect(),
            master: master.peak,
            master_rms: master.rms,
            master_analysis: self.analysis.read(),
            reduction: self.reductions[..self.reduction_count.load(Relaxed).min(MAX_REDUCTIONS)]
                .iter()
                .map(|s| (s.id.load(Relaxed), f32::from_bits(s.db.load(Relaxed))))
                .collect(),
            dsp: self.dsp(),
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
            master_analysis: self.analysis.read(),
            clipped: self.clipped.load(Relaxed),
        }
    }

    pub fn reset_clip(&self) {
        self.clipped.store(false, Relaxed);
    }

    /// The highest peak of every meter since the last [`Meters::reset_held`].
    pub fn held(&self) -> HeldPeaks {
        let n = self.count.load(Relaxed).min(MAX_TRACKS);
        HeldPeaks {
            tracks: self.tracks[..n]
                .iter()
                .map(|s| (s.id.load(Relaxed), HeldPeak::new(s.level.held())))
                .collect(),
            master: HeldPeak::new(self.master.held()),
        }
    }

    /// Forgets every held peak, and the master's clip indicator with them (clicking a
    /// mixer's peak readout).
    pub fn reset_held(&self) {
        for slot in self.tracks.iter() {
            slot.level.reset_held();
        }
        self.master.reset_held();
        self.reset_clip();
    }

    /// Forgets one track's held peak (clicking that track's readout). Unknown ids do nothing.
    pub fn reset_held_track(&self, track: Id) {
        let n = self.count.load(Relaxed).min(MAX_TRACKS);
        for slot in self.tracks[..n].iter() {
            if slot.id.load(Relaxed) == track {
                slot.level.reset_held();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gain_reduction_is_carried_per_device_and_cleared_on_stop() {
        let m = Meters::default();
        assert!(m.frame().reduction.is_empty());
        m.publish_reductions([(3, 4.5), (9, 0.5)].into_iter());
        let f = m.frame();
        assert_eq!(f.reduction.get(&3), Some(&4.5));
        assert_eq!(f.reduction.len(), 2);
        // A later block with fewer reducing effects drops the others.
        m.publish_reductions([(9, 1.0)].into_iter());
        assert_eq!(m.frame().reduction.keys().copied().collect::<Vec<_>>(), [9]);
        m.clear();
        assert!(m.frame().reduction.is_empty());
    }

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

    #[test]
    fn held_peaks_stay_until_reset() {
        let m = Meters::default();
        let fall = Meters::fall(256, 48_000.0);
        let lvl = |l: f32, r: f32| Level {
            peak: [l, r],
            rms: [l / 2.0, r / 2.0],
        };
        m.publish(
            [(1, lvl(0.5, 1.5)), (2, lvl(0.25, 0.1))].into_iter(),
            lvl(0.9, 0.8),
            fall,
        );
        for _ in 0..100 {
            m.publish(
                [(1, lvl(0.0, 0.0)), (2, lvl(0.0, 0.0))].into_iter(),
                lvl(0.0, 0.0),
                fall,
            );
        }
        // A stop clears the meters but not what they held.
        m.clear();
        let h = m.held();
        assert_eq!(h.tracks[&1].peak, [0.5, 1.5]);
        assert!(h.tracks[&1].clipped);
        assert!(!h.tracks[&2].clipped);
        assert!(
            (h.tracks[&2].db() - (-12.04)).abs() < 0.01,
            "{}",
            h.tracks[&2].db()
        );
        assert_eq!(h.master.peak, [0.9, 0.8]);
        assert!(!h.master.clipped);
        assert!(m.frame().tracks[&1][1] < 0.01);

        m.reset_held_track(1);
        let h = m.held();
        assert_eq!(h.tracks[&1].peak, [0.0, 0.0]);
        assert_eq!(h.tracks[&1].db(), f32::NEG_INFINITY);
        assert_eq!(h.tracks[&2].peak, [0.25, 0.1]);

        m.publish([(1, lvl(1.2, 0.0))].into_iter(), lvl(1.1, 0.0), fall);
        assert!(m.levels().clipped && m.held().master.clipped);
        m.reset_held();
        let h = m.held();
        assert_eq!(h.master.peak, [0.0, 0.0]);
        assert_eq!(h.tracks[&1].peak, [0.0, 0.0]);
        assert!(!m.levels().clipped);
    }

    #[test]
    fn the_frame_carries_each_tracks_rms() {
        let m = Meters::default();
        assert!(m.frame().track_rms.is_empty());
        let lvl = |p: f32, r: f32| Level {
            peak: [p, p],
            rms: [r, r / 2.0],
        };
        let fall = Meters::fall(256, 48_000.0);
        m.publish(
            [(4, lvl(0.8, 0.5)), (6, lvl(0.2, 0.1))].into_iter(),
            lvl(0.9, 0.6),
            fall,
        );
        let f = m.frame();
        assert_eq!(f.track_rms[&4], [0.5, 0.25]);
        assert_eq!(f.track_rms[&6], [0.1, 0.05]);
        assert_eq!(f.tracks[&4], [0.8, 0.8]);
        assert_eq!(
            f.track_rms.keys().collect::<Vec<_>>(),
            f.tracks.keys().collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_slot_taken_by_another_track_forgets_the_old_peak() {
        let m = Meters::default();
        let fall = Meters::fall(256, 48_000.0);
        let loud = Level {
            peak: [0.9, 0.9],
            rms: [0.5, 0.5],
        };
        m.publish([(1, loud)].into_iter(), loud, fall);
        m.publish([(2, Level::default())].into_iter(), loud, fall);
        assert_eq!(m.held().tracks[&2].peak, [0.0, 0.0]);
    }

    #[test]
    fn analysis_round_trips_and_clears() {
        let m = Meters::default();
        let mut a = MasterAnalysis {
            correlation: -0.5,
            balance: 0.25,
            width: 0.75,
            ..MasterAnalysis::default()
        };
        a.bands[17] = 0.5;
        m.publish_analysis(&a);
        assert_eq!(m.frame().master_analysis, a);
        assert_eq!(m.levels().master_analysis, a);
        m.clear();
        assert_eq!(m.frame().master_analysis, MasterAnalysis::default());
    }
}
