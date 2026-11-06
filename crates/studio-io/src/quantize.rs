//! Quantise-on-record: recorded notes pulled towards a grid as they land.

use serde::{Deserialize, Serialize};
use studio_core::Beats;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Quantize {
    /// Grid in beats (0.25 = sixteenth notes, 1/3 = eighth-note triplets).
    pub grid: Beats,
    /// How far towards the grid, 0..1 (1 = exactly on it).
    #[serde(default = "full")]
    pub strength: f32,
    /// Also quantise note ends (lengths stay at least a quarter of the grid).
    #[serde(default)]
    pub ends: bool,
}

fn full() -> f32 {
    1.0
}

impl Quantize {
    pub fn valid(&self) -> bool {
        self.grid.is_finite() && self.grid > 1e-6 && self.strength.is_finite()
    }

    fn snap(&self, at: Beats) -> Beats {
        let target = (at / self.grid).round() * self.grid;
        at + (target - at) * self.strength.clamp(0.0, 1.0) as f64
    }

    /// Quantises a note at absolute beat `start` lasting `length`; returns the new pair.
    pub fn apply(&self, start: Beats, length: Beats) -> (Beats, Beats) {
        if !self.valid() {
            return (start, length);
        }
        let s = self.snap(start);
        let len = if self.ends {
            (self.snap(start + length) - s).max(self.grid * 0.25)
        } else {
            length
        };
        (s, len)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snaps_starts_by_strength_and_optionally_ends() {
        let q = Quantize {
            grid: 0.25,
            strength: 1.0,
            ends: false,
        };
        assert_eq!(q.apply(1.1, 0.3), (1.0, 0.3));
        assert_eq!(q.apply(1.2, 0.3), (1.25, 0.3));
        let half = Quantize { strength: 0.5, ..q };
        let (s, _) = half.apply(1.1, 0.3);
        assert!((s - 1.05).abs() < 1e-12);
        let ends = Quantize { ends: true, ..q };
        let (s, l) = ends.apply(1.1, 0.6);
        assert_eq!((s, l), (1.0, 0.75));
        // A note shorter than the grid keeps a minimum length.
        assert_eq!(ends.apply(2.0, 0.05), (2.0, 0.0625));
        let off = Quantize { grid: 0.0, ..q };
        assert_eq!(off.apply(1.1, 0.3), (1.1, 0.3));
    }
}
