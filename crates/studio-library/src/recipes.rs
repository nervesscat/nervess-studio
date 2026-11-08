//! What the built-in library holds and how each sample is made from the studio's own devices.
//! Everything here is generated, so the library carries no third-party audio and no licence.

use crate::render::{self, Audio, Hit, RATE};

/// One sample to make.
pub struct Recipe {
    /// Path under the library folder, without the extension.
    pub path: String,
    pub name: String,
    pub category: &'static str,
    pub tags: Vec<String>,
    pub bpm: Option<f64>,
    pub key: Option<String>,
    /// Loops are cut to a whole number of bars and folded so they repeat seamlessly.
    pub is_loop: bool,
    pub kit: Option<String>,
    pub make: Box<dyn Fn() -> Audio + Send + Sync>,
}

/// A drum kit: an instrument preset whose hits become a folder of one-shots.
pub struct KitSpec {
    pub name: &'static str,
    pub kind: &'static str,
    pub preset: &'static str,
    pub tags: &'static [&'static str],
}

pub const KITS: &[KitSpec] = &[
    KitSpec {
        name: "808 Classic",
        kind: "synth.drums",
        preset: "808 Classic",
        tags: &["808", "analog", "classic"],
    },
    KitSpec {
        name: "808 Trap",
        kind: "synth.drums",
        preset: "808 Trap",
        tags: &["808", "trap", "hip-hop"],
    },
    KitSpec {
        name: "808 Boom Bap",
        kind: "synth.drums",
        preset: "Boom Bap 808",
        tags: &["808", "boom-bap", "hip-hop"],
    },
    KitSpec {
        name: "909 House",
        kind: "synth.drums",
        preset: "909 House",
        tags: &["909", "house", "analog"],
    },
    KitSpec {
        name: "909 Techno",
        kind: "synth.drums",
        preset: "909 Techno",
        tags: &["909", "techno", "analog"],
    },
    KitSpec {
        name: "707 Dance",
        kind: "synth.drumkit",
        preset: "707 Dance",
        tags: &["707", "dance", "pcm", "80s"],
    },
    KitSpec {
        name: "LM-1 Classic",
        kind: "synth.drumkit",
        preset: "LM-1 Classic",
        tags: &["lm-1", "linn", "pcm", "80s"],
    },
    KitSpec {
        name: "Linn Funk",
        kind: "synth.drumkit",
        preset: "Linn Funk",
        tags: &["linn", "funk", "pcm", "80s"],
    },
    KitSpec {
        name: "Lo-Fi Crunch",
        kind: "synth.drumkit",
        preset: "Lo-Fi Crunch",
        tags: &["lofi", "crunchy", "pcm"],
    },
    KitSpec {
        name: "Latin Perc",
        kind: "synth.drumkit",
        preset: "Latin Perc",
        tags: &["percussion", "latin"],
    },
    KitSpec {
        name: "Miami Bass",
        kind: "synth.drums",
        preset: "Miami Bass",
        tags: &["808", "miami", "electro", "booty"],
    },
    KitSpec {
        name: "Industrial",
        kind: "synth.drums",
        preset: "Industrial",
        tags: &["industrial", "ebm", "distorted", "dark"],
    },
    KitSpec {
        name: "Tight Breaks",
        kind: "synth.drums",
        preset: "Tight Breaks",
        tags: &["breaks", "jungle", "dnb", "tight"],
    },
    KitSpec {
        name: "909 Garage",
        kind: "synth.drums",
        preset: "909 Garage",
        tags: &["909", "garage", "2-step", "uk"],
    },
    KitSpec {
        name: "Gated 80s",
        kind: "synth.drumkit",
        preset: "Gated 80s",
        tags: &["80s", "gated", "big", "pcm"],
    },
    KitSpec {
        name: "Dungeon 4-Bit",
        kind: "synth.drumkit",
        preset: "Dungeon 4-Bit",
        tags: &["8-bit", "chip", "lofi", "game"],
    },
];

/// The hits taken from each kit: GM note, part name, the drum sampler pad it fills, length.
const HITS: &[(u8, &str, u8, f64)] = &[
    (36, "Kick", 1, 0.2),
    (37, "Rim", 2, 0.1),
    (38, "Snare", 3, 0.2),
    (39, "Clap", 4, 0.2),
    (64, "Conga Low", 5, 0.2),
    (41, "Low Tom", 6, 0.3),
    (42, "Closed Hat", 7, 0.05),
    (56, "Cowbell", 8, 0.2),
    (70, "Shaker", 9, 0.1),
    (45, "Mid Tom", 10, 0.3),
    (46, "Open Hat", 11, 0.5),
    (54, "Tambourine", 12, 0.2),
    (48, "High Tom", 13, 0.3),
    (49, "Crash", 14, 1.5),
    (63, "Conga High", 15, 0.2),
    (51, "Ride", 16, 1.0),
];

fn tags(base: &[&str], more: &[&str]) -> Vec<String> {
    base.iter().chain(more).map(|t| t.to_string()).collect()
}

