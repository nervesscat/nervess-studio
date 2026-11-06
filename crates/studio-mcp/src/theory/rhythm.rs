//! Rhythm: genre drum patterns as step grids, humanise and quantise (with swing).

use studio_core::{Beats, NoteSpec};

/// A small deterministic random generator (xorshift), so results repeat for a seed.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    /// Uniform in 0..1.
    pub fn unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Roughly normal in -1..1 (a triangle from two uniforms), for natural-feeling jitter.
    pub fn jitter(&mut self) -> f64 {
        self.unit() + self.unit() - 1.0
    }
}

pub struct DrumPattern {
    pub genre: &'static str,
    pub aliases: &'static [&'static str],
    /// A typical tempo for the genre.
    pub bpm: f64,
    /// Swing the genre usually wants (0 straight .. 1 hard).
    pub swing: f64,
    /// One 4/4 bar of 16th steps per drum (names as in `notation::drum_pitch`).
    pub rows: &'static [(&'static str, &'static str)],
    /// Replaces rows in the last bar of a phrase when a fill is asked for.
    pub fill: &'static [(&'static str, &'static str)],
}

pub static DRUMS: &[DrumPattern] = &[
    DrumPattern {
        genre: "house",
        aliases: &["four_on_the_floor", "deep_house", "edm"],
        bpm: 124.0,
        swing: 0.1,
        rows: &[
            ("kick", "x...x...x...x..."),
            ("clap", "....x.......x..."),
            ("open_hat", "..x...x...x...x."),
            ("hat", ".o.o.o.o.o.o.o.o"),
        ],
        fill: &[("clap", "....x.......x.xX"), ("snare", "............ooxX")],
    },
    DrumPattern {
        genre: "techno",
        aliases: &["minimal"],
        bpm: 130.0,
        swing: 0.0,
        rows: &[
            ("kick", "x...x...x...x..."),
            ("hat", "..x...x...x...x."),
            ("clap", "....x.......x..."),
            ("rim", "...o..o....o..o."),
            ("ride", "x.x.x.x.x.x.x.x."),
        ],
        fill: &[("kick", "x...x...x...xxxx"), ("clap", "....x.......xxXX")],
    },
    DrumPattern {
        genre: "hiphop",
        aliases: &["boombap", "boom_bap", "hip_hop", "rap"],
        bpm: 90.0,
        swing: 0.35,
        rows: &[
            ("kick", "x......x..x....."),
            ("snare", "....x.......x..."),
            ("hat", "x.x.x.x.x.x.x.x."),
        ],
        fill: &[("snare", "....x.......x.xo"), ("kick", "x......x..x..x..")],
    },
    DrumPattern {
        genre: "trap",
        aliases: &["drill"],
        bpm: 140.0,
        swing: 0.0,
        rows: &[
            ("kick", "x......x..x....."),
            ("snare", "........x......."),
            ("hat", "x.x.x.x.x.xxx.x."),
            ("open_hat", "..............x."),
        ],
        fill: &[("hat", "x.x.x.x.xxxxXxXx"), ("snare", "........x.....xx")],
    },
    DrumPattern {
        genre: "dnb",
        aliases: &["drum_and_bass", "drum_n_bass", "jungle", "liquid"],
        bpm: 174.0,
        swing: 0.0,
        rows: &[
            ("kick", "x.........x....."),
            ("snare", "....x.......x..."),
            ("hat", "x.x.x.x.x.x.x.x."),
            ("open_hat", "..............x."),
        ],
        fill: &[("snare", "....x.....o.x.xx")],
    },
    DrumPattern {
        genre: "breakbeat",
        aliases: &["breaks", "amen", "big_beat"],
        bpm: 130.0,
        swing: 0.1,
        rows: &[
            ("kick", "x.x.......xx...."),
            ("snare", "....x..o.o..x..o"),
            ("hat", "x.x.x.x.x.x.x.x."),
        ],
        fill: &[("snare", "....x..o.o..xxXX")],
    },
    DrumPattern {
        genre: "rock",
        aliases: &["pop_rock", "backbeat"],
        bpm: 120.0,
        swing: 0.0,
        rows: &[
            ("kick", "x.......x.x....."),
            ("snare", "....x.......x..."),
            ("hat", "x.x.x.x.x.x.x.x."),
        ],
        fill: &[
            ("snare", "....x...xxxx...."),
            ("high_tom", "............xx.."),
            ("low_tom", "..............xX"),
            ("hat", "x.x.x.x........."),
        ],
    },
    DrumPattern {
        genre: "disco",
        aliases: &["nu_disco", "funky_house"],
        bpm: 118.0,
        swing: 0.05,
        rows: &[
            ("kick", "x...x...x...x..."),
            ("snare", "....x.......x..."),
            ("open_hat", "..x...x...x...x."),
            ("hat", "x.o.x.o.x.o.x.o."),
        ],
        fill: &[("snare", "....x.......xxXX")],
    },
    DrumPattern {
        genre: "funk",
        aliases: &["soul"],
        bpm: 100.0,
        swing: 0.2,
        rows: &[
            ("kick", "x.........x..x.."),
            ("snare", "....x..o.o..x..o"),
            ("hat", "xoxoxoxoxoxoxoxo"),
        ],
        fill: &[("snare", "....x..o.o..xoxX")],
    },
    DrumPattern {
        genre: "reggaeton",
        aliases: &["dembow", "latin"],
        bpm: 95.0,
        swing: 0.0,
        rows: &[
            ("kick", "x...x...x...x..."),
            ("snare", "...x..x....x..x."),
            ("hat", "x.x.x.x.x.x.x.x."),
        ],
        fill: &[("snare", "...x..x....xxxxX")],
    },
    DrumPattern {
        genre: "garage",
        aliases: &["uk_garage", "2step", "two_step"],
        bpm: 132.0,
        swing: 0.5,
        rows: &[
            ("kick", "x.........x....."),
            ("snare", "....x.......x..."),
            ("hat", ".x.x.x.x.x.x.x.x"),
            ("rim", ".......o......o."),
        ],
        fill: &[("snare", "....x.......x.xx")],
    },
    DrumPattern {
        genre: "lofi",
        aliases: &["lo_fi", "chillhop"],
        bpm: 80.0,
        swing: 0.5,
        rows: &[
            ("kick", "x......x.xx....."),
            ("snare", "....x.......x..."),
            ("hat", "x.o.x.o.x.o.x.oo"),
        ],
        fill: &[("snare", "....x.......x..o")],
    },
    DrumPattern {
        genre: "synthwave",
        aliases: &["80s", "retrowave", "outrun"],
        bpm: 100.0,
        swing: 0.0,
        rows: &[
            ("kick", "x...x...x...x..."),
            ("snare", "....X.......X..."),
            ("hat", "x.x.x.x.x.x.x.x."),
        ],
        fill: &[
            ("snare", "....X.......XxxX"),
            ("low_tom", "........xx......"),
        ],
    },
    DrumPattern {
        genre: "dubstep",
        aliases: &["halftime", "half_time", "riddim"],
        bpm: 140.0,
        swing: 0.0,
        rows: &[
            ("kick", "x..........x...."),
            ("snare", "........X......."),
            ("hat", "x.x.x.x.x.x.x.x."),
        ],
        fill: &[("snare", "........X...xxXX")],
    },
    DrumPattern {
        genre: "afrobeats",
        aliases: &["afro", "afrobeat", "amapiano"],
        bpm: 108.0,
        swing: 0.15,
        rows: &[
            ("kick", "x..x..x...x..x.."),
            ("rim", "...x..x....x..x."),
            ("shaker", "oxoxoxoxoxoxoxox"),
            ("hat", "..x...x...x...x."),
        ],
        fill: &[("rim", "...x..x....xxxxx")],
    },
];

