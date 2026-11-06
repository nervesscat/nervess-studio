//! Melodic transforms: pitch retrograde, inversion (chromatic or diatonic), augmentation and
//! diminution, diatonic sequences and seeded variations.

use crate::rng::Rng;
use crate::Scale;
use studio_core::NoteSpec;

/// The order notes are taken in: by start, then pitch.
fn order(notes: &[NoteSpec]) -> Vec<usize> {
    let mut idx: Vec<usize> = (0..notes.len()).collect();
    idx.sort_by(|&a, &b| {
        notes[a]
            .start
            .total_cmp(&notes[b].start)
            .then(notes[a].pitch.cmp(&notes[b].pitch))
    });
    idx
}

/// Plays the pitches backwards over the same rhythm: the first note gets the last note's
/// pitch, and so on. (Mirroring the notes in time is `transform_notes`' `reverse`.)
pub fn retrograde_pitches(notes: &mut [NoteSpec]) {
    let idx = order(notes);
    let pitches: Vec<u8> = idx.iter().map(|&i| notes[i].pitch).collect();
    for (k, &i) in idx.iter().enumerate() {
        notes[i].pitch = pitches[pitches.len() - 1 - k];
    }
}

fn to_u8(p: i32) -> Result<u8, String> {
    u8::try_from(p)
        .ok()
        .filter(|&p| p <= 127)
        .ok_or_else(|| format!("inverting puts a note at MIDI {p}, outside 0..127"))
}

/// Mirrors every pitch around `axis` (a MIDI pitch): a note a third above the axis ends a
/// third below. Fails, changing nothing, if a note would leave 0..127.
pub fn invert_chromatic(notes: &mut [NoteSpec], axis: u8) -> Result<(), String> {
    let new: Vec<u8> = notes
        .iter()
        .map(|n| to_u8(2 * axis as i32 - n.pitch as i32))
        .collect::<Result<_, _>>()?;
    for (n, p) in notes.iter_mut().zip(new) {
        n.pitch = p;
    }
    Ok(())
}

/// Mirrors every pitch around `axis` in scale steps, so the result stays in the scale: in
/// C major around C, E (two steps up) becomes A (two steps down). A chromatic note keeps its
/// offset mirrored too. `axis` off the scale is taken at the degree just below it.
pub fn invert_diatonic(notes: &mut [NoteSpec], scale: &Scale, axis: u8) -> Result<(), String> {
    if scale.is_empty() {
        return Err("the scale has no notes".into());
    }
    let (a, _) = scale.index_of(axis as i32);
    let new: Vec<u8> = notes
        .iter()
        .map(|n| {
            let (i, off) = scale.index_of(n.pitch as i32);
            to_u8(scale.pitch(2 * a - i) - off)
        })
        .collect::<Result<_, _>>()?;
    for (n, p) in notes.iter_mut().zip(new) {
        n.pitch = p;
    }
    Ok(())
}

/// Stretches time by `factor` around `anchor` (beats): 2 is augmentation (twice as slow),
/// 0.5 diminution. Starts and lengths scale; pitches stay.
pub fn augment(notes: &mut [NoteSpec], factor: f64, anchor: f64) -> Result<(), String> {
    if !(factor.is_finite() && (1.0 / 16.0..=16.0).contains(&factor)) {
        return Err(format!("factor {factor} must be 1/16..16"));
    }
    for n in notes.iter_mut() {
        n.start = (anchor + (n.start - anchor) * factor).max(0.0);
        n.length *= factor;
    }
    Ok(())
}

/// A sequence: the notes, then `repeats` more copies, each `period` beats later and `steps`
/// scale steps further (diatonic, so the pattern stays in key). Copies that would leave the
/// MIDI range are an error.
pub fn sequence(
    notes: &[NoteSpec],
    scale: &Scale,
    steps: i32,
    repeats: usize,
    period: f64,
) -> Result<Vec<NoteSpec>, String> {
    if scale.is_empty() {
        return Err("the scale has no notes".into());
    }
    if !(period > 0.0) {
        return Err("the period must be positive".into());
    }
    let mut out = notes.to_vec();
    for r in 1..=repeats {
        for n in notes {
            let (i, off) = scale.index_of(n.pitch as i32);
            let p = scale.pitch(i + steps * r as i32) + off;
            let pitch = u8::try_from(p)
                .ok()
                .filter(|&p| p <= 127)
                .ok_or_else(|| format!("repeat {r} puts a note at MIDI {p}, outside 0..127"))?;
            out.push(NoteSpec {
                pitch,
                start: n.start + period * r as f64,
                ..n.clone()
            });
        }
    }
    Ok(out)
}

