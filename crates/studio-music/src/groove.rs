//! Grooves: per-step timing offsets and velocity weights over a cycle of grid steps. Named
//! templates (MPC-style 16th swing, shuffles, laid back, pushed) or one taken from a played
//! part, applied to other notes with separate quantize, timing and velocity amounts.

use studio_core::NoteSpec;

#[derive(Clone, Debug, PartialEq)]
pub struct Groove {
    /// Step length in beats.
    pub grid: f64,
    /// Per step of the cycle: how late (beats, negative = early) a note on it lands.
    pub offsets: Vec<f64>,
    /// Per step: velocity multiplier (1 = as played).
    pub velocities: Vec<f64>,
}

/// Template names for [`Groove::named`].
pub const NAMED: &[&str] = &[
    "straight",
    "mpc_54",
    "mpc_58",
    "mpc_62",
    "mpc_66",
    "mpc_71",
    "mpc_75",
    "swing8_58",
    "swing8_66",
    "shuffle",
    "laid_back",
    "push",
];

impl Groove {
    /// MPC-style swing: every second `grid` step moves so the pair splits `percent`:`100 -
    /// percent` (50 straight, 66 a triplet shuffle, 75 a dotted feel). Downbeats of the pair
    /// stay, slightly stronger.
    pub fn swing(percent: f64, grid: f64) -> Groove {
        let late = (percent.clamp(50.0, 75.0) / 50.0 - 1.0) * grid;
        Groove {
            grid,
            offsets: vec![0.0, late],
            velocities: vec![1.0, 0.85],
        }
    }

    pub fn named(name: &str) -> Option<Groove> {
        let n = name.trim().to_ascii_lowercase().replace([' ', '-'], "_");
        if let Some(p) = n.strip_prefix("mpc_").and_then(|p| p.parse::<f64>().ok()) {
            return Some(Groove::swing(p, 0.25));
        }
        if let Some(p) = n
            .strip_prefix("swing8_")
            .and_then(|p| p.parse::<f64>().ok())
        {
            return Some(Groove::swing(p, 0.5));
        }
        Some(match n.as_str() {
            "straight" => Groove {
                grid: 0.25,
                offsets: vec![0.0],
                velocities: vec![1.0],
            },
            "shuffle" => Groove::swing(66.67, 0.5),
            // A bar of 16ths: the backbeat (beats 2 and 4) drags, everything sits a hair late.
            "laid_back" => {
                let mut offsets = vec![0.01; 16];
                let mut velocities = vec![0.9; 16];
                for (i, (o, v)) in offsets.iter_mut().zip(velocities.iter_mut()).enumerate() {
                    if i % 4 == 0 {
                        *v = 1.0;
                    }
                    if i == 4 || i == 12 {
                        *o = 0.03;
                    }
                    if i % 2 == 1 {
                        *o = 0.02;
                        *v = 0.8;
                    }
                }
                Groove {
                    grid: 0.25,
                    offsets,
                    velocities,
                }
            }
            // Offbeats rush slightly ahead and are accented: driving, urgent.
            "push" => Groove {
                grid: 0.25,
                offsets: vec![0.0, -0.01, -0.02, -0.01],
                velocities: vec![1.0, 0.85, 0.95, 0.85],
            },
            _ => return None,
        })
    }

    /// The groove of a played part: for each of `steps` grid positions in the cycle, the
    /// average distance of the notes from the grid and their loudness relative to the part's
    /// average. Positions nobody played stay straight.
    pub fn extract(notes: &[NoteSpec], grid: f64, steps: usize) -> Groove {
        let steps = steps.max(1);
        let mut off = vec![(0.0, 0usize); steps];
        let mut vel = vec![0.0; steps];
        let mean = notes.iter().map(|n| n.velocity as f64).sum::<f64>() / notes.len().max(1) as f64;
        for n in notes {
            let i = (n.start / grid).round();
            let k = (i as i64).rem_euclid(steps as i64) as usize;
            off[k].0 += n.start - i * grid;
            off[k].1 += 1;
            vel[k] += n.velocity as f64;
        }
        Groove {
            grid,
            offsets: off
                .iter()
                .map(|&(s, c)| if c > 0 { s / c as f64 } else { 0.0 })
                .collect(),
            velocities: off
                .iter()
                .zip(&vel)
                .map(|(&(_, c), &v)| {
                    if c > 0 && mean > 0.0 {
                        (v / c as f64 / mean).clamp(0.2, 2.0)
                    } else {
                        1.0
                    }
                })
                .collect(),
        }
    }