pub fn drum_pattern(genre: &str) -> Result<&'static DrumPattern, String> {
    let g = genre
        .trim()
        .to_ascii_lowercase()
        .replace([' ', '-', '&'], "_");
    DRUMS
        .iter()
        .find(|d| d.genre == g || d.aliases.contains(&g.as_str()))
        .ok_or_else(|| {
            format!(
                "no drum pattern for {genre:?}; genres: {}",
                DRUMS.iter().map(|d| d.genre).collect::<Vec<_>>().join(", ")
            )
        })
}

/// Rows of a drum pattern for `bars` bars of `steps_per_bar` 16ths, the last bar of every
/// `phrase` bars with the fill (when `fill`).
pub fn drum_rows(
    p: &DrumPattern,
    bars: usize,
    steps_per_bar: usize,
    fill: bool,
    phrase: usize,
) -> Vec<(&'static str, String)> {
    let mut names: Vec<&'static str> = p.rows.iter().map(|r| r.0).collect();
    if fill {
        for (n, _) in p.fill {
            if !names.contains(n) {
                names.push(n);
            }
        }
    }
    // Bars longer or shorter than 16 steps (other time signatures) wrap the 4/4 pattern.
    let bar_of = |steps: &str| -> String {
        let s: Vec<char> = steps.chars().collect();
        (0..steps_per_bar)
            .map(|i| s.get(i % s.len().max(1)).copied().unwrap_or('.'))
            .collect()
    };
    names
        .into_iter()
        .map(|name| {
            let base = p.rows.iter().find(|r| r.0 == name).map_or("", |r| r.1);
            let filled = p.fill.iter().find(|r| r.0 == name).map(|r| r.1);
            let mut out = String::new();
            for b in 0..bars {
                let is_fill = fill && (b + 1) % phrase.max(1) == 0;
                let steps = match (is_fill, filled) {
                    (true, Some(f)) => f,
                    _ if base.is_empty() => "................",
                    _ => base,
                };
                out.push_str(&bar_of(steps));
            }
            (name, out)
        })
        .collect()
}

