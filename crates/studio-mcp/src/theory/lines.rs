//! Parts from a progression: comped chords in a rhythm, bass lines in a style, arpeggios.
//! Note starts are relative to the clip.

use super::chord::{voice, Chord, Voicing};
use super::progression::ProgChord;
use super::rhythm::Rng;
use super::scale::Key;
use crate::notation;
use studio_core::{Beats, NoteSpec};

/// A chord placed in time.
#[derive(Debug, Clone)]
pub struct Span {
    pub start: Beats,
    pub length: Beats,
    pub chord: Chord,
}

/// Lays chords end to end, each `beats_per_chord` long unless the token gave its own length.
pub fn layout(prog: &[ProgChord], beats_per_chord: Beats) -> Vec<Span> {
    let mut t = 0.0;
    prog.iter()
        .map(|c| {
            let length = c.length.unwrap_or(beats_per_chord);
            let s = Span {
                start: t,
                length,
                chord: c.chord.clone(),
            };
            t += length;
            s
        })
        .collect()
}

/// Hits inside one span: (offset, length, velocity).
type Hits = Vec<(Beats, Beats, f32)>;

pub const CHORD_RHYTHMS: &[(&str, &str)] = &[
    ("sustain", "one held chord per span"),
    ("half", "half notes"),
    ("quarters", "quarter notes"),
    ("eighths", "eighth notes"),
    (
        "offbeats",
        "eighth-note offbeats (house stabs, reggae skank)",
    ),
    ("stabs", "short hits on each beat"),
    ("charleston", "dotted quarter then eighth"),
    ("syncopated", "16th syncopation x..x..x...x.x..."),
];

/// Hits of a named rhythm or a grid string ("x..x..x.", 16th steps) over a span.
pub fn rhythm_hits(rhythm: &str, span: Beats, step: Beats) -> Result<Hits, String> {
    let r = rhythm.trim();
    let every = |period: f64, offset: f64, len: f64, vel: f32| -> Hits {
        let mut v = Vec::new();
        let mut t = offset;
        while t < span - 1e-9 {
            v.push((t, len.min(span - t), vel));
            t += period;
        }
        v
    };
    let grid = match r.to_ascii_lowercase().as_str() {
        "sustain" | "hold" | "whole" | "pad" => return Ok(vec![(0.0, span, 0.75)]),
        "half" | "halves" => return Ok(every(2.0, 0.0, 1.9, 0.75)),
        "quarters" | "quarter" => return Ok(every(1.0, 0.0, 0.9, 0.75)),
        "eighths" | "eighth" | "8ths" => return Ok(every(0.5, 0.0, 0.45, 0.7)),
        "offbeats" | "offbeat" | "skank" => return Ok(every(1.0, 0.5, 0.4, 0.75)),
        "stabs" | "stab" => return Ok(every(1.0, 0.0, 0.25, 0.85)),
        "charleston" => "x.....x.........".to_string(),
        "syncopated" | "funk" => "x..x..x...x.x...".to_string(),
        _ => r.to_string(),
    };
    // A grid: each hit lasts until the next one (at most the pattern's end).
    let parsed = notation::parse_grid(&grid, 60, step).map_err(|e| {
        format!(
            "{e}; or use a rhythm: {}",
            CHORD_RHYTHMS
                .iter()
                .map(|r| r.0)
                .collect::<Vec<_>>()
                .join(", ")
        )
    })?;
    if parsed.end <= 0.0 {
        return Err("the rhythm has no steps".into());
    }
    let mut hits = Vec::new();
    let mut base = 0.0;
    while base < span - 1e-9 {
        for (i, n) in parsed.notes.iter().enumerate() {
            let t = base + n.start;
            if t >= span - 1e-9 {
                break;
            }
            let next = parsed.notes.get(i + 1).map_or(parsed.end, |m| m.start);
            let len = ((next - n.start) * 0.95).max(step * 0.5).min(span - t);
            hits.push((t, len, n.velocity.min(0.95)));
        }
        base += parsed.end;
    }
    Ok(hits)
}

/// Chords in a rhythm, voiced near `octave` and voice-led from one to the next.
pub fn comp(
    spans: &[Span],
    octave: i32,
    voicing: Voicing,
    voice_lead: bool,
    rhythm: &str,
    step: Beats,
) -> Result<Vec<NoteSpec>, String> {
    let mut out = Vec::new();
    let mut prev: Option<Vec<i32>> = None;
    for s in spans {
        let pitches = voice(
            &s.chord,
            octave,
            voicing,
            if voice_lead { prev.as_deref() } else { None },
        );
        for (off, len, vel) in rhythm_hits(rhythm, s.length, step)? {
            for p in &pitches {
                out.push(NoteSpec {
                    pitch: *p as u8,
                    start: s.start + off,
                    length: len,
                    velocity: vel,
                });
            }
        }
        prev = Some(pitches);
    }
    Ok(out)
}