fn part_tags(part: &str) -> Vec<&'static str> {
    let p = part.to_lowercase();
    let mut t: Vec<&'static str> = Vec::new();
    for (word, tag) in [
        ("kick", "kick"),
        ("snare", "snare"),
        ("clap", "clap"),
        ("rim", "rim"),
        ("hat", "hat"),
        ("open", "open"),
        ("closed", "closed"),
        ("tom", "tom"),
        ("crash", "cymbal"),
        ("ride", "cymbal"),
        ("crash", "crash"),
        ("ride", "ride"),
        ("cowbell", "cowbell"),
        ("conga", "conga"),
        ("shaker", "shaker"),
        ("tambourine", "tambourine"),
    ] {
        if p.contains(word) && !t.contains(&tag) {
            t.push(tag);
        }
    }
    if ["conga", "shaker", "tambourine", "cowbell"]
        .iter()
        .any(|w| p.contains(w))
    {
        t.push("percussion");
    }
    t
}

/// A single drum hit, trimmed and levelled; silent if the kit has no such sound.
fn hit(kind: &str, preset: &str, note: u8, len: f64) -> Audio {
    let Some(mut inst) = render::instrument(kind, Some(preset), 120.0) else {
        return Audio::default();
    };
    let mut a = render::play(
        inst.as_mut(),
        &[Hit::new(0.0, note, 0.9, len)],
        3.0,
        |_, _| {},
    );
    if a.peak() < 1e-4 {
        return Audio::default();
    }
    render::trim_tail(&mut a, 60.0);
    render::normalize(&mut a, -1.0);
    a
}

/// Hits from 16-step patterns over `bars` bars: `x` accent, `o` ghost, anything else rests.
/// Patterns longer than 16 steps run across bars. `swing` (0..0.5) delays the off-16ths.
fn steps(parts: &[(&str, u8)], bars: usize, bpm: f64, swing: f64) -> Vec<Hit> {
    let step = 60.0 / bpm / 4.0;
    let mut hits = Vec::new();
    for (pattern, note) in parts {
        let p: Vec<char> = pattern.chars().filter(|c| !c.is_whitespace()).collect();
        if p.is_empty() {
            continue;
        }
        for i in 0..bars * 16 {
            let vel = match p[i % p.len()] {
                'x' => 0.95,
                'o' => 0.5,
                _ => continue,
            };
            let at = (i as f64 + if i % 2 == 1 { swing } else { 0.0 }) * step;
            hits.push(Hit::new(at, *note, vel, step * 0.9));
        }
    }
    hits
}

/// Renders `hits` for `bars` bars of 4/4 at `bpm` as a seamless loop.
fn loop_of(
    kind: &str,
    preset: &str,
    bpm: f64,
    bars: usize,
    hits: &[Hit],
    chain: &[(&str, &[(&str, f32)])],
) -> Audio {
    let Some(mut inst) = render::instrument(kind, Some(preset), bpm) else {
        return Audio::default();
    };
    let seconds = bars as f64 * 4.0 * 60.0 / bpm;
    // One more bar so tails ring on, folded back to the start.
    let mut a = render::play(inst.as_mut(), hits, seconds + 4.0 * 60.0 / bpm, |_, _| {});
    let mut fx: Vec<_> = chain
        .iter()
        .filter_map(|(k, p)| render::effect(k, p, bpm))
        .collect();
    render::process(&mut a, &mut fx, |_, _| {});
    render::fold_loop(&mut a, (seconds * RATE as f64).round() as usize);
    render::normalize(&mut a, -1.0);
    a
}

/// A pitched one-shot: `notes` held for `hold` seconds, up to `max` seconds of tail.
fn oneshot(kind: &str, preset: &str, notes: &[u8], hold: f64, max: f64) -> Audio {
    let Some(mut inst) = render::instrument(kind, Some(preset), 120.0) else {
        return Audio::default();
    };
    let hits: Vec<Hit> = notes
        .iter()
        .map(|&n| Hit::new(0.0, n, 0.85, hold))
        .collect();
    let mut a = render::play(inst.as_mut(), &hits, max, |_, _| {});
    render::trim_tail(&mut a, 60.0);
    render::fade_out(&mut a, 0.02);
    render::normalize(&mut a, -1.0);
    a
}

/// Seconds per beat.
fn beat(bpm: f64) -> f64 {
    60.0 / bpm
}

/// A melodic line: (step in 16ths, length in 16ths, MIDI note).
fn line(bpm: f64, notes: &[(f64, f64, u8)]) -> Vec<Hit> {
    let s = beat(bpm) / 4.0;
    notes
        .iter()
        .map(|&(at, len, n)| Hit::new(at * s, n, 0.85, len * s))
        .collect()
}

/// Chords: (beat, beats long, notes).
fn chords(bpm: f64, cs: &[(f64, f64, &[u8])]) -> Vec<Hit> {
    let b = beat(bpm);
    cs.iter()
        .flat_map(|&(at, len, ns)| {
            ns.iter()
                .map(move |&n| Hit::new(at * b, n, 0.75, len * b * 0.95))
        })
        .collect()
}

