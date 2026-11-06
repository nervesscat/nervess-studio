//! Melodic transforms: pitch retrograde and inversion (chromatic or diatonic).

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
