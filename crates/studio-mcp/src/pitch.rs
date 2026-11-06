//! Note names and MIDI numbers. C4 = 60 (middle C), A4 = 69; sharps `#`, flats `b`, octaves
//! from -1 to 9.

const NAMES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

/// Pitch class (0 = C) of a letter with accidentals, e.g. "F#", "Bb", "c".
pub fn pitch_class(s: &str) -> Option<u8> {
    let mut chars = s.trim().chars();
    let base: i32 = match chars.next()?.to_ascii_uppercase() {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let mut pc = base;
    for c in chars {
        match c {
            '#' | '♯' => pc += 1,
            'b' | '♭' => pc -= 1,
            _ => return None,
        }
    }
    Some(pc.rem_euclid(12) as u8)
}

/// MIDI number of a note name ("C4", "F#3", "Bb-1") or of a plain number ("60").
pub fn parse(s: &str) -> Result<u8, String> {
    let s = s.trim();
    if let Ok(n) = s.parse::<i32>() {
        return u8::try_from(n)
            .ok()
            .filter(|n| *n <= 127)
            .ok_or_else(|| format!("MIDI note {n} outside 0..127"));
    }
    let split = s
        .char_indices()
        .find(|(i, c)| *i > 0 && (c.is_ascii_digit() || *c == '-'))
        .map(|(i, _)| i)
        .ok_or_else(|| format!("{s:?} is not a note: use a name with octave like C4, F#3, Bb2"))?;
    let (name, oct) = s.split_at(split);
    let pc = pitch_class(name).ok_or_else(|| format!("{s:?}: unknown note name {name:?}"))?;
    let oct: i32 = oct
        .parse()
        .map_err(|_| format!("{s:?}: bad octave {oct:?}"))?;
    // Measure from the letter so Cb4 is B3 and B#3 is C4.
    let letter = pitch_class(&name[..1]).unwrap() as i32;
    let offset = (pc as i32 - letter + 6).rem_euclid(12) - 6;
    let n = (oct + 1) * 12 + letter + offset;
    u8::try_from(n)
        .ok()
        .filter(|n| *n <= 127)
        .ok_or_else(|| format!("{s:?} is outside the MIDI range C-1..G9"))
}

/// Name of a MIDI number with sharps, e.g. 61 → "C#4".
pub fn name(n: u8) -> String {
    format!("{}{}", NAMES[(n % 12) as usize], n as i32 / 12 - 1)
}

/// Name of a MIDI number spelt with flats (`flats`) or sharps, e.g. 70 → "Bb4".
pub fn name_spelled(n: u8, flats: bool) -> String {
    format!("{}{}", spell(n % 12, flats), n as i32 / 12 - 1)
}

/// Name of a pitch class with sharps.
pub fn class_name(pc: u8) -> &'static str {
    NAMES[(pc % 12) as usize]
}

const FLAT_NAMES: [&str; 12] = [
    "C", "Db", "D", "Eb", "E", "F", "Gb", "G", "Ab", "A", "Bb", "B",
];

/// Name of a pitch class with flats (`flats`) or sharps.
pub fn spell(pc: u8, flats: bool) -> &'static str {
    if flats {
        FLAT_NAMES[(pc % 12) as usize]
    } else {
        NAMES[(pc % 12) as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip() {
        assert_eq!(parse("C4").unwrap(), 60);
        assert_eq!(parse("a4").unwrap(), 69);
        assert_eq!(parse("Bb2").unwrap(), 46);
        assert_eq!(parse("F#3").unwrap(), 54);
        assert_eq!(parse("C-1").unwrap(), 0);
        assert_eq!(parse("Cb4").unwrap(), 59);
        assert_eq!(parse("64").unwrap(), 64);
        assert!(parse("H4").is_err());
        assert!(parse("C10").is_err());
        for n in 0..=127 {
            assert_eq!(parse(&name(n)).unwrap(), n);
        }
    }
}