    /// Moves notes onto the groove: each start is pulled `quantize` (0..1) of the way to its
    /// nearest grid step, then `timing` (0..1+) of the step's offset is added; velocities are
    /// scaled by `velocity` (0..1+) of the step's weight. Lengths keep their ends where they
    /// were unless that would make them vanish.
    pub fn apply(&self, notes: &mut [NoteSpec], quantize: f64, timing: f64, velocity: f64) {
        let n = self.offsets.len().max(1);
        for x in notes.iter_mut() {
            let i = (x.start / self.grid).round();
            let k = (i as i64).rem_euclid(n as i64) as usize;
            let end = x.start + x.length;
            let s = x.start
                + (i * self.grid - x.start) * quantize
                + self.offsets.get(k).copied().unwrap_or(0.0) * timing;
            x.start = s.max(0.0);
            x.length = (end - x.start).max(x.length.min(self.grid) * 0.5);
            let w = self.velocities.get(k).copied().unwrap_or(1.0);
            x.velocity = (x.velocity as f64 * (1.0 + (w - 1.0) * velocity)).clamp(0.05, 1.0) as f32;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sixteenths(n: usize) -> Vec<NoteSpec> {
        (0..n)
            .map(|i| NoteSpec {
                pitch: 42,
                start: i as f64 * 0.25,
                length: 0.125,
                velocity: 0.8,
            })
            .collect()
    }

    #[test]
    fn mpc_swing_moves_every_second_sixteenth() {
        let mut n = sixteenths(8);
        Groove::named("mpc_66")
            .unwrap()
            .apply(&mut n, 1.0, 1.0, 1.0);
        assert_eq!(n[0].start, 0.0);
        assert!((n[1].start - (0.25 + 0.08)).abs() < 1e-9, "{}", n[1].start);
        assert_eq!(n[2].start, 0.5);
        assert!(n[1].velocity < n[0].velocity);
        // 50 % is straight; the triplet shuffle on 8ths lands on the third triplet.
        let mut s = sixteenths(4);
        Groove::named("mpc_50")
            .unwrap()
            .apply(&mut s, 1.0, 1.0, 0.0);
        assert_eq!(s, sixteenths(4));
        let mut e = vec![sixteenths(3)[2].clone()];
        e[0].start = 0.5;
        Groove::named("shuffle")
            .unwrap()
            .apply(&mut e, 1.0, 1.0, 0.0);
        assert!((e[0].start - 2.0 / 3.0).abs() < 1e-3);
        assert!(Groove::named("polka").is_none());
        for name in NAMED {
            assert!(Groove::named(name).is_some(), "{name}");
        }
    }

    #[test]
    fn a_played_groove_transfers_to_another_part() {
        // A drummer: late offbeats, soft offbeats.
        let mut played = sixteenths(16);
        for (i, n) in played.iter_mut().enumerate() {
            if i % 2 == 1 {
                n.start += 0.04;
                n.velocity = 0.5;
            }
        }
        let g = Groove::extract(&played, 0.25, 16);
        assert!((g.offsets[1] - 0.04).abs() < 1e-9 && g.offsets[0].abs() < 1e-9);
        assert!(g.velocities[1] < 1.0 && g.velocities[0] > 1.0);
        let mut bass = sixteenths(4);
        bass[2].start += 0.03; // sloppy: quantize fixes it before the groove applies
        g.apply(&mut bass, 1.0, 1.0, 1.0);
        assert!((bass[1].start - 0.29).abs() < 1e-9);
        assert!((bass[2].start - 0.5).abs() < 1e-9);
        // Half strength, no quantize: half the offset on top of the played time.
        let mut b2 = sixteenths(2);
        g.apply(&mut b2, 0.0, 0.5, 0.0);
        assert!((b2[1].start - 0.27).abs() < 1e-9);
        assert_eq!(b2[1].velocity, 0.8);
    }

    #[test]
    fn stays_in_range() {
        let mut n = sixteenths(4);
        n[0].velocity = 1.0;
        let g = Groove {
            grid: 0.25,
            offsets: vec![-1.0],
            velocities: vec![2.0],
        };
        g.apply(&mut n, 1.0, 1.0, 1.0);
        assert!(n
            .iter()
            .all(|x| x.start >= 0.0 && x.length > 0.0 && x.velocity <= 1.0));
    }
}
