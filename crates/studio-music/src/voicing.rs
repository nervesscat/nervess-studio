//! Re-voicing chords already written: notes that start together form a chord; each chord can
//! be inverted, dropped (drop 2, drop 3), closed, spread, or moved to the inversion nearest
//! the previous chord (voice leading). Rhythm, lengths and velocities stay.

use studio_core::NoteSpec;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Revoice {
    /// The lowest note up an octave.
    InvertUp,
    /// The highest note down an octave.
    InvertDown,
    /// The second note from the top down an octave.
    Drop2,
    /// The third note from the top down an octave.
    Drop3,
    /// All notes within an octave above the lowest.
    Close,
    /// Close, then every other note up an octave.
    Spread,
    /// Each chord to the inversion with the least total movement from the one before.
    VoiceLead,
}

pub const MODES: &[&str] = &[
    "invert_up",
    "invert_down",
    "drop2",
    "drop3",
    "close",
    "spread",
    "voice_lead",
];

impl Revoice {
    pub fn parse(s: &str) -> Result<Revoice, String> {
        Ok(
            match s
                .trim()
                .to_ascii_lowercase()
                .replace([' ', '-'], "_")
                .as_str()
            {
                "invert_up" | "invert" | "up" => Revoice::InvertUp,
                "invert_down" | "down" => Revoice::InvertDown,
                "drop2" | "drop_2" => Revoice::Drop2,
                "drop3" | "drop_3" => Revoice::Drop3,
                "close" => Revoice::Close,
                "spread" | "open" => Revoice::Spread,
                "voice_lead" | "voicelead" | "smooth" => Revoice::VoiceLead,
                o => {
                    return Err(format!(
                        "unknown voicing `{o}`: one of {}",
                        MODES.join(", ")
                    ))
                }
            },
        )
    }
}

/// Indices of `notes` grouped by start (within 1/64 beat), each group sorted low to high,
/// groups in time order.
pub fn chords(notes: &[NoteSpec]) -> Vec<Vec<usize>> {
    let mut idx: Vec<usize> = (0..notes.len()).collect();
    idx.sort_by(|&a, &b| {
        notes[a]
            .start
            .total_cmp(&notes[b].start)
            .then(notes[a].pitch.cmp(&notes[b].pitch))
    });
    let mut out: Vec<Vec<usize>> = Vec::new();
    for i in idx {
        match out.last_mut() {
            Some(g) if (notes[g[0]].start - notes[i].start).abs() < 1.0 / 64.0 => g.push(i),
            _ => out.push(vec![i]),
        }
    }
    out
}

fn close(p: &[i32]) -> Vec<i32> {
    let low = p[0];
    let mut v: Vec<i32> = p.iter().map(|&x| low + (x - low).rem_euclid(12)).collect();
    v.sort();
    v.dedup();
    v
}

fn revoice_one(p: &[i32], mode: Revoice) -> Vec<i32> {
    let mut v = p.to_vec();
    let n = v.len();
    match mode {
        Revoice::InvertUp => v[0] += 12,
        Revoice::InvertDown => v[n - 1] -= 12,
        Revoice::Drop2 if n >= 3 => v[n - 2] -= 12,
        Revoice::Drop3 if n >= 4 => v[n - 3] -= 12,
        Revoice::Close => v = close(&v),
        Revoice::Spread => {
            v = close(&v);
            for (k, x) in v.iter_mut().enumerate() {
                if k % 2 == 1 {
                    *x += 12;
                }
            }
        }
        _ => {}
    }
    v.sort();
    v
}

/// The voicing of chord `p` (any octave arrangement of its pitch classes, kept within two
/// octaves) nearest `prev`, by summed distance from each note to the nearest previous note.
fn nearest(p: &[i32], prev: &[i32]) -> Vec<i32> {
    let mut best = p.to_vec();
    let mut best_cost = i32::MAX;
    let base = close(p);
    let centre = prev.iter().sum::<i32>() / prev.len() as i32;
    for inv in 0..base.len() {
        let mut v = base.clone();
        for x in v.iter_mut().take(inv) {
            *x += 12;
        }
        v.sort();
        for shift in [-24, -12, 0, 12, 24] {
            let w: Vec<i32> = v.iter().map(|x| x + shift).collect();
            let cost: i32 = w
                .iter()
                .map(|x| prev.iter().map(|y| (x - y).abs()).min().unwrap_or(0))
                .sum::<i32>()
                + (w.iter().sum::<i32>() / w.len() as i32 - centre).abs();
            if cost < best_cost {
                best_cost = cost;
                best = w;
            }
        }
    }
    best
}

