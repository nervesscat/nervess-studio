//! Melody generation: a line in a scale and range that follows a contour, steps more than it
//! leaps, lands on chord tones on strong beats, repeats its opening rhythm as a motif and ends
//! at rest on the tonic (or the last chord's root).

use crate::rng::Rng;
use crate::Scale;
use studio_core::NoteSpec;

/// The overall shape of the line over its length.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Contour {
    /// Up to a peak in the middle and back down.
    Arch,
    /// Down to a low point in the middle and back up.
    Valley,
    Rise,
    Fall,
    /// Two rises and falls.
    Wave,
    /// Around the middle of the range.
    Flat,
    /// A slow random drift.
    Random,
}

pub const CONTOURS: &[&str] = &["arch", "valley", "rise", "fall", "wave", "flat", "random"];

impl Contour {
    pub fn parse(s: &str) -> Result<Contour, String> {
        Ok(match s.trim().to_ascii_lowercase().as_str() {
            "arch" => Contour::Arch,
            "valley" | "bowl" => Contour::Valley,
            "rise" | "up" | "ascending" => Contour::Rise,
            "fall" | "down" | "descending" => Contour::Fall,
            "wave" => Contour::Wave,
            "flat" | "level" => Contour::Flat,
            "random" => Contour::Random,
            other => {
                return Err(format!(
                    "unknown contour `{other}`: one of {}",
                    CONTOURS.join(", ")
                ))
            }
        })
    }

    /// The target height, 0 (bottom of the range) .. 1 (top), at `t` in 0..1.
    fn at(self, t: f64, drift: &[f64]) -> f64 {
        use std::f64::consts::PI;
        match self {
            Contour::Arch => 0.2 + 0.7 * (PI * t).sin(),
            Contour::Valley => 0.8 - 0.7 * (PI * t).sin(),
            Contour::Rise => 0.15 + 0.75 * t,
            Contour::Fall => 0.9 - 0.75 * t,
            Contour::Wave => 0.5 + 0.35 * (2.0 * PI * 2.0 * t - PI / 2.0).sin() * -1.0,
            Contour::Flat => 0.5,
            Contour::Random => {
                let x = t * (drift.len() - 1) as f64;
                let i = (x.floor() as usize).min(drift.len() - 2);
                let f = x - i as f64;
                drift[i] * (1.0 - f) + drift[i + 1] * f
            }
        }
    }
}

