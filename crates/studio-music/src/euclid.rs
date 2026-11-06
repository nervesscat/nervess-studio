//! Euclidean rhythms: `pulses` hits spread as evenly as possible over `steps` (Toussaint's
//! E(k, n)), rotated, as a step grid or as notes.
//!
//! The unrotated pattern starts on a hit: E(3, 8) is `x..x..x.` (the tresillo), E(5, 8) is
//! `x.x.xx.x` (a rotation of the cinquillo `x.xx.xx.`).

use studio_core::NoteSpec;

/// Well-known euclidean rhythms by name: (name, pulses, steps, rotation, what it is).
pub const NAMED: &[(&str, usize, usize, i32, &str)] = &[
    (
        "tresillo",
        3,
        8,
        0,
        "Cuban tresillo, the habanera / reggaeton / dembow bass",
    ),
    ("cinquillo", 5, 8, 6, "Cuban cinquillo"),
    ("aksak", 4, 9, 0, "Turkish aksak, 2+2+2+3"),
    ("samba", 7, 16, 0, "samba / Brazilian necklace"),
    (
        "west_african_bell",
        7,
        12,
        0,
        "the West African standard bell pattern",
    ),
    ("ruchenitza", 3, 7, 0, "Bulgarian ruchenitza, 2+2+3"),
    ("four_on_floor", 4, 16, 0, "a kick on every beat"),
    ("offbeat_hats", 4, 16, 2, "an open hat on every 'and'"),
];

/// E(`pulses`, `steps`) rotated `rotate` steps later (negative: earlier). `pulses` is clamped
/// to `steps`; zero steps give an empty pattern.
pub fn pattern(pulses: usize, steps: usize, rotate: i32) -> Vec<bool> {
    if steps == 0 {
        return Vec::new();
    }
    let k = pulses.min(steps);
    let base: Vec<bool> = (0..steps).map(|i| (i * k) % steps < k).collect();
    let r = (rotate as i64).rem_euclid(steps as i64) as usize;
    (0..steps).map(|i| base[(i + steps - r) % steps]).collect()
}

/// A named pattern (see [`NAMED`]) as (pulses, steps, rotation).
pub fn named(name: &str) -> Option<(usize, usize, i32)> {
    let n = name.trim().to_ascii_lowercase().replace([' ', '-'], "_");
    NAMED
        .iter()
        .find(|e| e.0 == n)
        .map(|&(_, k, s, r, _)| (k, s, r))
}

/// The pattern as grid text: `x` for a hit, `.` for a rest.
pub fn grid(p: &[bool]) -> String {
    p.iter().map(|&h| if h { 'x' } else { '.' }).collect()
}

/// Notes for `pattern` at `pitch`, one step every `step` beats, repeated for `cycles` cycles.
/// Each hit lasts `gate` (0..1) of a step; the first hit of every cycle gets `accent` added to
/// `velocity` (clamped to 1).
pub fn notes(
    pattern: &[bool],
    pitch: u8,
    step: f64,
    cycles: usize,
    velocity: f32,
    accent: f32,
    gate: f64,
) -> Vec<NoteSpec> {
    let n = pattern.len();
    let first = pattern.iter().position(|&h| h);
    let mut out = Vec::new();
    for c in 0..cycles {
        for (i, &hit) in pattern.iter().enumerate() {
            if !hit {
                continue;
            }
            let v = if Some(i) == first {
                velocity + accent
            } else {
                velocity
            };
            out.push(NoteSpec {
                pitch,
                start: (c * n + i) as f64 * step,
                length: step * gate.clamp(0.05, 1.0),
                velocity: v.clamp(0.05, 1.0),
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_classic_patterns() {
        assert_eq!(grid(&pattern(3, 8, 0)), "x..x..x.");
        assert_eq!(grid(&pattern(4, 16, 0)), "x...x...x...x...");
        assert_eq!(grid(&pattern(4, 16, 2)), "..x...x...x...x.");
        let (k, s, r) = named("cinquillo").unwrap();
        assert_eq!(grid(&pattern(k, s, r)), "x.xx.xx.");
        assert_eq!(grid(&pattern(2, 5, 0)), "x..x.");
    }

    #[test]
    fn pulses_are_counted_and_spread_evenly() {
        for steps in 1..=32 {
            for k in 0..=steps + 2 {
                let p = pattern(k, steps, 0);
                assert_eq!(p.iter().filter(|&&h| h).count(), k.min(steps));
                // Maximally even: gaps between hits differ by at most one step.
                let hits: Vec<usize> = (0..steps).filter(|&i| p[i]).collect();
                if hits.len() > 1 {
                    let gaps: Vec<usize> = hits
                        .iter()
                        .zip(hits.iter().cycle().skip(1))
                        .map(|(a, b)| (b + steps - a - 1) % steps + 1)
                        .collect();
                    let (lo, hi) = (gaps.iter().min().unwrap(), gaps.iter().max().unwrap());
                    assert!(hi - lo <= 1, "E({k},{steps}) gaps {gaps:?}");
                }
            }
        }
        assert!(pattern(3, 0, 0).is_empty());
    }

    #[test]
    fn rotation_wraps_both_ways() {
        assert_eq!(pattern(3, 8, 8), pattern(3, 8, 0));
        assert_eq!(pattern(3, 8, -1), pattern(3, 8, 7));
    }

    #[test]
    fn notes_repeat_and_accent_the_first_hit() {
        let n = notes(&pattern(3, 8, 1), 36, 0.25, 2, 0.7, 0.2, 0.5);
        assert_eq!(n.len(), 6);
        assert_eq!(n[0].start, 0.25);
        assert_eq!(n[3].start, 2.25);
        assert!((n[0].velocity - 0.9).abs() < 1e-6 && (n[1].velocity - 0.7).abs() < 1e-6);
        assert!((n[0].length - 0.125).abs() < 1e-9);
    }
}