pub const BASS_STYLES: &[(&str, &str)] = &[
    ("root", "the root held for the chord"),
    ("pulse", "8th-note roots (rock, synthwave)"),
    ("offbeat", "8th-note offbeat roots (house, trance)"),
    (
        "octave",
        "8ths alternating root and octave (disco, synthwave)",
    ),
    ("root_fifth", "quarters alternating root and fifth"),
    (
        "walking",
        "quarter-note walk through chord tones with a chromatic approach",
    ),
    ("arp", "8ths root, fifth, octave, fifth"),
    ("funk", "syncopated 16ths with octave pops"),
    ("808", "long roots with a pickup (trap, hip hop)"),
];

/// A bass line in a style, the roots in `octave` (2 = C2..B2).
pub fn bass(spans: &[Span], key: &Key, style: &str, octave: i32) -> Result<Vec<NoteSpec>, String> {
    let mut out = Vec::new();
    let mut add = |pitch: i32, start: Beats, length: Beats, velocity: f32| {
        if (0..=127).contains(&pitch) && length > 0.0 {
            out.push(NoteSpec {
                pitch: pitch as u8,
                start,
                length,
                velocity,
            });
        }
    };
    let style = style.trim().to_ascii_lowercase();
    for (i, s) in spans.iter().enumerate() {
        let root_pc = s.chord.bass.unwrap_or(s.chord.root) as i32;
        let r = (octave + 1) * 12 + root_pc;
        let third = r + s.chord.intervals.get(1).copied().unwrap_or(4) as i32;
        let fifth = r + s
            .chord
            .intervals
            .iter()
            .find(|i| **i == 6 || **i == 7 || **i == 8)
            .copied()
            .unwrap_or(7) as i32;
        let next_root = spans
            .get(i + 1)
            .map(|n| (octave + 1) * 12 + n.chord.bass.unwrap_or(n.chord.root) as i32);
        let (t0, len) = (s.start, s.length);
        let steps = |period: f64| {
            (0..((len / period).round().max(1.0) as usize)).map(move |k| k as f64 * period)
        };
        match style.as_str() {
            "root" | "sustain" | "hold" => add(r, t0, len * 0.98, 0.8),
            "pulse" | "eighths" | "8ths" => {
                for t in steps(0.5) {
                    add(r, t0 + t, 0.45, if t.fract() == 0.0 { 0.85 } else { 0.7 });
                }
            }
            "offbeat" | "offbeats" => {
                for t in steps(1.0) {
                    add(r, t0 + t + 0.5, 0.4, 0.85);
                }
            }
            "octave" | "octaves" => {
                for (k, t) in steps(0.5).enumerate() {
                    add(if k % 2 == 0 { r } else { r + 12 }, t0 + t, 0.45, 0.8);
                }
            }
            "root_fifth" | "country" => {
                for (k, t) in steps(1.0).enumerate() {
                    add(if k % 2 == 0 { r } else { fifth - 12 }, t0 + t, 0.9, 0.8);
                }
            }
            "arp" | "arpeggio" => {
                let pat = [r, fifth, r + 12, fifth];
                for (k, t) in steps(0.5).enumerate() {
                    add(pat[k % 4], t0 + t, 0.45, 0.8);
                }
            }
            "walking" | "walk" => {
                let beats: Vec<f64> = steps(1.0).collect();
                let tones = [r, third, fifth, key.snap(fifth + 2)];
                for (k, t) in beats.iter().enumerate() {
                    let last = k + 1 == beats.len() && beats.len() > 1;
                    let p = match (last, next_root) {
                        (true, Some(n)) => {
                            // Approach the next root from a semitone below or above.
                            let n = n + 12 * ((r - n) as f64 / 12.0).round() as i32;
                            if n > r {
                                n - 1
                            } else {
                                n + 1
                            }
                        }
                        _ => tones[k % tones.len()],
                    };
                    add(p, t0 + t, 0.9, if k == 0 { 0.85 } else { 0.72 });
                }
            }
            "funk" | "syncopated" => {
                let grid = "x..x..x...x.x..x";
                for bar in 0..((len / 4.0).ceil().max(1.0) as usize) {
                    for (k, c) in grid.chars().enumerate() {
                        let t = bar as f64 * 4.0 + k as f64 * 0.25;
                        if c == 'x' && t < len - 1e-9 {
                            let p = if k == 6 || k == 12 { r + 12 } else { r };
                            add(p, t0 + t, 0.22, if k == 0 { 0.9 } else { 0.75 });
                        }
                    }
                }
            }
            "808" | "trap" => {
                let main = (len * 0.75).max(0.5).min(len);
                add(r, t0, main * 0.95, 0.9);
                if len - main >= 0.25 {
                    add(
                        r,
                        t0 + main + 0.25 * ((len - main) / 0.5).floor().min(1.0),
                        0.25,
                        0.75,
                    );
                }
            }
            _ => {
                return Err(format!(
                    "bass style {style:?}; styles: {}",
                    BASS_STYLES
                        .iter()
                        .map(|s| s.0)
                        .collect::<Vec<_>>()
                        .join(", ")
                ))
            }
        }
    }
    Ok(out)
}

