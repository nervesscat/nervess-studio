//! Chord progressions in a key: roman numerals ("ii7 V7 Imaj7", "i bVI bIII bVII", "V/V"),
//! scale degrees ("1 5 6 4", "2 5 1" with "7" for sevenths) or chord symbols ("Am F C G"),
//! each optionally with a length ("I:2bars", "V:2").

use super::chord::{quality, Chord, QUALITIES};
use super::scale::{parse_key, Key};
use crate::notation;

#[derive(Debug, Clone, PartialEq)]
pub struct ProgChord {
    pub chord: Chord,
    /// The token as written.
    pub label: String,
    /// Its own length in beats, if the token gave one.
    pub length: Option<f64>,
}

const MAJOR: [u8; 7] = [0, 2, 4, 5, 7, 9, 11];
const NUMERALS: [&str; 7] = ["I", "II", "III", "IV", "V", "VI", "VII"];

/// A chord from a root and its intervals, named by the matching quality if there is one.
pub fn chord_from(root: u8, intervals: Vec<u8>) -> Chord {
    let suffix = QUALITIES
        .iter()
        .find(|(_, i)| *i == intervals.as_slice())
        .map_or("", |(s, _)| *s);
    Chord {
        root: root % 12,
        intervals,
        bass: None,
        suffix: suffix.to_string(),
        flats: false,
    }
}

/// The diatonic triad (or seventh) on a 0-based degree of the key.
pub fn diatonic(key: &Key, degree: i32, seventh: bool) -> Chord {
    let root = key.degree(degree, 4);
    let n = if seventh { 4 } else { 3 };
    let intervals = (0..n)
        .map(|k| (key.degree(degree + 2 * k, 4) - root) as u8)
        .collect();
    let mut c = chord_from(root.rem_euclid(12) as u8, intervals);
    c.flats = key.prefers_flats();
    c
}

/// The roman numeral for a chord on a degree (for listing diatonic chords).
pub fn roman_label(degree: usize, c: &Chord) -> String {
    let n = NUMERALS[degree % 7];
    let minor_third = c.intervals.contains(&3) && !c.intervals.contains(&4);
    let dim = minor_third && c.intervals.contains(&6) && !c.intervals.contains(&7);
    let aug = c.intervals.contains(&8) && c.intervals.contains(&4) && !c.intervals.contains(&7);
    let base = if minor_third {
        n.to_ascii_lowercase()
    } else {
        n.to_string()
    };
    let sev = if c.intervals.contains(&11) {
        "maj7"
    } else if c.intervals.contains(&10) {
        "7"
    } else if c.intervals.contains(&9) && c.intervals.len() == 4 {
        "°7"
    } else {
        ""
    };
    match (dim, aug, sev) {
        (true, _, "7") => format!("{base}ø7"),
        (true, _, "°7") => format!("{base}°7"),
        (true, _, _) => format!("{base}°"),
        (_, true, s) => format!("{base}+{s}"),
        (_, _, s) => format!("{base}{s}"),
    }
}

fn accidentals(s: &str) -> (i32, &str) {
    let mut acc = 0;
    let mut rest = s;
    loop {
        if let Some(r) = rest.strip_prefix('b').or_else(|| rest.strip_prefix('♭')) {
            acc -= 1;
            rest = r;
        } else if let Some(r) = rest.strip_prefix('#').or_else(|| rest.strip_prefix('♯')) {
            acc += 1;
            rest = r;
        } else {
            return (acc, rest);
        }
    }
}

/// A roman numeral's degree (1..7), whether it is upper case, and the rest of the token.
fn numeral(s: &str) -> Option<(usize, bool, &str)> {
    let upper = s.starts_with(['I', 'V']);
    let len = s
        .chars()
        .take_while(|c| {
            if upper {
                matches!(c, 'I' | 'V')
            } else {
                matches!(c, 'i' | 'v')
            }
        })
        .count();
    let n = NUMERALS
        .iter()
        .position(|r| r.eq_ignore_ascii_case(&s[..len]))?;
    Some((n + 1, upper, &s[len..]))
}

