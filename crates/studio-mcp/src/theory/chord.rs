//! Chords: symbols ("Cmaj7", "F#m7b5", "G7/B", "Dsus4"), qualities, voicings and voice leading.

use crate::pitch;

/// Chord qualities by symbol suffix, with semitones above the root.
pub static QUALITIES: &[(&str, &[u8])] = &[
    ("", &[0, 4, 7]),
    ("maj", &[0, 4, 7]),
    ("M", &[0, 4, 7]),
    ("m", &[0, 3, 7]),
    ("min", &[0, 3, 7]),
    ("dim", &[0, 3, 6]),
    ("°", &[0, 3, 6]),
    ("o", &[0, 3, 6]),
    ("aug", &[0, 4, 8]),
    ("+", &[0, 4, 8]),
    ("sus2", &[0, 2, 7]),
    ("sus4", &[0, 5, 7]),
    ("sus", &[0, 5, 7]),
    ("5", &[0, 7]),
    ("6", &[0, 4, 7, 9]),
    ("m6", &[0, 3, 7, 9]),
    ("69", &[0, 4, 7, 9, 14]),
    ("6/9", &[0, 4, 7, 9, 14]),
    ("7", &[0, 4, 7, 10]),
    ("maj7", &[0, 4, 7, 11]),
    ("M7", &[0, 4, 7, 11]),
    ("Δ", &[0, 4, 7, 11]),
    ("m7", &[0, 3, 7, 10]),
    ("min7", &[0, 3, 7, 10]),
    ("mmaj7", &[0, 3, 7, 11]),
    ("mM7", &[0, 3, 7, 11]),
    ("m7b5", &[0, 3, 6, 10]),
    ("ø", &[0, 3, 6, 10]),
    ("ø7", &[0, 3, 6, 10]),
    ("dim7", &[0, 3, 6, 9]),
    ("°7", &[0, 3, 6, 9]),
    ("o7", &[0, 3, 6, 9]),
    ("7sus4", &[0, 5, 7, 10]),
    ("7sus2", &[0, 2, 7, 10]),
    ("aug7", &[0, 4, 8, 10]),
    ("+7", &[0, 4, 8, 10]),
    ("9", &[0, 4, 7, 10, 14]),
    ("maj9", &[0, 4, 7, 11, 14]),
    ("m9", &[0, 3, 7, 10, 14]),
    ("add9", &[0, 4, 7, 14]),
    ("add2", &[0, 2, 4, 7]),
    ("madd9", &[0, 3, 7, 14]),
    ("11", &[0, 7, 10, 14, 17]),
    ("m11", &[0, 3, 7, 10, 14, 17]),
    ("13", &[0, 4, 7, 10, 14, 21]),
    ("maj13", &[0, 4, 7, 11, 14, 21]),
    ("m13", &[0, 3, 7, 10, 14, 21]),
    ("7b9", &[0, 4, 7, 10, 13]),
    ("7#9", &[0, 4, 7, 10, 15]),
    ("7#11", &[0, 4, 7, 10, 18]),
    ("maj7#11", &[0, 4, 7, 11, 18]),
    ("maj9#11", &[0, 4, 7, 11, 14, 18]),
    ("7b5", &[0, 4, 6, 10]),
];

/// Every quality suffix, for error messages ("" is the major triad).
pub fn quality_names() -> String {
    QUALITIES
        .iter()
        .map(|(n, _)| if n.is_empty() { "(major)" } else { n })
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn quality(suffix: &str) -> Option<&'static [u8]> {
    QUALITIES
        .iter()
        .find(|(s, _)| *s == suffix)
        .map(|(_, i)| *i)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Chord {
    /// Pitch class of the root.
    pub root: u8,
    /// Semitones above the root (may pass the octave: 9ths, 11ths, 13ths).
    pub intervals: Vec<u8>,
    /// Pitch class of a slash bass, if any.
    pub bass: Option<u8>,
    /// The quality suffix it was built from ("m7", "" for major).
    pub suffix: String,
    /// Spell the root and bass with flats (Bb rather than A#).
    pub flats: bool,
}

impl Chord {
    pub fn new(root: u8, suffix: &str) -> Option<Self> {
        Some(Self {
            root: root % 12,
            intervals: quality(suffix)?.to_vec(),
            bass: None,
            suffix: suffix.to_string(),
            flats: false,
        })
    }

    /// The chord symbol, e.g. "Am7", "G/B".
    pub fn name(&self) -> String {
        let mut s = format!("{}{}", pitch::spell(self.root, self.flats), self.suffix);
        if let Some(b) = self.bass {
            s.push('/');
            s.push_str(pitch::spell(b, self.flats));
        }
        s
    }

    /// Pitch classes of the chord tones.
    pub fn classes(&self) -> Vec<u8> {
        self.intervals
            .iter()
            .map(|i| (self.root + i) % 12)
            .collect()
    }

    /// Names of the chord tones, spelt like the root.
    pub fn note_names(&self) -> Vec<&'static str> {
        self.classes()
            .into_iter()
            .map(|pc| pitch::spell(pc, self.flats))
            .collect()
    }
}

