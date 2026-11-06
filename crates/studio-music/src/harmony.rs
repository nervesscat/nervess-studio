//! Harmony from notes: which chord a set of notes spells, chord by chord through a clip, and
//! diatonic harmony lines (a third or sixth above or below, kept in the scale).

use crate::Scale;
use studio_core::NoteSpec;

/// Chord qualities recognition chooses from: (suffix, pitch classes above the root).
pub const TEMPLATES: &[(&str, &[u8])] = &[
    ("", &[0, 4, 7]),
    ("m", &[0, 3, 7]),
    ("dim", &[0, 3, 6]),
    ("aug", &[0, 4, 8]),
    ("sus2", &[0, 2, 7]),
    ("sus4", &[0, 5, 7]),
    ("5", &[0, 7]),
    ("6", &[0, 4, 7, 9]),
    ("m6", &[0, 3, 7, 9]),
    ("7", &[0, 4, 7, 10]),
    ("maj7", &[0, 4, 7, 11]),
    ("m7", &[0, 3, 7, 10]),
    ("mmaj7", &[0, 3, 7, 11]),
    ("m7b5", &[0, 3, 6, 10]),
    ("dim7", &[0, 3, 6, 9]),
    ("7sus4", &[0, 5, 7, 10]),
    ("add9", &[0, 2, 4, 7]),
    ("madd9", &[0, 2, 3, 7]),
    ("9", &[0, 2, 4, 7, 10]),
    ("maj9", &[0, 2, 4, 7, 11]),
    ("m9", &[0, 2, 3, 7, 10]),
];

/// A recognised chord: root pitch class, quality suffix, the bass pitch class when it is not
/// the root (a slash chord), and how well the notes fit (1 = exactly these notes).
#[derive(Clone, Debug, PartialEq)]
pub struct ChordGuess {
    pub root: u8,
    pub suffix: &'static str,
    pub bass: Option<u8>,
    pub fit: f64,
}

/// Ranks chords for a weighted pitch-class histogram (`weights[pc]`, e.g. seconds sounding)
/// with `bass` the lowest pitch class. Best first; empty when no note sounds.
pub fn rank(weights: &[f64; 12], bass: Option<u8>) -> Vec<ChordGuess> {
    let max = weights.iter().cloned().fold(0.0, f64::max);
    if max <= 0.0 {
        return Vec::new();
    }
    let w: Vec<f64> = weights.iter().map(|x| x / max).collect();
    let present = w.iter().filter(|&&x| x > 0.05).count();
    let total: f64 = w.iter().sum();
    let mut out = Vec::new();
    for root in 0..12u8 {
        for &(suffix, iv) in TEMPLATES {
            let pcs: Vec<usize> = iv.iter().map(|i| ((root + i) % 12) as usize).collect();
            let matched: f64 = pcs.iter().map(|&pc| w[pc]).sum();
            let extra = total - matched;
            // Missing tones: the root and the third (or what stands in for it) count most, a
            // missing fifth hardly.
            let missing: f64 = iv
                .iter()
                .zip(&pcs)
                .filter(|(_, &pc)| w[pc] <= 0.05)
                .map(|(&i, _)| if i == 7 { 0.25 } else { 1.0 })
                .sum();
            if w[root as usize] <= 0.05 && present > 1 {
                continue; // a rootless reading is a different chord's job
            }
            let mut score = matched - 1.2 * extra - 0.9 * missing - 0.04 * iv.len() as f64;
            if bass == Some(root) {
                score += 0.35;
            }
            if present == 1 && suffix != "" {
                continue;
            }
            let fit = (matched / (total + missing).max(1e-9)).clamp(0.0, 1.0);
            out.push((
                score,
                ChordGuess {
                    root,
                    suffix,
                    bass: bass.filter(|&b| b != root),
                    fit,
                },
            ));
        }
    }
    out.sort_by(|a, b| b.0.total_cmp(&a.0));
    out.into_iter().map(|(_, g)| g).collect()
}

/// The best chord for a set of MIDI pitches (equal weight; the lowest is the bass).
pub fn identify(pitches: &[u8]) -> Option<ChordGuess> {
    let mut w = [0.0; 12];
    for p in pitches {
        w[(p % 12) as usize] = 1.0;
    }
    rank(&w, pitches.iter().min().map(|p| p % 12))
        .into_iter()
        .next()
}

/// A chord over a span of a clip.
#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub start: f64,
    pub length: f64,
    pub chord: Option<ChordGuess>,
}