pub const ARP_MODES: &[&str] = &[
    "up", "down", "updown", "downup", "random", "played", "converge",
];

/// Arpeggiates each span's chord at `rate` beats per note across `octaves` octaves; notes last
/// `gate` of a step.
pub fn arpeggiate(
    spans: &[Span],
    octave: i32,
    mode: &str,
    rate: Beats,
    octaves: u32,
    gate: f64,
    seed: u64,
) -> Result<Vec<NoteSpec>, String> {
    let mode = mode.trim().to_ascii_lowercase();
    if !ARP_MODES.contains(&mode.as_str()) {
        return Err(format!(
            "arp mode {mode:?}; modes: {}",
            ARP_MODES.join(", ")
        ));
    }
    let mut rng = Rng::new(seed);
    let mut out = Vec::new();
    let mut prev: Option<Vec<i32>> = None;
    for s in spans {
        let base = voice(&s.chord, octave, Voicing::Close, prev.as_deref());
        prev = Some(base.clone());
        let mut tones: Vec<i32> = (0..octaves.max(1) as i32)
            .flat_map(|o| base.iter().map(move |p| p + 12 * o))
            .filter(|p| (0..=127).contains(p))
            .collect();
        if mode != "played" {
            tones.sort();
            tones.dedup();
        }
        let seq: Vec<i32> = match mode.as_str() {
            "down" => tones.iter().rev().copied().collect(),
            "updown" => {
                let mut v = tones.clone();
                v.extend(
                    tones
                        .iter()
                        .rev()
                        .skip(1)
                        .take(tones.len().saturating_sub(2)),
                );
                v
            }
            "downup" => {
                let mut v: Vec<i32> = tones.iter().rev().copied().collect();
                v.extend(tones.iter().skip(1).take(tones.len().saturating_sub(2)));
                v
            }
            "converge" => {
                let (mut lo, mut hi) = (0usize, tones.len());
                let mut v = Vec::new();
                while lo < hi {
                    v.push(tones[lo]);
                    lo += 1;
                    if lo < hi {
                        hi -= 1;
                        v.push(tones[hi]);
                    }
                }
                v
            }
            _ => tones.clone(),
        };
        if seq.is_empty() {
            continue;
        }
        let count = (s.length / rate - 1e-9).ceil().max(0.0) as usize;
        for k in 0..count {
            let p = if mode == "random" {
                seq[(rng.next_u64() % seq.len() as u64) as usize]
            } else {
                seq[k % seq.len()]
            };
            let start = s.start + k as f64 * rate;
            out.push(NoteSpec {
                pitch: p as u8,
                start,
                length: (rate * gate).min(s.start + s.length - start).max(0.01),
                velocity: if k % 4 == 0 { 0.85 } else { 0.72 },
            });
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theory::progression::parse_progression;
    use crate::theory::scale::parse_key;

    fn spans(key: &str, prog: &str, beats: f64) -> (Key, Vec<Span>) {
        let k = parse_key(key).unwrap();
        let p = parse_progression(&k, prog, 4.0).unwrap();
        (k, layout(&p, beats))
    }

    #[test]
    fn comp_bass_and_arp() {
        let (k, s) = spans("C", "I IV V I", 4.0);
        let c = comp(&s, 4, Voicing::Close, true, "sustain", 0.25).unwrap();
        assert_eq!(c.len(), 12);
        assert_eq!(c[0].pitch, 60);
        let stabs = comp(&s, 4, Voicing::Close, false, "x...x...", 0.25).unwrap();
        assert_eq!(stabs.len(), 4 * 2 * 3 * 2);
        let b = bass(&s, &k, "pulse", 2).unwrap();
        assert_eq!(b.len(), 32);
        assert_eq!(b[0].pitch, 36);
        assert_eq!(b[8].pitch, 41, "F2 under IV");
        let w = bass(&s, &k, "walking", 2).unwrap();
        assert_eq!(w[3].pitch, 40, "approach F from E");
        assert!(bass(&s, &k, "polka", 2).is_err());
        let a = arpeggiate(&s, 4, "updown", 0.25, 2, 0.8, 1).unwrap();
        assert_eq!(a.len(), 64);
        assert_eq!(a[0].pitch, 60);
        assert_eq!(a[5].pitch, 79);
        for style in BASS_STYLES {
            assert!(!bass(&s, &k, style.0, 2).unwrap().is_empty(), "{}", style.0);
        }
        for (r, _) in CHORD_RHYTHMS {
            assert!(!comp(&s, 4, Voicing::Open, true, r, 0.25)
                .unwrap()
                .is_empty());
        }
    }
}