/// Chord tones in force from `start` (beats) until the next span.
#[derive(Clone, Debug, PartialEq)]
pub struct ChordSpan {
    pub start: f64,
    /// Pitch classes, root first.
    pub pitch_classes: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct Params {
    pub scale: Scale,
    /// Lowest and highest MIDI pitch.
    pub low: u8,
    pub high: u8,
    /// Length in beats.
    pub length: f64,
    pub beats_per_bar: f64,
    pub contour: Contour,
    /// 0 (sparse, long notes) .. 1 (busy, every grid step).
    pub density: f64,
    /// Rhythm grid in beats (0.25 = sixteenths).
    pub grid: f64,
    /// Largest interval between neighbours, in scale steps.
    pub max_leap: i32,
    pub chords: Vec<ChordSpan>,
    pub seed: u64,
}

impl Params {
    pub fn new(scale: Scale, length: f64) -> Params {
        Params {
            scale,
            low: 60,
            high: 79,
            length,
            beats_per_bar: 4.0,
            contour: Contour::Arch,
            density: 0.5,
            grid: 0.5,
            max_leap: 4,
            chords: Vec::new(),
            seed: 1,
        }
    }
}

/// How strong a grid position is: 1 on the bar, less on beats, offbeats, and the rest.
fn strength(t: f64, bpb: f64) -> f64 {
    let near = |x: f64, m: f64| ((x / m).round() * m - x).abs() < 1e-6;
    if near(t, bpb) {
        1.0
    } else if near(t, 2.0) && bpb % 2.0 == 0.0 {
        0.8
    } else if near(t, 1.0) {
        0.65
    } else if near(t, 0.5) {
        0.4
    } else {
        0.25
    }
}

/// Onsets in one bar of `steps` grid steps.
fn bar_rhythm(rng: &mut Rng, steps: usize, grid: f64, bpb: f64, density: f64) -> Vec<bool> {
    let mut on: Vec<bool> = (0..steps)
        .map(|i| {
            let p = (density * 1.4 * strength(i as f64 * grid, bpb) + density * 0.3).min(0.97);
            rng.unit() < p
        })
        .collect();
    if !on.iter().any(|&x| x) {
        on[0] = true;
    }
    on
}

fn chord_at(chords: &[ChordSpan], t: f64) -> Option<&ChordSpan> {
    chords.iter().rev().find(|c| c.start <= t + 1e-9)
}

/// Generates the melody. Pitches stay in the scale and in `low..=high`; notes do not overlap
/// and end by `length`. Same params and seed, same melody.
pub fn generate(p: &Params) -> Result<Vec<NoteSpec>, String> {
    if p.scale.is_empty() {
        return Err("the scale has no notes".into());
    }
    if !(p.length > 0.0 && p.grid > 0.0 && p.beats_per_bar > 0.0) {
        return Err("length, grid and bar length must be positive".into());
    }
    let pool = p.scale.pitches_in(p.low as i32, p.high as i32);
    if pool.len() < 2 {
        return Err(format!(
            "the range {}..{} holds fewer than two scale notes",
            p.low, p.high
        ));
    }
    let mut rng = Rng::new(p.seed);
    let drift: Vec<f64> = (0..6).map(|_| 0.15 + 0.7 * rng.unit()).collect();

    // Rhythm: bar by bar; even bars repeat the first bar's rhythm (a motif), odd bars vary.
    let steps = (p.beats_per_bar / p.grid).round().max(1.0) as usize;
    let bars = (p.length / p.beats_per_bar).ceil() as usize;
    let motif = bar_rhythm(&mut rng, steps, p.grid, p.beats_per_bar, p.density);
    let mut onsets = Vec::new();
    for b in 0..bars {
        let r = if b % 2 == 0 {
            motif.clone()
        } else {
            bar_rhythm(&mut rng, steps, p.grid, p.beats_per_bar, p.density)
        };
        for (i, &hit) in r.iter().enumerate() {
            let t = b as f64 * p.beats_per_bar + i as f64 * p.grid;
            if hit && t < p.length - 1e-9 {
                onsets.push(t);
            }
        }
    }

    // Pitches: weighted toward the contour, small steps and (on strong beats) chord tones.
    let span = (pool.len() - 1) as f64;
    let mut out: Vec<NoteSpec> = Vec::with_capacity(onsets.len());
    let mut prev: Option<usize> = None;
    for (k, &t) in onsets.iter().enumerate() {
        let last = k + 1 == onsets.len();
        let target = p.contour.at(t / p.length, &drift).clamp(0.0, 1.0) * span;
        let st = strength(t, p.beats_per_bar);
        let chord = chord_at(&p.chords, t);
        let is_chord_tone = |pitch: i32| {
            chord.is_some_and(|c| c.pitch_classes.contains(&(pitch.rem_euclid(12) as u8)))
        };
        let ending = |pitch: i32| {
            let pc = pitch.rem_euclid(12) as u8;
            match chord.and_then(|c| c.pitch_classes.first()) {
                Some(&root) => pc == root,
                None => pc == p.scale.tonic,
            }
        };
        let weights: Vec<f64> = pool
            .iter()
            .enumerate()
            .map(|(i, &pitch)| {
                let d = (i as f64 - target) / 2.0;
                let mut w = (-d * d).exp() + 0.02;
                if let Some(q) = prev {
                    let leap = (i as i32 - q as i32).abs();
                    if leap > p.max_leap {
                        return 0.0;
                    }
                    w *= match leap {
                        0 => 0.35,
                        1 => 1.6,
                        2 => 1.0,
                        3 => 0.5,
                        _ => 0.25,
                    };
                }
                if st >= 0.65 && is_chord_tone(pitch) {
                    w *= 3.0;
                }
                if last {
                    w *= if ending(pitch) { 50.0 } else { 0.1 };
                }
                w
            })
            .collect();
        let i = rng.weighted(&weights);
        prev = Some(i);
        let next = onsets.get(k + 1).copied().unwrap_or(p.length);
        let room = next - t;
        let length = if last {
            room
        } else if room > p.grid * 1.5 {
            room * 0.9
        } else {
            room * 0.85
        };
        let v = 0.62 + 0.22 * st + (rng.unit() - 0.5) * 0.06;
        out.push(NoteSpec {
            pitch: pool[i] as u8,
            start: t,
            length,
            velocity: v.clamp(0.05, 1.0) as f32,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c_major(len: f64) -> Params {
        Params::new(Scale::major(0), len)
    }

    #[test]
    fn stays_in_scale_range_and_time() {
        for seed in 0..40 {
            let mut p = c_major(16.0);
            p.seed = seed;
            p.density = (seed % 5) as f64 / 4.0;
            p.grid = if seed % 2 == 0 { 0.25 } else { 0.5 };
            let m = generate(&p).unwrap();
            assert!(!m.is_empty());
            for (a, b) in m.iter().zip(m.iter().skip(1)) {
                assert!(a.start + a.length <= b.start + 1e-9, "no overlap");
                let (ia, _) = p.scale.index_of(a.pitch as i32);
                let (ib, _) = p.scale.index_of(b.pitch as i32);
                assert!((ia - ib).abs() <= p.max_leap);
            }
            for n in &m {
                assert!(p.scale.contains(n.pitch as i32));
                assert!((60..=79).contains(&n.pitch));
                assert!(n.start + n.length <= 16.0 + 1e-9);
                assert!(n.velocity > 0.0 && n.velocity <= 1.0);
            }
        }
    }

    #[test]
    fn ends_on_the_tonic_and_repeats_from_its_seed() {
        let p = c_major(8.0);
        let m = generate(&p).unwrap();
        assert_eq!(m.last().unwrap().pitch % 12, 0);
        assert_eq!(m, generate(&p).unwrap());
        let mut q = p.clone();
        q.seed = 99;
        assert_ne!(m, generate(&q).unwrap());
    }

    #[test]
    fn contour_shapes_the_line() {
        let avg = |c: Contour, from: f64, to: f64| {
            let mut s = 0.0;
            let mut n = 0.0;
            for seed in 0..20 {
                let mut p = c_major(16.0);
                p.contour = c;
                p.seed = seed;
                for x in generate(&p).unwrap() {
                    if x.start >= from && x.start < to {
                        s += x.pitch as f64;
                        n += 1.0;
                    }
                }
            }
            s / n
        };
        assert!(avg(Contour::Rise, 12.0, 15.0) > avg(Contour::Rise, 0.0, 3.0) + 3.0);
        assert!(avg(Contour::Fall, 12.0, 15.0) < avg(Contour::Fall, 0.0, 3.0) - 3.0);
        assert!(avg(Contour::Arch, 6.0, 10.0) > avg(Contour::Arch, 0.0, 2.0) + 2.0);
    }

    #[test]
    fn strong_beats_favour_chord_tones() {
        let mut hits = 0;
        let mut total = 0;
        for seed in 0..20 {
            let mut p = c_major(8.0);
            p.seed = seed;
            p.chords = vec![
                ChordSpan {
                    start: 0.0,
                    pitch_classes: vec![9, 0, 4],
                }, // Am
                ChordSpan {
                    start: 4.0,
                    pitch_classes: vec![5, 9, 0],
                }, // F
            ];
            let m = generate(&p).unwrap();
            assert_eq!(
                m.last().unwrap().pitch % 12,
                5,
                "ends on the last chord's root"
            );
            for n in m.iter().filter(|n| n.start.fract() == 0.0) {
                let chord = if n.start < 4.0 { [9, 0, 4] } else { [5, 9, 0] };
                total += 1;
                if chord.contains(&(n.pitch % 12)) {
                    hits += 1;
                }
            }
        }
        // Three of seven scale notes are chord tones; weighted, most on-beat notes are.
        assert!(hits * 10 > total * 6, "{hits}/{total}");
    }

    #[test]
    fn rejects_an_empty_range() {
        let mut p = c_major(4.0);
        p.low = 61;
        p.high = 61;
        assert!(generate(&p).is_err());
        assert!(Contour::parse("zigzag").is_err());
    }
}
