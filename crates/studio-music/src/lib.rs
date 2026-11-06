//! Music generation helpers for agents: pure functions over notes, no project state.
//!
//! - [`euclid`]: euclidean rhythms (Bjorklund) as step grids and notes.
//! - [`melody`]: melodies constrained to a scale, a range and a contour.
//! - [`transform`]: retrograde and inversion, chromatic or within a scale.
//! - [`harmony`]: chord recognition from notes, and diatonic harmony lines.
//! - [`voicing`]: re-voicing chords already written: inversions, drop voicings, voice leading.
//! - [`groove`]: swing and feel templates, grooves taken from a played part, applied to notes.
//!
//! Scales are given as a tonic pitch class and the semitone offsets of their degrees
//! (`[0, 2, 4, 5, 7, 9, 11]` for major), so callers can bring their own key types.

pub mod euclid;
pub mod groove;
pub mod harmony;
pub mod melody;
pub mod rng;
pub mod transform;
pub mod voicing;

/// A scale as a tonic pitch class (0 = C) and ascending semitone offsets from it, the first 0.
#[derive(Clone, Debug, PartialEq)]
pub struct Scale {
    pub tonic: u8,
    pub intervals: Vec<u8>,
}

impl Scale {
    pub fn new(tonic: u8, intervals: &[u8]) -> Scale {
        Scale {
            tonic: tonic % 12,
            intervals: intervals.to_vec(),
        }
    }

    pub fn major(tonic: u8) -> Scale {
        Scale::new(tonic, &[0, 2, 4, 5, 7, 9, 11])
    }

    pub fn len(&self) -> usize {
        self.intervals.len()
    }

    pub fn is_empty(&self) -> bool {
        self.intervals.is_empty()
    }

    /// MIDI pitch of an absolute degree index, where index 0 is the tonic in MIDI octave -1
    /// (pitch class `tonic`, MIDI `tonic`). Negative indices go lower.
    pub fn pitch(&self, index: i32) -> i32 {
        let n = self.len() as i32;
        let (oct, i) = (index.div_euclid(n), index.rem_euclid(n));
        self.tonic as i32 + self.intervals[i as usize] as i32 + 12 * oct
    }

    /// The degree index at or just below `pitch` and the semitones `pitch` sits above it.
    pub fn index_of(&self, pitch: i32) -> (i32, i32) {
        let n = self.len() as i32;
        let rel = pitch - self.tonic as i32;
        let (oct, within) = (rel.div_euclid(12), rel.rem_euclid(12));
        let i = self
            .intervals
            .iter()
            .rposition(|&x| x as i32 <= within)
            .unwrap_or(0) as i32;
        (oct * n + i, within - self.intervals[i as usize] as i32)
    }

    pub fn contains(&self, pitch: i32) -> bool {
        self.index_of(pitch).1 == 0
    }

    /// Every scale pitch in `low..=high`, ascending.
    pub fn pitches_in(&self, low: i32, high: i32) -> Vec<i32> {
        if self.is_empty() || low > high {
            return Vec::new();
        }
        let (mut i, _) = self.index_of(low);
        let mut out = Vec::new();
        loop {
            let p = self.pitch(i);
            if p > high {
                return out;
            }
            if p >= low {
                out.push(p);
            }
            i += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn degrees_round_trip() {
        let d = Scale::new(2, &[0, 2, 3, 5, 7, 9, 10]); // D dorian
        for i in -20..40 {
            assert_eq!(d.index_of(d.pitch(i)), (i, 0));
        }
        assert_eq!(d.index_of(63), (d.index_of(62).0, 1));
        assert_eq!(Scale::major(0).pitches_in(60, 72).len(), 8);
        assert!(!Scale::major(0).contains(61));
    }
}