/// The chord of each `per`-beat span from 0 to `length`, from the notes sounding in it
/// (weighted by how long they sound there). Neighbouring spans with the same chord merge.
pub fn segments(notes: &[NoteSpec], per: f64, length: f64) -> Vec<Segment> {
    let mut out: Vec<Segment> = Vec::new();
    if per <= 0.0 {
        return out;
    }
    let n = (length / per).ceil().max(0.0) as usize;
    for i in 0..n {
        let (a, b) = (i as f64 * per, ((i + 1) as f64 * per).min(length));
        let mut w = [0.0; 12];
        let mut bass: Option<u8> = None;
        for x in notes {
            let o = (x.start + x.length).min(b) - x.start.max(a);
            if o > 1e-9 {
                w[(x.pitch % 12) as usize] += o;
                bass = Some(bass.map_or(x.pitch, |p| p.min(x.pitch)));
            }
        }
        let chord = rank(&w, bass.map(|p| p % 12)).into_iter().next();
        match out.last_mut() {
            Some(last) if last.chord == chord => last.length += b - a,
            _ => out.push(Segment {
                start: a,
                length: b - a,
                chord,
            }),
        }
    }
    out
}

/// A harmony line `steps` scale steps from each note (2 = a third above, -2 a third below,
/// 5 a sixth above, -5 a sixth below, 7 an octave). A note off the scale moves by the same
/// steps from the degree below it, keeping its offset. Pitches outside 0..127 are dropped.
pub fn harmony_line(notes: &[NoteSpec], scale: &Scale, steps: i32) -> Vec<NoteSpec> {
    if scale.is_empty() {
        return Vec::new();
    }
    notes
        .iter()
        .filter_map(|n| {
            let (i, off) = scale.index_of(n.pitch as i32);
            let p = scale.pitch(i + steps) + off;
            u8::try_from(p)
                .ok()
                .filter(|&p| p <= 127)
                .map(|pitch| NoteSpec {
                    pitch,
                    velocity: (n.velocity * 0.85).max(0.05),
                    ..n.clone()
                })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(g: &ChordGuess) -> String {
        const N: [&str; 12] = [
            "C", "C#", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B",
        ];
        let mut s = format!("{}{}", N[g.root as usize], g.suffix);
        if let Some(b) = g.bass {
            s += &format!("/{}", N[b as usize]);
        }
        s
    }

    fn id(p: &[u8]) -> String {
        name(&identify(p).unwrap())
    }

    #[test]
    fn names_common_chords() {
        assert_eq!(id(&[60, 64, 67]), "C");
        assert_eq!(id(&[57, 60, 64]), "Am");
        assert_eq!(id(&[64, 67, 72]), "C/E");
        assert_eq!(id(&[55, 59, 62, 65]), "G7");
        assert_eq!(id(&[62, 65, 69, 72]), "Dm7");
        assert_eq!(id(&[60, 64, 67, 71]), "Cmaj7");
        assert_eq!(id(&[59, 62, 65, 69]), "Bm7b5");
        assert_eq!(id(&[60, 65, 67]), "Csus4");
        assert_eq!(id(&[60, 67]), "C5");
        assert_eq!(id(&[60, 64]), "C", "a missing fifth is still the chord");
        assert_eq!(id(&[62, 66, 69, 72, 76]), "D9");
        assert!(identify(&[]).is_none());
        assert_eq!(identify(&[60, 64, 67]).unwrap().fit, 1.0);
    }

    #[test]
    fn segments_follow_a_progression() {
        let mut notes = Vec::new();
        for (bar, chord) in [[57u8, 60, 64], [53, 57, 60], [53, 57, 60], [55, 59, 62]]
            .iter()
            .enumerate()
        {
            for &p in chord {
                notes.push(NoteSpec {
                    pitch: p,
                    start: bar as f64 * 4.0,
                    length: 4.0,
                    velocity: 0.8,
                });
            }
        }
        // A passing melody note does not change the chord.
        notes.push(NoteSpec {
            pitch: 74,
            start: 1.0,
            length: 0.25,
            velocity: 0.8,
        });
        let s = segments(&notes, 4.0, 16.0);
        let names: Vec<String> = s.iter().map(|x| name(x.chord.as_ref().unwrap())).collect();
        assert_eq!(names, ["Am", "F", "G"]);
        assert_eq!(s[1].start, 4.0);
        assert_eq!(s[1].length, 8.0, "the two F bars merge");
    }

    #[test]
    fn harmony_lines_stay_in_key() {
        let c = Scale::major(0);
        let mel: Vec<NoteSpec> = [60u8, 62, 64, 65, 67]
            .iter()
            .enumerate()
            .map(|(i, &pitch)| NoteSpec {
                pitch,
                start: i as f64,
                length: 1.0,
                velocity: 1.0,
            })
            .collect();
        let up: Vec<u8> = harmony_line(&mel, &c, 2).iter().map(|n| n.pitch).collect();
        assert_eq!(up, [64, 65, 67, 69, 71]);
        let down: Vec<u8> = harmony_line(&mel, &c, -5).iter().map(|n| n.pitch).collect();
        assert_eq!(down, [52, 53, 55, 57, 59]);
        let h = harmony_line(&mel, &c, 2);
        assert_eq!(h[3].start, 3.0);
        assert!(h[0].velocity < 1.0);
        let edge = [NoteSpec {
            pitch: 127,
            start: 0.0,
            length: 1.0,
            velocity: 0.5,
        }];
        assert!(harmony_line(&edge, &c, 7).is_empty());
    }
}