/// A swept noise or synth riser over `bars` bars at `bpm`: the filter opens exponentially from
/// `lo` to `hi` Hz while the level swells, into a plate.
fn riser(kind: &str, preset: &str, notes: &[u8], bpm: f64, bars: usize, lo: f32, hi: f32) -> Audio {
    let Some(mut inst) = render::instrument(kind, Some(preset), bpm) else {
        return Audio::default();
    };
    let seconds = bars as f64 * 4.0 * beat(bpm);
    let hits: Vec<Hit> = notes
        .iter()
        .map(|&n| Hit::new(0.0, n, 0.9, seconds))
        .collect();
    let mut a = render::play(inst.as_mut(), &hits, seconds, |_, _| {});
    let mut fx: Vec<_> = [
        render::effect("fx.filter", &[("cutoff", lo), ("resonance", 0.45)], bpm),
        render::effect("fx.plate", &[("mix", 0.3), ("decay", 3.0)], bpm),
    ]
    .into_iter()
    .flatten()
    .collect();
    render::process(&mut a, &mut fx, |chain, t| {
        let x = (t / seconds).clamp(0.0, 1.0) as f32;
        chain[0].set_param("cutoff", lo * (hi / lo).powf(x * x));
    });
    // The swell: quiet to full, ending on the downbeat.
    let n = a.len();
    for i in 0..n {
        let g = (i as f32 / n as f32).powf(1.6);
        a.left[i] *= g;
        a.right[i] *= g;
    }
    render::normalize(&mut a, -1.0);
    a
}

/// An impact: a long kick under a crash, into a big hall.
fn impact(kit: &str, preset: &str, decay: f32) -> Audio {
    let Some(mut inst) = render::instrument(kit, Some(preset), 120.0) else {
        return Audio::default();
    };
    let hits = [Hit::new(0.0, 36, 1.0, 0.5), Hit::new(0.0, 49, 1.0, 1.0)];
    let mut a = render::play(inst.as_mut(), &hits, decay as f64 + 2.0, |_, _| {});
    let mut fx: Vec<_> = render::effect(
        "fx.hall",
        &[("mix", 0.45), ("decay", decay), ("size", 0.9)],
        120.0,
    )
    .into_iter()
    .collect();
    render::process(&mut a, &mut fx, |_, _| {});
    render::trim_tail(&mut a, 54.0);
    render::fade_out(&mut a, 0.3);
    render::normalize(&mut a, -1.0);
    a
}

/// A pitch drop: overlapping notes on a gliding mono synth from `from` down to `to`.
fn drop(kind: &str, preset: &str, from: u8, to: u8, seconds: f64) -> Audio {
    let Some(mut inst) = render::instrument(kind, Some(preset), 120.0) else {
        return Audio::default();
    };
    inst.set_param("slide", 1.0);
    inst.set_param("slide_time", 0.5);
    let hits = [
        Hit::new(0.0, from, 1.0, 0.3),
        Hit::new(0.05, to, 1.0, seconds),
    ];
    let mut a = render::play(inst.as_mut(), &hits, seconds + 0.5, |_, _| {});
    render::trim_tail(&mut a, 60.0);
    render::fade_out(&mut a, 0.1);
    render::normalize(&mut a, -1.0);
    a
}

/// The drum loops: kit, tempo, style and its patterns (part pattern, note).
type DrumLoop = (
    &'static str,
    f64,
    &'static str,
    f64,
    &'static [(&'static str, u8)],
);