/// A variation of a line: with probability `amount` (0..1) per note, an inner note becomes a
/// neighbour tone, gains a passing tone toward the next note, or (off the beat) is left out.
/// The first and last notes and notes off the scale are kept. Same input and seed, same result.
pub fn vary(notes: &[NoteSpec], scale: &Scale, amount: f64, seed: u64) -> Vec<NoteSpec> {
    if scale.is_empty() || notes.len() < 3 {
        return notes.to_vec();
    }
    let mut rng = Rng::new(seed);
    let idx = order(notes);
    let line: Vec<&NoteSpec> = idx.iter().map(|&i| &notes[i]).collect();
    let mut out = Vec::with_capacity(notes.len() + notes.len() / 2);
    for (k, n) in line.iter().enumerate() {
        let inner = k > 0 && k + 1 < line.len();
        let (deg, off) = scale.index_of(n.pitch as i32);
        if !inner || off != 0 || rng.unit() >= amount {
            out.push((*n).clone());
            continue;
        }
        let at = |d: i32| u8::try_from(scale.pitch(d)).ok().filter(|&p| p <= 127);
        let on_beat = (n.start - n.start.round()).abs() < 1e-6;
        match rng.below(if on_beat { 2 } else { 3 }) {
            0 => {
                let d = if rng.unit() < 0.5 { 1 } else { -1 };
                let pitch = at(deg + d).unwrap_or(n.pitch);
                out.push(NoteSpec {
                    pitch,
                    ..(*n).clone()
                });
            }
            1 => {
                let next = line[k + 1];
                let (nd, _) = scale.index_of(next.pitch as i32);
                let toward = (nd - deg).signum();
                let half = n.length / 2.0;
                match at(deg + if toward == 0 { 1 } else { toward }) {
                    Some(pitch) if half >= 0.1 => {
                        out.push(NoteSpec {
                            length: half,
                            ..(*n).clone()
                        });
                        out.push(NoteSpec {
                            pitch,
                            start: n.start + half,
                            length: half,
                            velocity: (n.velocity * 0.9).max(0.05),
                        });
                    }
                    _ => out.push((*n).clone()),
                }
            }
            _ => {} // an offbeat note left out
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(pitches: &[u8]) -> Vec<NoteSpec> {
        pitches
            .iter()
            .enumerate()
            .map(|(i, &pitch)| NoteSpec {
                pitch,
                start: i as f64 * 0.5,
                length: 0.5,
                velocity: 0.8,
            })
            .collect()
    }

    fn pitches(n: &[NoteSpec]) -> Vec<u8> {
        n.iter().map(|n| n.pitch).collect()
    }

    #[test]
    fn retrograde_reverses_pitches_and_keeps_rhythm() {
        let mut n = line(&[60, 62, 64, 67]);
        n.swap(0, 3); // stored out of order: time order still rules
        retrograde_pitches(&mut n);
        let mut by_time = n.clone();
        by_time.sort_by(|a, b| a.start.total_cmp(&b.start));
        assert_eq!(pitches(&by_time), [67, 64, 62, 60]);
        assert_eq!(by_time[1].start, 0.5);
    }

    #[test]
    fn chromatic_inversion_mirrors_and_refuses_the_edge() {
        let mut n = line(&[60, 64, 67]);
        invert_chromatic(&mut n, 60).unwrap();
        assert_eq!(pitches(&n), [60, 56, 53]);
        let mut hi = line(&[0, 10]);
        assert!(invert_chromatic(&mut hi, 100).is_err());
        assert_eq!(pitches(&hi), [0, 10], "unchanged on error");
    }

    #[test]
    fn augmentation_and_diminution_scale_time() {
        let mut n = line(&[60, 62, 64]);
        augment(&mut n, 2.0, 0.0).unwrap();
        assert_eq!((n[1].start, n[1].length), (1.0, 1.0));
        augment(&mut n, 0.5, 0.0).unwrap();
        assert_eq!((n[2].start, n[2].length), (1.0, 0.5));
        assert!(augment(&mut n, 0.0, 0.0).is_err());
    }

    #[test]
    fn sequences_climb_in_key() {
        let c = Scale::major(0);
        let motif = line(&[60, 64, 62]);
        let s = sequence(&motif, &c, 1, 2, 2.0).unwrap();
        assert_eq!(pitches(&s), [60, 64, 62, 62, 65, 64, 64, 67, 65]);
        assert_eq!(s[3].start, 2.0);
        assert_eq!(s[8].start, 5.0);
        assert!(sequence(&line(&[120]), &c, 7, 2, 1.0).is_err());
    }

    #[test]
    fn variations_keep_the_ends_and_the_key() {
        let c = Scale::major(0);
        let mel = line(&[60, 62, 64, 65, 67, 69, 71, 72]);
        assert_eq!(vary(&mel, &c, 0.0, 1), mel, "amount 0 changes nothing");
        let v = vary(&mel, &c, 1.0, 3);
        assert_ne!(v, mel);
        assert_eq!(v[0], mel[0]);
        assert_eq!(v.last(), mel.last());
        assert!(v.iter().all(|n| c.contains(n.pitch as i32)));
        assert!(v
            .windows(2)
            .all(|w| w[0].start + w[0].length <= w[1].start + 1e-9));
        assert_eq!(v, vary(&mel, &c, 1.0, 3));
    }

    #[test]
    fn diatonic_inversion_stays_in_the_scale() {
        let c = Scale::major(0);
        let mut n = line(&[60, 62, 64, 65, 67]);
        invert_diatonic(&mut n, &c, 60).unwrap();
        assert_eq!(pitches(&n), [60, 59, 57, 55, 53]);
        assert!(n.iter().all(|x| c.contains(x.pitch as i32)));
        // Inverting twice gives the line back.
        invert_diatonic(&mut n, &c, 60).unwrap();
        assert_eq!(pitches(&n), [60, 62, 64, 65, 67]);
    }
}