/// Root pitch class of a roman numeral in `key`: with accidentals it is measured from the
/// major scale on the tonic ("bVI" in C is Ab), without them from the key's own scale ("VI" in
/// C minor is Ab too).
fn numeral_root(key: &Key, degree: usize, acc: i32) -> u8 {
    let base = if acc != 0 || key.len() < 7 {
        MAJOR[degree - 1] as i32
    } else {
        key.scale.intervals[degree - 1] as i32
    };
    (key.tonic as i32 + base + acc).rem_euclid(12) as u8
}

fn roman_quality(upper: bool, suffix: &str) -> Option<&'static [u8]> {
    let dimmed = ["°", "o", "dim", "ø", "m7b5", "+", "aug"]
        .iter()
        .any(|p| suffix.starts_with(p));
    if upper || dimmed {
        quality(suffix)
    } else {
        quality(&format!("m{suffix}")).or_else(|| quality(suffix))
    }
}

fn parse_roman(key: &Key, tok: &str) -> Option<Result<Chord, String>> {
    let (main, target) = match tok.split_once('/') {
        Some((a, b)) => (a, Some(b)),
        None => (tok, None),
    };
    let (acc, rest) = accidentals(main);
    let (degree, upper, suffix) = numeral(rest)?;
    let mut key = *key;
    if let Some(t) = target {
        // A secondary chord: the numeral is read in the major key of the target's root.
        let (tacc, trest) = accidentals(t);
        let (tdeg, _, _) = match numeral(trest) {
            Some(n) => n,
            None => return Some(Err(format!("{tok:?}: {t:?} after `/` is not a numeral"))),
        };
        key = Key {
            tonic: numeral_root(&key, tdeg, tacc),
            scale: parse_key("C").unwrap().scale,
        };
    }
    let root = numeral_root(&key, degree, acc);
    Some(match roman_quality(upper, suffix) {
        Some(q) => {
            let mut c = chord_from(root, q.to_vec());
            if c.suffix.is_empty() && !q.is_empty() && q != [0, 4, 7] {
                c.suffix = suffix.to_string();
            }
            Ok(c)
        }
        None => Err(format!("{tok:?}: unknown chord quality {suffix:?}")),
    })
}

fn parse_degree(key: &Key, tok: &str) -> Option<Result<Chord, String>> {
    let (acc, rest) = accidentals(tok);
    let d = rest.chars().next()?.to_digit(10)? as usize;
    if !(1..=7).contains(&d) {
        return Some(Err(format!("{tok:?}: degrees are 1..7")));
    }
    let suffix = &rest[1..];
    if acc != 0 || !suffix.is_empty() && suffix != "7" {
        // Altered or with an explicit quality: as a major-scale degree with that quality.
        let root = numeral_root(key, d, acc);
        let q = if suffix.is_empty() {
            Some(&[0u8, 4, 7][..])
        } else {
            quality(suffix)
        };
        return Some(
            q.map(|q| chord_from(root, q.to_vec()))
                .ok_or_else(|| format!("{tok:?}: unknown chord quality {suffix:?}")),
        );
    }
    Some(Ok(diatonic(key, d as i32 - 1, suffix == "7")))
}

/// Parses a progression in a key (see the module docs). `bpb` reads lengths like "2bars".
pub fn parse_progression(key: &Key, text: &str, bpb: f64) -> Result<Vec<ProgChord>, String> {
    let mut out = Vec::new();
    for tok in text
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | '|' | '-' | '→'))
        .filter(|t| !t.is_empty())
    {
        let (body, length) = match tok.split_once(':') {
            Some((b, l)) => (b, Some(notation::parse_length(l, bpb)?)),
            None => (tok, None),
        };
        let Some(first) = body.chars().next() else {
            return Err(format!("{tok:?}: a length needs a chord before the `:`"));
        };
        let chord = if first.is_ascii_uppercase() && matches!(first, 'A'..='G') {
            super::chord::parse_chord(body)?
        } else if let Some(c) = parse_degree(key, body).or_else(|| parse_roman(key, body)) {
            let mut c = c?;
            c.flats = key.prefers_flats() || body.starts_with(['b', '♭']);
            c
        } else {
            return Err(format!(
                "{body:?} is not a chord: use roman numerals (ii V I, bVII, V/V), degrees (1 4 5) or symbols (Am F C G)"
            ));
        };
        out.push(ProgChord {
            chord,
            label: body.to_string(),
            length,
        });
    }
    if out.is_empty() {
        return Err("the progression is empty".into());
    }
    Ok(out)
}