/// A chord symbol: root (C, F#, Bb), quality suffix (m, 7, maj7, m7b5, sus4, add9, dim, ...)
/// and an optional slash bass ("C/E").
pub fn parse_chord(s: &str) -> Result<Chord, String> {
    let t = s.trim();
    let (body, bass) = match t.rsplit_once('/') {
        Some((a, b)) if pitch::pitch_class(b).is_some() => (a, pitch::pitch_class(b)),
        _ => (t, None),
    };
    let mut end = 1;
    if !body
        .chars()
        .next()
        .is_some_and(|c| matches!(c.to_ascii_uppercase(), 'A'..='G'))
    {
        return Err(format!(
            "{s:?} is not a chord: use a symbol like C, Am7, F#m7b5, G7/B"
        ));
    }
    let bytes: Vec<char> = body.chars().collect();
    while end < bytes.len() && matches!(bytes[end], '#' | 'b' | '♯' | '♭') {
        end += 1;
    }
    let root_str: String = bytes[..end].iter().collect();
    let suffix: String = bytes[end..].iter().collect();
    let root = pitch::pitch_class(&root_str).ok_or_else(|| format!("{s:?}: bad root"))?;
    let mut c = Chord::new(root, &suffix).ok_or_else(|| {
        format!(
            "{s:?}: unknown chord quality {suffix:?}; known: {}",
            quality_names()
        )
    })?;
    c.bass = bass;
    c.flats = root_str.contains(['b', '♭']);
    Ok(c)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Voicing {
    /// Tones stacked from the root upward.
    Close,
    /// Drop 2: the second-highest tone of the close voicing dropped an octave.
    Open,
    /// The root an octave below, the rest close above.
    Spread,
}

impl Voicing {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "close" | "closed" => Ok(Self::Close),
            "open" | "drop2" | "drop_2" => Ok(Self::Open),
            "spread" | "wide" => Ok(Self::Spread),
            _ => Err(format!("voicing {s:?}: use close, open or spread")),
        }
    }
}

fn shape(c: &Chord, root_pitch: i32, inversion: usize, voicing: Voicing) -> Vec<i32> {
    let mut v: Vec<i32> = c.intervals.iter().map(|i| root_pitch + *i as i32).collect();
    for _ in 0..inversion.min(v.len().saturating_sub(1)) {
        v.sort();
        let low = v.remove(0);
        v.push(low + 12);
    }
    v.sort();
    match voicing {
        Voicing::Close => {}
        Voicing::Open if v.len() >= 3 => {
            let i = v.len() - 2;
            v[i] -= 12;
        }
        Voicing::Open => {}
        Voicing::Spread if v.len() >= 3 => v[0] -= 12,
        Voicing::Spread => {}
    }
    v.sort();
    v
}

fn movement(a: &[i32], b: &[i32]) -> i32 {
    let near = |x: i32, set: &[i32]| set.iter().map(|y| (x - y).abs()).min().unwrap_or(0);
    a.iter().map(|x| near(*x, b)).sum::<i32>() + b.iter().map(|x| near(*x, a)).sum::<i32>()
}

/// MIDI pitches of a chord with its root near `octave` (C4 = 60). With `prev`, picks the
/// inversion and octave that move least from it (voice leading); a slash bass goes below.
pub fn voice(c: &Chord, octave: i32, voicing: Voicing, prev: Option<&[i32]>) -> Vec<i32> {
    let root = (octave + 1) * 12 + c.root as i32;
    let mut best = shape(c, root, 0, voicing);
    if let Some(prev) = prev.filter(|p| !p.is_empty()) {
        let center = prev.iter().sum::<i32>() as f64 / prev.len() as f64;
        let mut best_cost = i32::MAX;
        for shift in [-12, 0, 12] {
            for inv in 0..c.intervals.len() {
                let v = shape(c, root + shift, inv, voicing);
                let mean = v.iter().sum::<i32>() as f64 / v.len() as f64;
                // Stay near the register asked for, too.
                let drift = ((mean - (root as f64 + 5.0)).abs() / 3.0) as i32;
                let cost = movement(&v, prev) + drift + ((mean - center).abs() as i32);
                if cost < best_cost {
                    best_cost = cost;
                    best = v;
                }
            }
        }
    }
    if let Some(b) = c.bass {
        let low = best[0];
        let mut bp = low - ((low - b as i32).rem_euclid(12));
        if bp == low {
            bp -= 12;
        }
        best.insert(0, bp);
    }
    best.retain(|p| (0..=127).contains(p));
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lydian_chords_and_the_full_quality_list() {
        assert_eq!(
            parse_chord("Gmaj7#11").unwrap().note_names(),
            ["G", "B", "D", "F#", "C#"]
        );
        let e = parse_chord("Gmaj7b13x").unwrap_err();
        assert!(
            e.contains("maj9") && e.contains("m11") && e.contains("maj7#11"),
            "{e}"
        );
    }

    #[test]
    fn symbols_and_voicings() {
        let c = parse_chord("Am7").unwrap();
        assert_eq!(c.classes(), vec![9, 0, 4, 7]);
        assert_eq!(parse_chord("G7/B").unwrap().name(), "G7/B");
        assert_eq!(parse_chord("Bbmaj7").unwrap().root, 10);
        assert_eq!(parse_chord("Bbmaj7").unwrap().name(), "Bbmaj7");
        assert_eq!(parse_chord("Eb/G").unwrap().note_names(), ["Eb", "G", "Bb"]);
        assert!(parse_chord("Cxyz").is_err());
        assert_eq!(
            voice(&parse_chord("C").unwrap(), 4, Voicing::Close, None),
            vec![60, 64, 67]
        );
        assert_eq!(
            voice(&parse_chord("C").unwrap(), 4, Voicing::Spread, None),
            vec![48, 64, 67]
        );
        assert_eq!(
            voice(&parse_chord("C/E").unwrap(), 4, Voicing::Close, None),
            vec![52, 60, 64, 67]
        );
        // F after C moves to the close inversion C-F-A, not up a fourth.
        let f = voice(
            &parse_chord("F").unwrap(),
            4,
            Voicing::Close,
            Some(&[60, 64, 67]),
        );
        assert_eq!(f, vec![60, 65, 69]);
    }
}