const DRUM_LOOPS: &[DrumLoop] = &[
    (
        "808 Trap",
        140.0,
        "Trap",
        0.0,
        &[
            ("x.........x..... x......x..x.....", 36),
            ("........x...............x.......", 38),
            ("x.x.x.x.x.x.xxxx x.x.x.x.x.xxx.x", 42),
        ],
    ),
    (
        "808 Boom Bap",
        90.0,
        "Boom Bap",
        0.12,
        &[
            ("x......x..x..... x.x....x..x.....", 36),
            ("....x.......x...", 38),
            ("x.x.x.x.x.x.x.x.", 42),
        ],
    ),
    (
        "808 Classic",
        110.0,
        "Electro",
        0.0,
        &[
            ("x.....x...x..... x.....x.x.x.....", 36),
            ("....x.......x...", 38),
            ("..x...x...x...x.", 42),
            ("...........x....", 56),
        ],
    ),
    (
        "909 House",
        124.0,
        "House",
        0.08,
        &[
            ("x...x...x...x...", 36),
            ("....x.......x...", 39),
            ("..x...x...x...x.", 46),
            ("xoxoxoxoxoxoxoxo", 42),
        ],
    ),
    (
        "909 House",
        128.0,
        "House",
        0.0,
        &[
            ("x...x...x...x...", 36),
            ("....x.......x...", 39),
            ("..x...x...x...x.", 46),
            ("x.x.x.x.x.x.x.x.", 42),
        ],
    ),
    (
        "909 Techno",
        132.0,
        "Techno",
        0.0,
        &[
            ("x...x...x...x...", 36),
            ("..x...x...x...x.", 42),
            ("x.x.x.x.x.x.x.x.", 51),
            ("...x..x....x..x.", 37),
        ],
    ),
    (
        "707 Dance",
        120.0,
        "Dance",
        0.0,
        &[
            ("x...x...x...x...", 36),
            ("....x.......x...", 38),
            ("x.x.x.x.x.x.x.x.", 42),
            ("..x.......x.....", 56),
        ],
    ),
    (
        "Linn Funk",
        100.0,
        "Funk",
        0.1,
        &[
            ("x.....x...x..x.. x..x..x...x.....", 36),
            ("....x..o.o..x..o", 38),
            ("xxxxxxxxxxxxxxxx", 42),
        ],
    ),
    (
        "LM-1 Classic",
        116.0,
        "Synth Pop",
        0.0,
        &[
            ("x.......x.x..... x.......x.......", 36),
            ("....x.......x...", 38),
            ("x.x.x.x.x.x.x.x.", 42),
            ("............xxxx ................", 41),
        ],
    ),
    (
        "Lo-Fi Crunch",
        85.0,
        "Lo-Fi",
        0.15,
        &[
            ("x.......x.x..... x..x....x......", 36),
            ("....x.......x...", 38),
            ("x.xox.x.x.xox.x.", 42),
        ],
    ),
    (
        "Latin Perc",
        110.0,
        "Latin",
        0.05,
        &[
            ("x..x..x...x..x..", 64),
            ("..x...x.x...x.x.", 63),
            ("xoxoxoxoxoxoxoxo", 70),
            ("x...x...x...x...", 56),
        ],
    ),
    // Drum & bass and jungle: the two-step kick/snare with ghost notes, and a busier break.
    (
        "Tight Breaks",
        170.0,
        "DnB",
        0.0,
        &[
            ("x.........x..... ..x.......x.....", 36),
            ("....x.......x... ....x..o....x..o", 38),
            ("x.x.x.x.x.x.x.x.", 42),
        ],
    ),
    (
        "Tight Breaks",
        174.0,
        "Jungle",
        0.04,
        &[
            ("x.........x..x.. ..x.......x.....", 36),
            ("....x..o.o..x..o .o..x..o....x.oo", 38),
            ("x.xxx.x.x.xxx.x.", 42),
            ("x...............", 49),
        ],
    ),
    (
        "909 Garage",
        132.0,
        "Garage",
        0.18,
        &[
            ("x.....x...x..... x......x..x.....", 36),
            ("....x.......x...", 38),
            ("..x...x...x...x.", 46),
            ("x.x.x.x.x.x.x.x.", 42),
        ],
    ),
    (
        "Miami Bass",
        130.0,
        "Miami Bass",
        0.0,
        &[
            ("x.....x.x....... x.....x...x.x...", 36),
            ("....x.......x...", 39),
            ("x.x.x.x.x.x.x.x.", 42),
            ("..........x.....", 56),
        ],
    ),
    (
        "Industrial",
        140.0,
        "Industrial",
        0.0,
        &[
            ("x...x...x...x...", 36),
            ("....x.......x..x", 38),
            ("..x...x...x...x.", 42),
            ("x..x..x...x..x..", 37),
        ],
    ),
    (
        "Gated 80s",
        100.0,
        "Power Ballad",
        0.0,
        &[
            ("x.......x.x..... x.......x.......", 36),
            ("....x.......x...", 38),
            ("x.x.x.x.x.x.x.x.", 42),
            ("................ ............xxxx", 45),
        ],
    ),
    (
        "Dungeon 4-Bit",
        150.0,
        "Chiptune",
        0.0,
        &[
            ("x.......x.x.....", 36),
            ("....x.......x...", 38),
            ("x.x.x.x.x.x.x.x.", 42),
        ],
    ),
];