/// Shifts notes by small random amounts: `timing` beats at most (±), `velocity` at most (±),
/// deterministic for a `seed`. Starts stay at or after 0.
pub fn humanize(notes: &mut [NoteSpec], timing: f64, velocity: f64, seed: u64) {
    let mut rng = Rng::new(seed);
    for n in notes.iter_mut() {
        n.start = (n.start + rng.jitter() * timing).max(0.0);
        n.velocity = (n.velocity as f64 + rng.jitter() * velocity).clamp(0.05, 1.0) as f32;
    }
}

/// Moves note starts toward a `grid` (beats) by `strength` (0..1), with `swing` (0 straight .. 1:
/// every second grid step pushed late by half a step) and optionally the note ends too.
pub fn quantize(notes: &mut [NoteSpec], grid: Beats, strength: f64, swing: f64, ends: bool) {
    let target = |t: f64| {
        let i = (t / grid).round();
        let mut q = i * grid;
        if (i as i64).rem_euclid(2) == 1 {
            q += swing * 0.5 * grid;
        }
        q
    };
    for n in notes.iter_mut() {
        let end = n.start + n.length;
        let s = n.start + (target(n.start) - n.start) * strength;
        n.start = s.max(0.0);
        if ends {
            let e = end + (target(end) - end) * strength;
            n.length = (e - n.start).max(grid * 0.25);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(start: f64) -> NoteSpec {
        NoteSpec {
            pitch: 60,
            start,
            length: 0.2,
            velocity: 0.8,
        }
    }

    #[test]
    fn quantise_swing_and_humanise() {
        let mut n = vec![note(0.1), note(0.27), note(0.49)];
        quantize(&mut n, 0.25, 1.0, 0.0, false);
        assert_eq!(
            n.iter().map(|n| n.start).collect::<Vec<_>>(),
            vec![0.0, 0.25, 0.5]
        );
        quantize(&mut n, 0.25, 1.0, 1.0, false);
        assert_eq!(n[1].start, 0.375, "the off step swings late");
        let mut half = vec![note(0.1)];
        quantize(&mut half, 0.25, 0.5, 0.0, false);
        assert!((half[0].start - 0.05).abs() < 1e-9);
        let mut h = vec![note(1.0); 8];
        humanize(&mut h, 0.02, 0.1, 7);
        assert!(h
            .iter()
            .all(|n| (n.start - 1.0).abs() <= 0.02 && n.velocity <= 1.0));
        assert!(h.iter().any(|n| n.start != 1.0));
        let mut h2 = vec![note(1.0); 8];
        humanize(&mut h2, 0.02, 0.1, 7);
        assert_eq!(h, h2, "same seed, same result");
    }

    #[test]
    fn drum_rows_with_fills() {
        let p = drum_pattern("Boom Bap").unwrap();
        let rows = drum_rows(p, 4, 16, true, 4);
        let snare = &rows.iter().find(|r| r.0 == "snare").unwrap().1;
        assert_eq!(snare.len(), 64);
        assert_eq!(&snare[48..], "....x.......x.xo");
        assert!(drum_pattern("polka").is_err());
        for d in DRUMS {
            for (name, row) in d.rows.iter().chain(d.fill) {
                assert!(crate::notation::drum_pitch(name).is_some(), "{name}");
                assert_eq!(row.len(), 16, "{} {name}", d.genre);
            }
        }
    }
}
