//! Scales, modes and keys: "C minor", "F# dorian", "Am", "Eb".

use crate::pitch;

pub struct Scale {
    pub name: &'static str,
    /// Other names it answers to.
    pub aliases: &'static [&'static str],
    /// Semitones above the tonic, ascending, starting at 0.
    pub intervals: &'static [u8],
}

pub static SCALES: &[Scale] = &[
    Scale {
        name: "major",
        aliases: &["ionian", "maj"],
        intervals: &[0, 2, 4, 5, 7, 9, 11],
    },
    Scale {
        name: "minor",
        aliases: &["aeolian", "natural_minor", "min", "m"],
        intervals: &[0, 2, 3, 5, 7, 8, 10],
    },
    Scale {
        name: "dorian",
        aliases: &[],
        intervals: &[0, 2, 3, 5, 7, 9, 10],
    },
    Scale {
        name: "phrygian",
        aliases: &[],
        intervals: &[0, 1, 3, 5, 7, 8, 10],
    },
    Scale {
        name: "lydian",
        aliases: &[],
        intervals: &[0, 2, 4, 6, 7, 9, 11],
    },
    Scale {
        name: "mixolydian",
        aliases: &["dominant"],
        intervals: &[0, 2, 4, 5, 7, 9, 10],
    },
    Scale {
        name: "locrian",
        aliases: &[],
        intervals: &[0, 1, 3, 5, 6, 8, 10],
    },
    Scale {
        name: "harmonic_minor",
        aliases: &["harmonic"],
        intervals: &[0, 2, 3, 5, 7, 8, 11],
    },
    Scale {
        name: "melodic_minor",
        aliases: &["melodic", "jazz_minor"],
        intervals: &[0, 2, 3, 5, 7, 9, 11],
    },
    Scale {
        name: "phrygian_dominant",
        aliases: &["spanish", "freygish"],
        intervals: &[0, 1, 4, 5, 7, 8, 10],
    },
    Scale {
        name: "hungarian_minor",
        aliases: &["gypsy"],
        intervals: &[0, 2, 3, 6, 7, 8, 11],
    },
    Scale {
        name: "major_pentatonic",
        aliases: &["pentatonic", "pentatonic_major"],
        intervals: &[0, 2, 4, 7, 9],
    },
    Scale {
        name: "minor_pentatonic",
        aliases: &["pentatonic_minor"],
        intervals: &[0, 3, 5, 7, 10],
    },
    Scale {
        name: "blues",
        aliases: &["minor_blues"],
        intervals: &[0, 3, 5, 6, 7, 10],
    },
    Scale {
        name: "major_blues",
        aliases: &[],
        intervals: &[0, 2, 3, 4, 7, 9],
    },
    Scale {
        name: "whole_tone",
        aliases: &["wholetone"],
        intervals: &[0, 2, 4, 6, 8, 10],
    },
    Scale {
        name: "diminished",
        aliases: &["octatonic", "half_whole"],
        intervals: &[0, 1, 3, 4, 6, 7, 9, 10],
    },
    Scale {
        name: "hirajoshi",
        aliases: &["japanese"],
        intervals: &[0, 2, 3, 7, 8],
    },
    Scale {
        name: "in_sen",
        aliases: &["insen"],
        intervals: &[0, 1, 5, 7, 10],
    },
    Scale {
        name: "chromatic",
        aliases: &[],
        intervals: &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
    },
];

pub fn scale(name: &str) -> Option<&'static Scale> {
    let n = name.trim().to_ascii_lowercase().replace([' ', '-'], "_");
    let n = n.strip_prefix("natural_").unwrap_or(&n);
    SCALES
        .iter()
        .find(|s| s.name == n || s.aliases.contains(&n))
}

#[derive(Clone, Copy)]
pub struct Key {
    /// Pitch class of the tonic, 0 = C.
    pub tonic: u8,
    pub scale: &'static Scale,
}

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.name())
    }
}

impl PartialEq for Key {
    fn eq(&self, o: &Self) -> bool {
        self.tonic == o.tonic && self.scale.name == o.scale.name
    }
}