/// Re-voices every chord of the notes in place. Fails, changing nothing, if a pitch would
/// leave 0..127. Single notes are chords of one: inversions move them by octaves.
pub fn revoice(notes: &mut [NoteSpec], mode: Revoice) -> Result<(), String> {
    let groups = chords(notes);
    let mut new = vec![0i32; notes.len()];
    let mut prev: Option<Vec<i32>> = None;
    for g in &groups {
        let p: Vec<i32> = g.iter().map(|&i| notes[i].pitch as i32).collect();
        let v = match (mode, &prev) {
            (Revoice::VoiceLead, Some(pr)) if p.len() > 1 => nearest(&p, pr),
            (Revoice::VoiceLead, _) => p.clone(),
            _ => revoice_one(&p, mode),
        };
        // Close and spread may merge duplicate octaves; keep one pitch per note anyway.
        for (k, &i) in g.iter().enumerate() {
            new[i] = v[k.min(v.len() - 1)];
        }
        prev = Some(v);
    }
    if let Some(&bad) = new.iter().find(|&&p| !(0..=127).contains(&p)) {
        return Err(format!(
            "re-voicing puts a note at MIDI {bad}, outside 0..127"
        ));
    }
    for (n, p) in notes.iter_mut().zip(new) {
        n.pitch = p as u8;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chord_at(start: f64, ps: &[u8]) -> Vec<NoteSpec> {
        ps.iter()
            .map(|&pitch| NoteSpec {
                pitch,
                start,
                length: 4.0,
                velocity: 0.8,
            })
            .collect()
    }

    fn pitches_at(n: &[NoteSpec], start: f64) -> Vec<u8> {
        let mut v: Vec<u8> = n
            .iter()
            .filter(|x| x.start == start)
            .map(|x| x.pitch)
            .collect();
        v.sort();
        v
    }

    #[test]
    fn inversions_and_drops() {
        let cmaj7 = [60, 64, 67, 71];
        let run = |m: Revoice| {
            let mut n = chord_at(0.0, &cmaj7);
            revoice(&mut n, m).unwrap();
            pitches_at(&n, 0.0)
        };
        assert_eq!(run(Revoice::InvertUp), [64, 67, 71, 72]);
        assert_eq!(run(Revoice::InvertDown), [59, 60, 64, 67]);
        assert_eq!(run(Revoice::Drop2), [55, 60, 64, 71]);
        assert_eq!(run(Revoice::Drop3), [52, 60, 67, 71]);
        assert_eq!(run(Revoice::Spread), [60, 67, 76, 83]);
        let mut wide = chord_at(0.0, &[48, 64, 79]);
        revoice(&mut wide, Revoice::Close).unwrap();
        assert_eq!(pitches_at(&wide, 0.0), [48, 52, 55]);
        assert!(Revoice::parse("drop 2").is_ok() && Revoice::parse("cluster").is_err());
    }

    #[test]
    fn voice_leading_moves_little() {
        // C - F - G - C in root position jumps; voice-led it stays put.
        let mut n = Vec::new();
        for (i, c) in [[60u8, 64, 67], [65, 69, 72], [67, 71, 74], [60, 64, 67]]
            .iter()
            .enumerate()
        {
            n.extend(chord_at(i as f64 * 4.0, c));
        }
        revoice(&mut n, Revoice::VoiceLead).unwrap();
        assert_eq!(pitches_at(&n, 0.0), [60, 64, 67]);
        assert_eq!(pitches_at(&n, 4.0), [60, 65, 69], "F/C");
        assert_eq!(pitches_at(&n, 8.0), [59, 62, 67], "G/B");
        let moved: i32 = [0.0, 4.0, 8.0]
            .windows(2)
            .map(|w| {
                let (a, b) = (pitches_at(&n, w[0]), pitches_at(&n, w[1]));
                a.iter()
                    .zip(&b)
                    .map(|(x, y)| (*x as i32 - *y as i32).abs())
                    .sum::<i32>()
            })
            .sum();
        assert_eq!(moved, 9, "3 semitones C to F/C, 6 F/C to G/B");
    }

    #[test]
    fn keeps_rhythm_and_refuses_the_edge() {
        let mut n = chord_at(1.5, &[120, 124, 127]);
        assert!(revoice(&mut n, Revoice::InvertUp).is_err());
        assert_eq!(pitches_at(&n, 1.5), [120, 124, 127]);
        let mut m = chord_at(1.5, &[60, 64, 67]);
        revoice(&mut m, Revoice::InvertUp).unwrap();
        assert!(m.iter().all(|x| x.start == 1.5 && x.length == 4.0));
    }
}