/// Every sample of the library, in order. `slug` makes file names.
pub fn all() -> Vec<Recipe> {
    let mut out = Vec::new();

    // Kits: one folder per kit, files numbered by drum sampler pad so the folder loads as a kit.
    for kit in KITS {
        for &(note, part, pad, len) in HITS {
            let (kind, preset) = (kit.kind, kit.preset);
            let mut t = tags(&["drums", "one-shot"], kit.tags);
            t.extend(part_tags(part).into_iter().map(String::from));
            out.push(Recipe {
                path: format!("Drums/{}/{pad:02} {part}", kit.name),
                name: format!("{} {part}", kit.name),
                category: if part_tags(part).contains(&"percussion") {
                    "Percussion"
                } else {
                    "Drums"
                },
                tags: t,
                bpm: None,
                key: None,
                is_loop: false,
                kit: Some(kit.name.to_string()),
                make: Box::new(move || hit(kind, preset, note, len)),
            });
        }
    }

    for &(kit_name, bpm, style, swing, parts) in DRUM_LOOPS {
        let kit = KITS
            .iter()
            .find(|k| k.name == kit_name)
            .expect("a known kit");
        let (kind, preset) = (kit.kind, kit.preset);
        let mut t = tags(&["loop", "drums", "beat"], kit.tags);
        t.push(style.to_lowercase());
        out.push(Recipe {
            path: format!("Loops/Drums/{style} {bpm:.0} BPM ({kit_name})"),
            name: format!("{style} Beat {bpm:.0}"),
            category: "Loops",
            tags: t,
            bpm: Some(bpm),
            key: None,
            is_loop: true,
            kit: Some(kit_name.to_string()),
            make: Box::new(move || {
                let hits = steps(parts, 2, bpm, swing);
                loop_of(kind, preset, bpm, 2, &hits, &[])
            }),
        });
    }

    // Musical loops, each in a key.
    type MusicLoop = (
        &'static str,
        &'static str,
        &'static str,
        f64,
        &'static str,
        usize,
        &'static [&'static str],
        fn(f64) -> Vec<Hit>,
    );
    const MUSIC: &[MusicLoop] = &[
        (
            "Acid Line",
            "synth.acid",
            "Classic Acid",
            128.0,
            "Am",
            2,
            &["bass", "acid", "303", "squelch"],
            |bpm| {
                line(
                    bpm,
                    &[
                        (0.0, 1.0, 45),
                        (2.0, 1.0, 45),
                        (3.0, 2.0, 57),
                        (6.0, 1.0, 45),
                        (7.0, 1.0, 48),
                        (8.0, 1.0, 45),
                        (10.0, 2.0, 52),
                        (12.0, 1.0, 45),
                        (14.0, 1.0, 55),
                        (16.0, 1.0, 45),
                        (18.0, 1.0, 45),
                        (19.0, 2.0, 57),
                        (22.0, 1.0, 43),
                        (24.0, 2.0, 45),
                        (27.0, 1.0, 60),
                        (28.0, 1.0, 57),
                        (30.0, 2.0, 52),
                    ],
                )
            },
        ),
        (
            "101 Bassline",
            "synth.sh101",
            "101 Bass",
            120.0,
            "Em",
            2,
            &["bass", "101", "mono", "analog"],
            |bpm| {
                line(
                    bpm,
                    &[
                        (0.0, 2.0, 40),
                        (3.0, 1.0, 40),
                        (4.0, 2.0, 52),
                        (6.0, 1.0, 40),
                        (8.0, 2.0, 43),
                        (11.0, 1.0, 45),
                        (12.0, 2.0, 47),
                        (14.0, 1.0, 40),
                        (16.0, 2.0, 40),
                        (19.0, 1.0, 40),
                        (20.0, 2.0, 52),
                        (22.0, 1.0, 50),
                        (24.0, 2.0, 47),
                        (27.0, 1.0, 45),
                        (28.0, 2.0, 43),
                        (30.0, 2.0, 38),
                    ],
                )
            },
        ),
        (
            "Detroit Stabs",
            "synth.prophet",
            "Detroit Chord",
            124.0,
            "Fm",
            2,
            &["chords", "stab", "detroit", "techno"],
            |bpm| {
                chords(
                    bpm,
                    &[
                        (0.0, 0.4, &[53, 56, 60, 63]),
                        (1.5, 0.4, &[53, 56, 60, 63]),
                        (3.0, 0.4, &[51, 55, 58, 61]),
                        (4.5, 0.4, &[49, 53, 56, 60]),
                        (6.0, 0.4, &[51, 55, 58, 61]),
                        (7.0, 0.4, &[53, 56, 60, 63]),
                    ],
                )
            },
        ),
        (
            "Pluck Arp",
            "synth.fm4",
            "Digital Pluck",
            110.0,
            "Dm",
            2,
            &["arp", "pluck", "fm", "melodic"],
            |bpm| {
                let pat = [
                    62u8, 65, 69, 74, 69, 65, 62, 65, 58, 62, 65, 70, 65, 62, 58, 62,
                ];
                let mut n = Vec::new();
                for bar in 0..2 {
                    for (i, &p) in pat.iter().enumerate() {
                        n.push((
                            (bar * 16 + i) as f64,
                            1.0,
                            if bar == 1 && i >= 8 { p + 2 } else { p },
                        ));
                    }
                }
                line(bpm, &n)
            },
        ),
        (
            "Synthwave Pad",
            "synth.strings",
            "Synthwave Pad",
            90.0,
            "Am",
            4,
            &["pad", "chords", "synthwave", "80s"],
            |bpm| {
                chords(
                    bpm,
                    &[
                        (0.0, 4.0, &[57, 60, 64]),
                        (4.0, 4.0, &[53, 57, 60]),
                        (8.0, 4.0, &[48, 52, 55, 60]),
                        (12.0, 4.0, &[55, 59, 62]),
                    ],
                )
            },
        ),
        (
            "Tine Keys",
            "synth.fm4",
            "Tine Piano",
            95.0,
            "Eb",
            2,
            &["keys", "chords", "electric piano", "fm"],
            |bpm| {
                chords(
                    bpm,
                    &[
                        (0.0, 1.5, &[51, 55, 58, 62]),
                        (2.0, 1.5, &[48, 51, 55, 58]),
                        (4.0, 1.5, &[44, 48, 51, 55]),
                        (6.0, 1.5, &[46, 50, 53, 56]),
                    ],
                )
            },
        ),
        (
            "Juno Bass",
            "synth.poly",
            "Juno Bass",
            122.0,
            "Gm",
            2,
            &["bass", "juno", "house", "analog"],
            |bpm| {
                line(
                    bpm,
                    &[
                        (0.0, 1.0, 43),
                        (2.0, 1.0, 43),
                        (4.0, 1.0, 55),
                        (6.0, 1.0, 43),
                        (8.0, 1.0, 46),
                        (10.0, 1.0, 48),
                        (12.0, 1.0, 43),
                        (14.0, 1.0, 50),
                        (16.0, 1.0, 43),
                        (18.0, 1.0, 43),
                        (20.0, 1.0, 55),
                        (22.0, 1.0, 43),
                        (24.0, 1.0, 41),
                        (26.0, 1.0, 41),
                        (28.0, 1.0, 53),
                        (30.0, 1.0, 41),
                    ],
                )
            },
        ),
        (
            "Chip Arp",
            "synth.chip",
            "Overworld Lead",
            140.0,
            "C",
            2,
            &["arp", "chip", "8-bit", "nes"],
            |bpm| {
                let pat = [
                    72u8, 76, 79, 84, 79, 76, 72, 76, 74, 77, 81, 86, 81, 77, 74, 77,
                ];
                let n: Vec<_> = (0..32)
                    .map(|i| (i as f64, 1.0, pat[i % 16] - if i >= 16 { 5 } else { 0 }))
                    .collect();
                line(bpm, &n)
            },
        ),
    ];
    for &(name, kind, preset, bpm, key, bars, more, notes) in MUSIC {
        let mut t = tags(&["loop", "melodic"], more);
        t.push(kind.trim_start_matches("synth.").to_string());
        out.push(Recipe {
            path: format!("Loops/Music/{name} {bpm:.0} BPM {key}"),
            name: format!("{name} {bpm:.0}"),
            category: "Loops",
            tags: t,
            bpm: Some(bpm),
            key: Some(key.to_string()),
            is_loop: true,
            kit: None,
            make: Box::new(move || {
                let fx: &[(&str, &[(&str, f32)])] = &[("fx.plate", &[("mix", 0.12)])];
                loop_of(kind, preset, bpm, bars, &notes(bpm), fx)
            }),
        });
    }

    // Pitched one-shots, rooted at C (or as named).
    type Shot = (
        &'static str,
        &'static str,
        &'static str,
        &'static str,
        &'static [u8],
        &'static str,
        &'static [&'static str],
    );
    const SHOTS: &[Shot] = &[
        (
            "Bass",
            "Sub Bass C",
            "synth.basic",
            "Sine Sub Bass",
            &[36],
            "C",
            &["bass", "sub", "sine"],
        ),
        (
            "Bass",
            "Rubber Bass C",
            "synth.acid",
            "Rubber Bass",
            &[36],
            "C",
            &["bass", "acid", "303"],
        ),
        (
            "Bass",
            "Thunder Bass C",
            "synth.memorymoog",
            "Mono Thunder Bass",
            &[36],
            "C",
            &["bass", "moog", "analog"],
        ),
        (
            "Bass",
            "Slap Bass C",
            "synth.fm4",
            "Slap Bass",
            &[36],
            "C",
            &["bass", "fm", "slap"],
        ),
        (
            "Bass",
            "Wave Bass C",
            "synth.wave",
            "Wave Bass",
            &[36],
            "C",
            &["bass", "wavetable", "digital"],
        ),
        (
            "Stabs",
            "House Stab Cm",
            "synth.poly",
            "House Stab",
            &[60, 63, 67, 70],
            "Cm",
            &["stab", "chord", "house"],
        ),
        (
            "Stabs",
            "Brass Stab C",
            "synth.prophet",
            "Prophet Brass",
            &[60, 64, 67],
            "C",
            &["stab", "brass", "chord"],
        ),
        (
            "Stabs",
            "String Stab Cm",
            "synth.strings",
            "Staccato Stabs",
            &[60, 63, 67],
            "Cm",
            &["stab", "strings", "chord"],
        ),
        (
            "Stabs",
            "Organ Hit C",
            "synth.poly",
            "Square Organ",
            &[48, 60, 64, 67],
            "C",
            &["stab", "organ", "chord", "house"],
        ),
        (
            "Keys",
            "Tine Piano C",
            "synth.fm4",
            "Tine Piano",
            &[60],
            "C",
            &["keys", "electric piano", "fm"],
        ),
        (
            "Keys",
            "Glass Bell C",
            "synth.wave",
            "Glass Bells",
            &[72],
            "C",
            &["bell", "digital", "keys"],
        ),
        (
            "Keys",
            "Tubular Bell C",
            "synth.fm4",
            "Tubular Bells",
            &[60],
            "C",
            &["bell", "fm"],
        ),
        (
            "Leads",
            "Sync Lead C",
            "synth.prophet",
            "Sync Lead",
            &[60],
            "C",
            &["lead", "sync", "analog"],
        ),
        (
            "Leads",
            "Chip Lead C",
            "synth.chip",
            "Overworld Lead",
            &[72],
            "C",
            &["lead", "chip", "8-bit"],
        ),
        (
            "Pads",
            "Choir Pad Cm",
            "synth.poly",
            "Choir Pad",
            &[48, 55, 60, 63],
            "Cm",
            &["pad", "choir", "chord"],
        ),
        (
            "Pads",
            "Strings Pad C",
            "synth.strings",
            "Oxygene Strings",
            &[48, 55, 60, 64],
            "C",
            &["pad", "strings", "chord"],
        ),
    ];
    for &(cat, name, kind, preset, notes, key, more) in SHOTS {
        let hold = match cat {
            "Pads" => 2.0,
            "Bass" | "Keys" => 0.8,
            _ => 0.4,
        };
        let max = if cat == "Pads" { 5.0 } else { 3.0 };
        out.push(Recipe {
            path: format!("{cat}/{name}"),
            name: name.to_string(),
            category: if cat == "Leads" || cat == "Keys" || cat == "Pads" {
                "One-Shots"
            } else {
                cat
            },
            tags: tags(&["one-shot", "tonal"], more),
            bpm: None,
            key: Some(key.to_string()),
            is_loop: false,
            kit: None,
            make: Box::new(move || oneshot(kind, preset, notes, hold, max)),
        });
    }

    // Risers, downlifters, impacts and effects.
    let fx = |path: &str,
              name: &str,
              cat: &'static str,
              bpm: Option<f64>,
              key: Option<&str>,
              t: &[&str],
              make: Box<dyn Fn() -> Audio + Send + Sync>| Recipe {
        path: path.to_string(),
        name: name.to_string(),
        category: cat,
        tags: tags(&["fx"], t),
        bpm,
        key: key.map(String::from),
        is_loop: false,
        kit: None,
        make,
    };
    out.push(fx(
        "Risers/Noise Riser 4 Bars 128 BPM",
        "Noise Riser 128",
        "Risers",
        Some(128.0),
        None,
        &["riser", "noise", "build", "sweep"],
        Box::new(|| {
            riser(
                "synth.poly",
                "Wind Noise",
                &[48, 60],
                128.0,
                4,
                200.0,
                14_000.0,
            )
        }),
    ));
    out.push(fx(
        "Risers/Noise Riser 8 Bars 124 BPM",
        "Long Noise Riser 124",
        "Risers",
        Some(124.0),
        None,
        &["riser", "noise", "build", "sweep", "long"],
        Box::new(|| {
            riser(
                "synth.poly",
                "Wind Noise",
                &[48, 60],
                124.0,
                8,
                150.0,
                15_000.0,
            )
        }),
    ));
    out.push(fx(
        "Risers/Saw Riser 4 Bars 128 BPM Am",
        "Saw Riser 128",
        "Risers",
        Some(128.0),
        Some("Am"),
        &["riser", "saw", "build", "sweep", "tonal"],
        Box::new(|| {
            riser(
                "synth.basic",
                "Resonant Saw",
                &[45, 57, 60, 64],
                128.0,
                4,
                120.0,
                12_000.0,
            )
        }),
    ));
    out.push(fx(
        "Risers/Hoover Riser 2 Bars 140 BPM",
        "Hoover Riser 140",
        "Risers",
        Some(140.0),
        Some("C"),
        &["riser", "hoover", "rave", "build"],
        Box::new(|| riser("synth.poly", "Hoover", &[48, 60], 140.0, 2, 300.0, 16_000.0)),
    ));
    out.push(fx(
        "Risers/Noise Downlifter 2 Bars 128 BPM",
        "Noise Downlifter 128",
        "Risers",
        Some(128.0),
        None,
        &["downlifter", "noise", "sweep", "transition"],
        Box::new(|| {
            riser(
                "synth.poly",
                "Wind Noise",
                &[48, 60],
                128.0,
                2,
                200.0,
                14_000.0,
            )
            .reversed()
        }),
    ));
    out.push(fx(
        "Impacts/Boom Impact",
        "Boom Impact",
        "Impacts",
        None,
        None,
        &["impact", "boom", "hit", "cinematic"],
        Box::new(|| impact("synth.drums", "808 Classic", 5.0)),
    ));
    out.push(fx(
        "Impacts/909 Slam",
        "909 Slam",
        "Impacts",
        None,
        None,
        &["impact", "909", "hit", "drop"],
        Box::new(|| impact("synth.drums", "Big Room 909", 3.5)),
    ));
    out.push(fx(
        "Impacts/Reverse Crash",
        "Reverse Crash",
        "Impacts",
        None,
        None,
        &["reverse", "crash", "cymbal", "transition"],
        Box::new(|| hit("synth.drums", "909 House", 49, 1.5).reversed()),
    ));
    out.push(fx(
        "FX/Sub Drop",
        "Sub Drop",
        "FX",
        None,
        Some("C"),
        &["sub drop", "drop", "bass", "808"],
        Box::new(|| drop("synth.acid", "Deep Sub Line", 48, 24, 2.0)),
    ));
    out.push(fx(
        "FX/Siren Sweep",
        "Siren Sweep",
        "FX",
        None,
        None,
        &["siren", "sweep", "rave", "101"],
        Box::new(|| oneshot("synth.sh101", "Siren Sweep", &[60], 3.0, 4.0)),
    ));
    out.push(fx(
        "FX/Random Bleeps",
        "Random Bleeps",
        "FX",
        None,
        None,
        &["bleeps", "sci-fi", "101", "texture"],
        Box::new(|| oneshot("synth.sh101", "Random Bleeps", &[72], 2.0, 3.0)),
    ));
    out.push(fx(
        "FX/Laser Sweep",
        "Laser Sweep",
        "FX",
        None,
        None,
        &["laser", "sweep", "sync", "sci-fi"],
        Box::new(|| oneshot("synth.prophet", "Sync Sweep", &[60], 1.5, 3.0)),
    ));
    out.push(fx(
        "FX/Ring Bell Hit",
        "Ring Bell Hit",
        "FX",
        None,
        Some("C"),
        &["bell", "ring mod", "metallic", "hit"],
        Box::new(|| oneshot("synth.cs80", "Ring Bells", &[72], 0.5, 4.0)),
    ));
    out.push(fx(
        "FX/Zap",
        "Zap",
        "FX",
        None,
        None,
        &["zap", "laser", "chip", "8-bit"],
        Box::new(|| drop("synth.acid", "Short Pluck", 96, 36, 0.3)),
    ));
    for (path, name, kind, preset, note, t) in [
        (
            "FX/Chip Laser",
            "Chip Laser",
            "synth.chip",
            "Laser Zap",
            72u8,
            &["laser", "chip", "8-bit", "game"][..],
        ),
        (
            "FX/Chip Power-Up",
            "Chip Power-Up",
            "synth.chip",
            "Power-Up",
            72,
            &["power-up", "chip", "8-bit", "game"][..],
        ),
        (
            "FX/Game Coin",
            "Game Coin",
            "synth.gameboy",
            "Coin",
            84,
            &["coin", "game boy", "8-bit", "game"][..],
        ),
        (
            "FX/Game Sweep Zap",
            "Game Sweep Zap",
            "synth.gameboy",
            "Sweep Zap",
            72,
            &["zap", "sweep", "game boy", "8-bit"][..],
        ),
        (
            "FX/Metal Clank",
            "Metal Clank",
            "synth.chip",
            "Metal Clank",
            60,
            &["metal", "clank", "chip", "hit"][..],
        ),
    ] {
        out.push(fx(
            path,
            name,
            "FX",
            None,
            None,
            t,
            Box::new(move || oneshot(kind, preset, &[note], 0.5, 3.0)),
        ));
    }
    // Drum & bass bass loops in a key.
    out.push(Recipe {
        path: "Loops/Music/Growl Bass 174 BPM Em".into(),
        name: "Growl Bass 174".into(),
        category: "Loops",
        tags: tags(
            &["loop", "melodic"],
            &["bass", "dnb", "growl", "game boy", "gameboy"],
        ),
        bpm: Some(174.0),
        key: Some("Em".into()),
        is_loop: true,
        kit: None,
        make: Box::new(|| {
            let n = line(
                174.0,
                &[
                    (0.0, 3.0, 28),
                    (4.0, 1.0, 28),
                    (6.0, 2.0, 31),
                    (10.0, 2.0, 28),
                    (12.0, 3.0, 26),
                    (16.0, 3.0, 28),
                    (20.0, 1.0, 28),
                    (22.0, 2.0, 35),
                    (26.0, 2.0, 33),
                    (28.0, 3.0, 31),
                ],
            );
            loop_of("synth.gameboy", "Growl Bass", 174.0, 2, &n, &[])
        }),
    });
    out.push(Recipe {
        path: "Loops/Music/Reese Bass 170 BPM Fm".into(),
        name: "Reese Bass 170".into(),
        category: "Loops",
        tags: tags(
            &["loop", "melodic"],
            &["bass", "dnb", "reese", "dark", "memorymoog"],
        ),
        bpm: Some(170.0),
        key: Some("Fm".into()),
        is_loop: true,
        kit: None,
        make: Box::new(|| {
            let n = line(
                170.0,
                &[
                    (0.0, 8.0, 29),
                    (8.0, 6.0, 32),
                    (14.0, 2.0, 31),
                    (16.0, 8.0, 29),
                    (24.0, 8.0, 27),
                ],
            );
            loop_of("synth.memorymoog", "Mono Thunder Bass", 170.0, 2, &n, &[])
        }),
    });
    out
}