/// Flat-side tonics are spelled with flats (Bb minor rather than A# minor).
fn tonic_name(pc: u8, scale: &Scale) -> &'static str {
    const FLATS: [&str; 12] = [
        "C", "Db", "D", "Eb", "E", "F", "Gb", "G", "Ab", "A", "Bb", "B",
    ];
    let minorish = scale.intervals.get(2) == Some(&3);
    match pc {
        1 | 3 | 8 | 10 => FLATS[pc as usize],
        6 if !minorish => "F#",
        _ => pitch::class_name(pc),
    }
}

impl Key {
    pub fn name(&self) -> String {
        format!(
            "{} {}",
            tonic_name(self.tonic, self.scale),
            self.scale.name.replace('_', " ")
        )
    }

    pub fn len(&self) -> usize {
        self.scale.intervals.len()
    }

    pub fn is_empty(&self) -> bool {
        self.scale.intervals.is_empty()
    }

    /// Whether notes in this key read better with flats: keys whose relative major is on the
    /// flat side of the circle of fifths (F, Bb, Eb, Ab, Db, Gb), so C minor, D minor, F major.
    pub fn prefers_flats(&self) -> bool {
        let major = if self.is_minor() {
            (self.tonic + 3) % 12
        } else {
            self.tonic
        };
        matches!(major, 1 | 3 | 5 | 8 | 10) || (major == 6 && self.is_minor())
    }

    /// Whether the scale's third is minor.
    pub fn is_minor(&self) -> bool {
        self.scale.intervals.get(2) == Some(&3)
    }

    /// MIDI pitch of a 0-based scale degree (degrees past the scale wrap into higher octaves,
    /// negative ones into lower), with the tonic of degree 0 in `octave` (C4 = 60).
    pub fn degree(&self, degree: i32, octave: i32) -> i32 {
        let n = self.len() as i32;
        let (shift, i) = (degree.div_euclid(n), degree.rem_euclid(n));
        (octave + 1) * 12 + self.tonic as i32 + self.scale.intervals[i as usize] as i32 + 12 * shift
    }

    pub fn contains(&self, pitch: i32) -> bool {
        let rel = (pitch - self.tonic as i32).rem_euclid(12) as u8;
        self.scale.intervals.contains(&rel)
    }

    /// The scale degree (0-based, octaves counted, like [`Key::degree`] with octave -1) at or
    /// just below `pitch`, and how many semitones above it `pitch` is.
    pub fn degree_of(&self, pitch: i32) -> (i32, i32) {
        let n = self.len() as i32;
        let rel = pitch - self.tonic as i32;
        let oct = rel.div_euclid(12);
        let within = rel.rem_euclid(12);
        let i = self
            .scale
            .intervals
            .iter()
            .rposition(|&x| x as i32 <= within)
            .unwrap_or(0) as i32;
        let base = self.scale.intervals[i as usize] as i32;
        (oct * n + i, within - base)
    }

    /// The nearest pitch in the scale (ties go down).
    pub fn snap(&self, pitch: i32) -> i32 {
        (0..=6)
            .flat_map(|d| [pitch - d, pitch + d])
            .find(|p| self.contains(*p))
            .unwrap_or(pitch)
    }

    /// Moves a pitch by scale steps, keeping any chromatic offset.
    pub fn step(&self, pitch: i32, steps: i32) -> i32 {
        let (d, off) = self.degree_of(pitch);
        self.degree(d + steps, -1) + off
    }

    /// The scale's notes from the tonic, as names.
    pub fn note_names(&self) -> Vec<String> {
        (0..self.len() as i32)
            .map(|d| {
                let pc = (self.tonic as i32 + self.scale.intervals[d as usize] as i32) % 12;
                pitch::spell(pc as u8, self.prefers_flats()).to_string()
            })
            .collect()
    }
}