/// Common progressions agents can ask for by name.
pub static NAMED: &[(&str, &str, &str)] = &[
    ("pop", "I V vi IV", "the four-chord pop loop"),
    (
        "axis",
        "vi IV I V",
        "pop loop starting on the relative minor",
    ),
    ("fifties", "I vi IV V", "doo-wop"),
    ("jazz_251", "ii7 V7 Imaj7 Imaj7", "jazz cadence"),
    (
        "blues",
        "I7 I7 I7 I7 IV7 IV7 I7 I7 V7 IV7 I7 V7",
        "12-bar blues",
    ),
    ("andalusian", "i bVII bVI V", "flamenco descent"),
    ("epic_minor", "i bVI bIII bVII", "film and EDM minor loop"),
    ("dark_minor", "i iv bVI V", "minor with a dominant pull"),
    ("canon", "I V vi iii IV I IV V", "Pachelbel"),
    ("royal_road", "IVmaj7 V7 iii7 vi", "J-pop"),
    ("dorian_vamp", "i7 IV7", "two-chord funk/dorian vamp"),
    ("lofi", "ii9 V9 Imaj9 vi9", "lo-fi jazz loop"),
    ("house", "i7 bVII bVImaj7 bVII", "deep house minor sevenths"),
    ("synthwave", "i bVI bIII bVII", "80s minor"),
    ("gospel", "IV iii7 ii7 I", "descending gospel turn"),
];

/// A named progression's text, or the text itself.
pub fn expand(text: &str) -> &str {
    let t = text.trim();
    NAMED
        .iter()
        .find(|(n, _, _)| n.eq_ignore_ascii_case(t) || n.replace('_', " ").eq_ignore_ascii_case(t))
        .map_or(t, |(_, p, _)| *p)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(key: &str, prog: &str) -> Vec<String> {
        let k = parse_key(key).unwrap();
        parse_progression(&k, expand(prog), 4.0)
            .unwrap()
            .iter()
            .map(|c| c.chord.name())
            .collect()
    }

    #[test]
    fn numerals_degrees_and_symbols() {
        assert_eq!(names("C", "ii7 V7 Imaj7"), ["Dm7", "G7", "Cmaj7"]);
        assert_eq!(
            names("C minor", "i bVI bIII bVII"),
            ["Cm", "Ab", "Eb", "Bb"]
        );
        assert_eq!(names("C minor", "i VI III VII"), ["Cm", "Ab", "Eb", "Bb"]);
        assert_eq!(names("C", "I bVII IV"), ["C", "Bb", "F"]);
        assert_eq!(names("E", "I V vi"), ["E", "B", "C#m"]);
        assert_eq!(names("C", "V/V V I"), ["D", "G", "C"]);
        assert_eq!(names("A minor", "1 4 5 1"), ["Am", "Dm", "Em", "Am"]);
        assert_eq!(names("C", "2 5 1"), ["Dm", "G", "C"]);
        assert_eq!(names("C", "57"), ["G7"]);
        assert_eq!(names("G", "Am7 D7 Gmaj7"), ["Am7", "D7", "Gmaj7"]);
        assert_eq!(names("C", "I-V-vi-IV"), ["C", "G", "Am", "F"]);
        assert_eq!(names("C", "pop"), ["C", "G", "Am", "F"]);
        assert_eq!(names("C", "vii°"), ["Bdim"]);
        let k = parse_key("C").unwrap();
        let p = parse_progression(&k, "I:2bars V:2", 4.0).unwrap();
        assert_eq!((p[0].length, p[1].length), (Some(8.0), Some(2.0)));
        assert!(parse_progression(&k, "I Q", 4.0).is_err());
        assert!(parse_progression(&k, "I :2", 4.0).is_err());
        assert_eq!(roman_label(6, &diatonic(&k, 6, true)), "viiø7");
        assert_eq!(roman_label(4, &diatonic(&k, 4, true)), "V7");
    }
}