/// A key like "C minor", "c# dorian", "Am", "Bb", "E harmonic minor", "F#m". A key alone is major.
pub fn parse_key(s: &str) -> Result<Key, String> {
    let t = s.trim();
    let mut chars = t.char_indices();
    let bad = || {
        format!(
            "{s:?} is not a key: use a tonic and a scale, like \"C minor\", \"F# dorian\", \"Am\""
        )
    };
    let (_, c) = chars.next().ok_or_else(bad)?;
    if !matches!(c.to_ascii_uppercase(), 'A'..='G') {
        return Err(bad());
    }
    let mut end = c.len_utf8();
    for (i, ch) in chars {
        if matches!(ch, '#' | 'b' | '♯' | '♭')
            && !t[end..].to_ascii_lowercase().starts_with("blues")
        {
            end = i + ch.len_utf8();
        } else {
            break;
        }
    }
    let tonic = pitch::pitch_class(&t[..end]).ok_or_else(bad)?;
    let rest = t[end..].trim();
    let scale = if rest.is_empty() {
        scale("major").unwrap()
    } else {
        scale(rest).ok_or_else(|| {
            format!(
                "unknown scale {rest:?}; scales: {}",
                SCALES.iter().map(|s| s.name).collect::<Vec<_>>().join(", ")
            )
        })?
    };
    Ok(Key { tonic, scale })
}

/// Major and minor keys ranked by how well a pitch-class histogram fits them (Krumhansl-Kessler
/// profiles, correlation). Best first, with the correlation (-1..1).
pub fn detect_key(hist: &[f64; 12]) -> Vec<(Key, f64)> {
    const MAJOR: [f64; 12] = [
        6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88,
    ];
    const MINOR: [f64; 12] = [
        6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17,
    ];
    let corr = |profile: &[f64; 12], tonic: usize| {
        let x: Vec<f64> = (0..12).map(|i| hist[(i + tonic) % 12]).collect();
        let (mx, my) = (
            x.iter().sum::<f64>() / 12.0,
            profile.iter().sum::<f64>() / 12.0,
        );
        let (mut num, mut dx, mut dy) = (0.0, 0.0, 0.0);
        for i in 0..12 {
            num += (x[i] - mx) * (profile[i] - my);
            dx += (x[i] - mx).powi(2);
            dy += (profile[i] - my).powi(2);
        }
        if dx == 0.0 {
            0.0
        } else {
            num / (dx * dy).sqrt()
        }
    };
    let mut out = Vec::new();
    for t in 0..12 {
        out.push((
            Key {
                tonic: t as u8,
                scale: scale("major").unwrap(),
            },
            corr(&MAJOR, t),
        ));
        out.push((
            Key {
                tonic: t as u8,
                scale: scale("minor").unwrap(),
            },
            corr(&MINOR, t),
        ));
    }
    out.sort_by(|a, b| b.1.total_cmp(&a.1));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_and_degrees() {
        let k = parse_key("A minor").unwrap();
        assert_eq!(k.note_names(), ["A", "B", "C", "D", "E", "F", "G"]);
        assert_eq!(k.degree(0, 3), 57);
        assert_eq!(k.degree(7, 3), 69);
        assert_eq!(k.degree(-1, 3), 55);
        assert_eq!(parse_key("Am").unwrap(), k);
        assert_eq!(
            parse_key("C minor").unwrap().note_names(),
            ["C", "D", "Eb", "F", "G", "Ab", "Bb"]
        );
        assert_eq!(parse_key("E").unwrap().note_names()[2], "G#");
        assert_eq!(parse_key("Bb").unwrap().name(), "Bb major");
        assert_eq!(parse_key("F# dorian").unwrap().tonic, 6);
        assert_eq!(
            parse_key("Eb harmonic minor").unwrap().scale.name,
            "harmonic_minor"
        );
        assert!(parse_key("H major").is_err());
        let c = parse_key("C").unwrap();
        assert_eq!(c.snap(61), 60);
        assert_eq!(c.step(60, 2), 64);
        assert_eq!(c.step(61, 1), 63, "chromatic offset kept");
        assert_eq!(c.step(60, -1), 59);
    }

    #[test]
    fn detects_a_key_from_notes() {
        let mut h = [0.0; 12];
        for pc in [0, 2, 4, 5, 7, 9, 11, 0, 4, 7, 0] {
            h[pc] += 1.0;
        }
        assert_eq!(detect_key(&h)[0].0.name(), "C major");
    }
}
