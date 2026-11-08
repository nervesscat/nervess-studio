//! `compose_song`: a whole arrangement for a genre in one call and one undo step. It writes
//! sections with markers, then drums, bass, chords, a lead and an FX track (crashes, snare
//! risers), each played or left out per section by its energy, with fills into louder sections,
//! a hook that comes back varied, and a space return. It is built from the same writers as
//! write_drums, write_bassline, write_chords and write_melody, so each part can then be
//! rewritten with those tools, clip by clip.

use crate::notation::{self, beats_per_bar};
use crate::plan::{reply, Plan};
use crate::theory::lines::{self, Span};
use crate::theory::rhythm::{self, DrumPattern};
use crate::theory::scale::Key;
use crate::tools::music::{drum_kit, key_arg, spans, total};
use crate::tools::tracks::{self, Loaded};
use crate::{args, catalog, Ctx, Tool};
use serde_json::{json, Value};
use studio_core::{Command, Id, NoteSpec, TrackKind};
use studio_device::DeviceRole;
use studio_music::melody::{self, ChordSpan, Contour};
use studio_music::{transform, Scale};

/// The roles a song is made of, in track order.
pub const ROLES: &[&str] = &["drums", "bass", "chords", "lead", "fx"];

/// How a genre's song sounds by default.
struct Style {
    genre: &'static str,
    key: &'static str,
    progression: &'static str,
    chord_rhythm: &'static str,
    bass_style: &'static str,
    /// (instrument kind, preset) per role: bass, chords, lead.
    bass: (&'static str, &'static str),
    chords: (&'static str, &'static str),
    lead: (&'static str, &'static str),
    drum_preset: &'static str,
    /// Club form (intro, build, drop, break...) rather than song form (verse, chorus...).
    club: bool,
    /// Lead melody: density 0..1 and grid in beats.
    lead_density: f64,
    lead_grid: f64,
}

const STYLES: &[Style] = &[
    Style {
        genre: "house",
        key: "A minor",
        progression: "house",
        chord_rhythm: "stabs",
        bass_style: "offbeat",
        bass: ("synth.mono", "Bouncy Bass"),
        chords: ("synth.poly", "House Stab"),
        lead: ("synth.poly", "Glass Pluck"),
        drum_preset: "909 House",
        club: true,
        lead_density: 0.55,
        lead_grid: 0.5,
    },
    Style {
        genre: "techno",
        key: "F minor",
        progression: "i i bVI bVII",
        chord_rhythm: "offbeats",
        bass_style: "pulse",
        bass: ("synth.acid", "Classic Acid"),
        chords: ("synth.wave", "Dark Drone Pad"),
        lead: ("synth.sh101", "Arp Blips"),
        drum_preset: "909 Techno",
        club: true,
        lead_density: 0.7,
        lead_grid: 0.25,
    },
    Style {
        genre: "hiphop",
        key: "C minor",
        progression: "i7 iv7 bVImaj7 bVII7",
        chord_rhythm: "sustain",
        bass_style: "808",
        bass: ("synth.mono", "Sub Bass"),
        chords: ("synth.fm4", "Tine Piano"),
        lead: ("synth.mono", "Mellow Triangle Lead"),
        drum_preset: "Boom Bap 808",
        club: false,
        lead_density: 0.4,
        lead_grid: 0.5,
    },
    Style {
        genre: "trap",
        key: "E minor",
        progression: "dark_minor",
        chord_rhythm: "sustain",
        bass_style: "808",
        bass: ("synth.mono", "Sub Bass"),
        chords: ("synth.strings", "Dark 70s Strings"),
        lead: ("synth.fm4", "Tubular Bells"),
        drum_preset: "808 Trap",
        club: false,
        lead_density: 0.45,
        lead_grid: 0.5,
    },
    Style {
        genre: "dnb",
        key: "D minor",
        progression: "epic_minor",
        chord_rhythm: "sustain",
        bass_style: "root_fifth",
        bass: ("synth.mono", "Wobble Bass"),
        chords: ("synth.poly", "Sweep Pad"),
        lead: ("synth.prophet", "Sync Lead"),
        drum_preset: "Tight Breaks",
        club: true,
        lead_density: 0.5,
        lead_grid: 0.5,
    },
    Style {
        genre: "breakbeat",
        key: "G minor",
        progression: "dorian_vamp",
        chord_rhythm: "syncopated",
        bass_style: "funk",
        bass: ("synth.sh101", "101 Bass"),
        chords: ("synth.poly", "Warm Keys"),
        lead: ("synth.sh101", "PWM Lead"),
        drum_preset: "Tight Breaks",
        club: true,
        lead_density: 0.5,
        lead_grid: 0.5,
    },
    Style {
        genre: "rock",
        key: "E major",
        progression: "I V vi IV",
        chord_rhythm: "eighths",
        bass_style: "pulse",
        bass: ("synth.mono", "Classic Moog Bass"),
        chords: ("synth.organ", "Rock Drive"),
        lead: ("synth.mono", "Solo Lead"),
        drum_preset: "Tight Breaks",
        club: false,
        lead_density: 0.5,
        lead_grid: 0.5,
    },
    Style {
        genre: "disco",
        key: "A minor",
        progression: "i7 iv7 bVII7 bIIImaj7",
        chord_rhythm: "offbeats",
        bass_style: "octave",
        bass: ("synth.mono", "Funk Bass"),
        chords: ("synth.strings", "Disco Strings"),
        lead: ("synth.poly", "Brass Section"),
        drum_preset: "Synthpop Kit",
        club: true,
        lead_density: 0.5,
        lead_grid: 0.5,
    },
    Style {
        genre: "funk",
        key: "E minor",
        progression: "dorian_vamp",
        chord_rhythm: "funk",
        bass_style: "funk",
        bass: ("synth.fm4", "Slap Bass"),
        chords: ("synth.fm4", "Funky Clav"),
        lead: ("synth.poly", "Brass Section"),
        drum_preset: "Electro Funk",
        club: false,
        lead_density: 0.55,
        lead_grid: 0.25,
    },
    Style {
        genre: "reggaeton",
        key: "B minor",
        progression: "i bVI bIII bVII",
        chord_rhythm: "syncopated",
        bass_style: "808",
        bass: ("synth.mono", "Sub Bass"),
        chords: ("synth.poly", "Glass Pluck"),
        lead: ("synth.wave", "Vocal Lead"),
        drum_preset: "808 Classic",
        club: false,
        lead_density: 0.5,
        lead_grid: 0.5,
    },
    Style {
        genre: "garage",
        key: "F minor",
        progression: "i7 bVII bVImaj7 bVII",
        chord_rhythm: "stabs",
        bass_style: "offbeat",
        bass: ("synth.wave", "Wave Bass"),
        chords: ("synth.poly", "Warm Keys"),
        lead: ("synth.wave", "Vocal Choir"),
        drum_preset: "909 Garage",
        club: true,
        lead_density: 0.5,
        lead_grid: 0.25,
    },
    Style {
        genre: "lofi",
        key: "D major",
        progression: "lofi",
        chord_rhythm: "sustain",
        bass_style: "root",
        bass: ("synth.mono", "Sub Bass"),
        chords: ("synth.fm4", "Tine Piano"),
        lead: ("synth.mono", "Mellow Triangle Lead"),
        drum_preset: "Lo-fi 808",
        club: false,
        lead_density: 0.35,
        lead_grid: 0.5,
    },
    Style {
        genre: "synthwave",
        key: "A minor",
        progression: "synthwave",
        chord_rhythm: "sustain",
        bass_style: "octave",
        bass: ("synth.mono", "Classic Moog Bass"),
        chords: ("synth.strings", "Synthwave Pad"),
        lead: ("synth.poly", "Poly Lead"),
        drum_preset: "808 Classic",
        club: false,
        lead_density: 0.5,
        lead_grid: 0.5,
    },
    Style {
        genre: "dubstep",
        key: "F minor",
        progression: "i bVI iv V",
        chord_rhythm: "sustain",
        bass_style: "808",
        bass: ("synth.mono", "Wobble Bass"),
        chords: ("synth.wave", "Dark Drone Pad"),
        lead: ("synth.mono", "Laser Zap"),
        drum_preset: "Industrial",
        club: true,
        lead_density: 0.4,
        lead_grid: 0.5,
    },
    Style {
        genre: "afrobeats",
        key: "G major",
        progression: "I vi IV V",
        chord_rhythm: "syncopated",
        bass_style: "root_fifth",
        bass: ("synth.mono", "Bouncy Bass"),
        chords: ("synth.fm4", "Marimba"),
        lead: ("synth.fm4", "Kalimba"),
        drum_preset: "808 Classic",
        club: false,
        lead_density: 0.55,
        lead_grid: 0.25,
    },
];

fn style(genre: &str) -> Result<&'static Style, String> {
    let pattern = rhythm::drum_pattern(genre)?;
    Ok(STYLES
        .iter()
        .find(|s| s.genre == pattern.genre)
        .expect("a style for every drum genre"))
}

/// (name, bars, energy) of a genre's default form.
fn default_form(club: bool) -> &'static [(&'static str, u32, f64)] {
    if club {
        &[
            ("Intro", 8, 0.3),
            ("Build", 8, 0.55),
            ("Drop", 16, 1.0),
            ("Break", 8, 0.15),
            ("Build 2", 8, 0.6),
            ("Drop 2", 16, 1.0),
            ("Outro", 8, 0.3),
        ]
    } else {
        &[
            ("Intro", 4, 0.25),
            ("Verse", 8, 0.5),
            ("Chorus", 8, 0.85),
            ("Verse 2", 8, 0.55),
            ("Chorus 2", 8, 0.9),
            ("Bridge", 4, 0.35),
            ("Chorus 3", 8, 1.0),
            ("Outro", 4, 0.25),
        ]
    }
}

struct Section {
    name: String,
    bars: u32,
    energy: f64,
    /// Roles that play; `None` means chosen by energy.
    roles: Option<Vec<String>>,
}

impl Section {
    fn plays(&self, role: &str) -> bool {
        if let Some(r) = &self.roles {
            return r.iter().any(|x| x == role);
        }
        let e = self.energy;
        match role {
            "drums" => e >= 0.2,
            "bass" => e >= 0.4,
            "chords" => e >= 0.1,
            "lead" => e >= 0.65,
            _ => false,
        }
    }
}

fn sections_arg(a: &Value, club: bool) -> Result<Vec<Section>, String> {
    let Some(list) = a.get("sections").filter(|v| !v.is_null()) else {
        return Ok(default_form(club)
            .iter()
            .map(|&(n, b, e)| Section {
                name: n.into(),
                bars: b,
                energy: e,
                roles: None,
            })
            .collect());
    };
    let list = list
        .as_array()
        .ok_or("`sections` is a list of {name, bars, energy?, parts?}")?;
    if list.is_empty() || list.len() > 32 {
        return Err("`sections`: 1..32 sections".into());
    }
    list.iter()
        .enumerate()
        .map(|(i, s)| {
            let at = |e: String| format!("sections[{i}]: {e}");
            let name = args::opt_str(s, "name")
                .map_err(at)?
                .map_or_else(|| format!("Section {}", i + 1), String::from);
            let bars = args::opt_u64(s, "bars").map_err(at)?.unwrap_or(8);
            if !(1..=64).contains(&bars) {
                return Err(at("`bars` must be 1..64".into()));
            }
            let energy = args::f64_or(s, "energy", guess_energy(&name)).map_err(at)?;
            let energy = args::in_range("energy", energy, 0.0, 1.0).map_err(at)?;
            let roles = match s.get("parts").filter(|v| !v.is_null()) {
                None => None,
                Some(v) => {
                    let names = v
                        .as_array()
                        .ok_or_else(|| at(format!("`parts`: a list of {}", ROLES.join(", "))))?;
                    let mut out = Vec::new();
                    for n in names {
                        let n = n.as_str().unwrap_or("").to_ascii_lowercase();
                        if !ROLES.contains(&n.as_str()) {
                            return Err(at(format!(
                                "unknown part {n:?}; parts: {}",
                                ROLES.join(", ")
                            )));
                        }
                        out.push(n);
                    }
                    Some(out)
                }
            };
            Ok(Section {
                name,
                bars: bars as u32,
                energy,
                roles,
            })
        })
        .collect()
}

/// An energy for a section named like the usual ones.
fn guess_energy(name: &str) -> f64 {
    let n = name.to_ascii_lowercase();
    let has = |w: &[&str]| w.iter().any(|w| n.contains(w));
    if has(&["drop", "chorus", "hook", "peak"]) {
        0.95
    } else if has(&["build", "pre", "rise"]) {
        0.55
    } else if has(&["break", "bridge", "breakdown"]) {
        0.2
    } else if has(&["intro", "outro"]) {
        0.3
    } else {
        0.5
    }
}

fn scale_of(key: &Key) -> Scale {
    Scale::new(key.tonic, key.scale.intervals)
}

/// `pattern` repeated from 0 to `len` beats every `every` beats (cut at `len`).
fn tile(pattern: &[NoteSpec], every: f64, len: f64) -> Vec<NoteSpec> {
    let mut out = Vec::new();
    let mut at = 0.0;
    while at < len - 1e-9 && every > 0.0 {
        for n in pattern {
            let start = at + n.start;
            if start < len - 1e-9 {
                out.push(NoteSpec {
                    start,
                    length: n.length.min(len - start),
                    ..*n
                });
            }
        }
        at += every;
    }
    out
}

fn scale_velocity(notes: &mut [NoteSpec], energy: f64) {
    let g = (0.7 + 0.3 * energy) as f32;
    for n in notes {
        n.velocity = (n.velocity * g).clamp(0.05, 1.0);
    }
}

/// Drum rows for a section: hats and percussion only when quiet, kick and hats in between,
/// everything from 0.7; the last bar a fill when the next section is at least as loud.
fn drum_notes(
    p: &DrumPattern,
    bars: u32,
    bpb: f64,
    energy: f64,
    fill: bool,
) -> Result<Vec<NoteSpec>, String> {
    let steps = (bpb * 4.0).round().max(1.0) as usize;
    let rows = rhythm::drum_rows(p, bars as usize, steps, fill, bars as usize);
    let keep = |name: &str| {
        if energy >= 0.7 {
            return true;
        }
        let quiet = name.contains("hat")
            || name.contains("shaker")
            || name.contains("rim")
            || name.contains("tamb");
        if energy >= 0.4 {
            quiet || name == "kick"
        } else {
            quiet
        }
    };
    let mut notes = Vec::new();
    let fill_from = (bars as f64 - 1.0) * bpb;
    for (name, row) in &rows {
        let pitch = notation::drum_pitch(name).ok_or_else(|| format!("unknown drum {name}"))?;
        let all = notation::parse_grid(row, pitch, 0.25)?.notes;
        // The fill bar plays in full whatever the energy: it is what leads into the next part.
        notes.extend(
            all.into_iter()
                .filter(|n| keep(name) || (fill && n.start >= fill_from)),
        );
    }
    for n in &mut notes {
        n.length = n.length.min(0.25);
    }
    if p.swing > 0.0 {
        rhythm::quantize(&mut notes, 0.25, 1.0, p.swing, false);
    }
    notes.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.pitch.cmp(&b.pitch)));
    Ok(notes)
}

/// FX hits for a section: a crash on its downbeat when it is louder than the one before, and a
/// snare roll riser over its last bars (8ths, then 16ths, then 32nds, getting louder) when the
/// next section is much louder.
fn fx_notes(bars: u32, bpb: f64, crash: bool, riser: bool) -> Vec<NoteSpec> {
    let mut out = Vec::new();
    if crash {
        out.push(NoteSpec {
            pitch: 49,
            start: 0.0,
            length: bpb,
            velocity: 0.9,
        });
    }
    if riser {
        let len = (bars.min(2) as f64) * bpb;
        let from = bars as f64 * bpb - len;
        let mut t = 0.0;
        while t < len - 1e-9 {
            let x = t / len;
            let step: f64 = if x < 0.5 {
                0.5
            } else if x < 0.75 {
                0.25
            } else {
                0.125
            };
            out.push(NoteSpec {
                pitch: 38,
                start: from + t,
                length: step.min(0.25),
                velocity: (0.3 + 0.7 * x) as f32,
            });
            t += step;
        }
    }
    out
}

pub fn tools() -> Vec<Tool> {
    vec![Tool {
        name: "compose_song",
        description: "Write a whole song for a `genre` from scratch, as one undoable step: sections with markers, then Drums, Bass, Chords, Lead and FX tracks (instrument and preset chosen for the genre), each section's parts picked by its `energy` (0..1: drums from 0.2, bass from 0.4, lead from 0.65; quiet drums are hats only, then kick and hats, full from 0.7), a drum fill into every section that is at least as loud, crashes on the louder downbeats and snare risers before big jumps, the lead's hook coming back varied, velocities following the energy, and a Space reverb return. Genres: house, techno, hiphop, trap, dnb, breakbeat, rock, disco, funk, reggaeton, garage, lofi, synthwave, dubstep, afrobeats. Defaults per genre for `key`, `tempo`, `progression` (any syntax write_chords takes) and the form; give `sections` [{name, bars, energy?, parts?}] for your own (energy guessed from names such as Intro, Verse, Build, Drop, Chorus, Break; `parts` overrides which of drums, bass, chords, lead, fx play). `parts` at the top limits the tracks made. `seed` changes the hook. Each clip is named after its section, so write_* tools with `clip` rewrite one part of one section. Then: analyze_mix, mix_pass or mix, master_chain, bounce.",
        input_schema: || {
            json!({
                "type": "object",
                "properties": {
                    "genre": { "type": "string" },
                    "key": { "type": "string", "description": "e.g. \"A minor\"; default per genre" },
                    "tempo": { "type": "number", "minimum": 20, "maximum": 999 },
                    "progression": { "type": "string", "description": "Default per genre" },
                    "sections": { "type": "array", "items": { "type": "object", "properties": {
                        "name": { "type": "string" },
                        "bars": { "type": "integer", "minimum": 1, "maximum": 64 },
                        "energy": { "type": "number", "minimum": 0, "maximum": 1 },
                        "parts": { "type": "array", "items": { "type": "string", "enum": ROLES } }
                    } } },
                    "parts": { "type": "array", "items": { "type": "string", "enum": ROLES }, "description": "Tracks to make; default all" },
                    "seed": { "type": "integer" },
                    "space": { "type": "boolean", "description": "Add a reverb return the chords, lead and FX send to; default true" }
                },
                "required": ["genre"],
                "examples": [
                    { "genre": "house" },
                    { "genre": "synthwave", "key": "F# minor", "tempo": 96, "sections": [
                        { "name": "Intro", "bars": 4 }, { "name": "Verse", "bars": 8 },
                        { "name": "Chorus", "bars": 8 }, { "name": "Outro", "bars": 4, "parts": ["chords"] }
                    ] }
                ]
            })
        },
        call: compose_song,
    }]
}

struct Part {
    role: &'static str,
    track: Id,
    name: String,
}

fn compose_song(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let genre = args::str(a, "genre")?;
    let st = style(genre)?;
    let pattern = rhythm::drum_pattern(genre)?;
    let tempo = args::f64_or(a, "tempo", pattern.bpm)?;
    let tempo = args::in_range("tempo", tempo, 20.0, 999.0)?;
    let key_text = args::opt_str(a, "key")?.unwrap_or(st.key);
    let prog_text = args::opt_str(a, "progression")?.unwrap_or(st.progression);
    let seed = args::opt_u64(a, "seed")?.unwrap_or(1);
    let space = args::bool_or(a, "space", true)?;
    let wanted: Vec<&'static str> = match a.get("parts").filter(|v| !v.is_null()) {
        None => ROLES.to_vec(),
        Some(v) => {
            let list = v.as_array().ok_or("`parts`: a list of roles")?;
            let mut out = Vec::new();
            for r in list {
                let r = r.as_str().unwrap_or("");
                match ROLES.iter().find(|x| x.eq_ignore_ascii_case(r)) {
                    Some(x) => out.push(*x),
                    None => return Err(format!("unknown part {r:?}; parts: {}", ROLES.join(", "))),
                }
            }
            out
        }
    };
    let sections = sections_arg(a, st.club)?;
    let bpb = beats_per_bar(ctx.session.project().time_signature);
    let theory_args = json!({ "key": key_text, "progression": prog_text });
    let key = key_arg(&theory_args)?;
    let (spans, chord_names): (Vec<Span>, Vec<String>) = spans(&theory_args, &key, bpb)?;
    let cycle = total(&spans);
    if cycle <= 0.0 {
        return Err("the progression is empty".into());
    }

    // One cycle of each pitched part; sections tile them.
    let bass_loop = lines::bass(&spans, &key, st.bass_style, 2)?;
    let bass_quiet = lines::bass(&spans, &key, "root", 2)?;
    let comp_loud = lines::comp(
        &spans,
        4,
        crate::theory::chord::Voicing::Close,
        true,
        st.chord_rhythm,
        0.25,
    )?;
    let comp_quiet = lines::comp(
        &spans,
        4,
        crate::theory::chord::Voicing::Close,
        true,
        "sustain",
        0.25,
    )?;
    let scale = scale_of(&key);
    let mut mp = melody::Params::new(scale.clone(), cycle);
    mp.low = 60 + key.tonic % 12;
    mp.high = mp.low + 19;
    mp.beats_per_bar = bpb;
    mp.chords = spans
        .iter()
        .map(|s| {
            let mut pcs = vec![s.chord.root];
            pcs.extend(
                s.chord
                    .intervals
                    .iter()
                    .map(|i| (s.chord.root + i) % 12)
                    .filter(|pc| *pc != s.chord.root),
            );
            ChordSpan {
                start: s.start,
                pitch_classes: pcs,
            }
        })
        .collect();
    mp.contour = Contour::parse("arch")?;
    mp.density = st.lead_density;
    mp.grid = st.lead_grid;
    mp.seed = seed;
    let hook = melody::generate(&mp)?;
    let answer = transform::vary(&hook, &scale, 0.35, seed.wrapping_add(7));
    // The hook, then its variation: a two-cycle phrase.
    let mut lead_loop = hook.clone();
    lead_loop.extend(answer.iter().map(|n| NoteSpec {
        start: n.start + cycle,
        ..*n
    }));

    let mut plan = Plan::new(ctx);
    plan.push(Command::SetTempo { bpm: tempo })?;
    let mut loaded: Vec<Loaded> = Vec::new();
    let mut parts: Vec<Part> = Vec::new();
    let mut made = Vec::new();
    for &role in &wanted {
        let (base, inst, preset) = match role {
            "drums" => ("Drums", drum_kit().unwrap_or("synth.drums"), st.drum_preset),
            "bass" => ("Bass", st.bass.0, st.bass.1),
            "chords" => ("Chords", st.chords.0, st.chords.1),
            "lead" => ("Lead", st.lead.0, st.lead.1),
            _ => ("FX", drum_kit().unwrap_or("synth.drums"), "Big Room 909"),
        };
        let name = tracks::unique_name(plan.project(), base);
        let track = plan.create(Command::AddTrack {
            name: name.clone(),
            kind: TrackKind::Instrument,
            color: None,
            index: None,
        })?;
        // A preset this build does not have is left out rather than failing the song.
        let preset = catalog::preset(inst, preset).ok().map(|p| p.name);
        let (v, l) = tracks::push_instrument(&mut plan, track, inst, preset)?;
        loaded.push(l);
        let volume_db: f32 = match role {
            "drums" => -2.0,
            "bass" => -5.0,
            "chords" => -11.0,
            "lead" => -3.0,
            _ => -10.0,
        };
        plan.push(Command::SetTrackVolume { track, volume_db })?;
        made.push(json!({ "role": role, "track": track, "name": name, "instrument": v }));
        parts.push(Part { role, track, name });
    }
    if space && !parts.is_empty() {
        let ret = plan.create(Command::AddTrack {
            name: tracks::unique_name(plan.project(), "Space"),
            kind: TrackKind::Return,
            color: None,
            index: None,
        })?;
        if let Ok(info) = catalog::resolve_kind(Some(DeviceRole::Effect), "fx.hall") {
            plan.push(Command::AddEffect {
                track: Some(ret),
                kind: info.kind.into(),
                name: Some(info.name.into()),
                index: None,
            })?;
        }
        for p in &parts {
            let level_db = match p.role {
                "chords" => -14.0,
                "lead" => -12.0,
                "fx" => -10.0,
                _ => continue,
            };
            plan.push(Command::SetSend {
                track: p.track,
                target: ret,
                level_db,
                pre_fader: false,
            })?;
        }
    }

    let start = 0.0;
    let mut at = start;
    let mut out_sections = Vec::new();
    for (i, s) in sections.iter().enumerate() {
        let len = s.bars as f64 * bpb;
        let prev = i.checked_sub(1).map(|j| sections[j].energy);
        let next = sections.get(i + 1).map(|n| n.energy);
        plan.push(Command::AddMarker {
            beat: at,
            name: Some(s.name.clone()),
            color: None,
        })?;
        let mut playing = Vec::new();
        for p in &parts {
            let mut notes = match p.role {
                "fx" => {
                    let plays_fx = s
                        .roles
                        .as_ref()
                        .map_or(true, |r| r.iter().any(|x| x == "fx"));
                    let crash = prev.is_some_and(|e| s.energy >= e + 0.2) && s.energy >= 0.5;
                    let riser = next.is_some_and(|e| e >= s.energy + 0.3);
                    if !plays_fx || !(crash || riser) {
                        continue;
                    }
                    fx_notes(s.bars, bpb, crash, riser)
                }
                role if !s.plays(role) => continue,
                "drums" => {
                    let fill = next.is_some_and(|e| e >= s.energy) && s.bars >= 2;
                    drum_notes(pattern, s.bars, bpb, s.energy, fill)?
                }
                "bass" => {
                    let l = if s.energy >= 0.6 {
                        &bass_loop
                    } else {
                        &bass_quiet
                    };
                    tile(l, cycle, len)
                }
                "chords" => {
                    let l = if s.energy >= 0.6 {
                        &comp_loud
                    } else {
                        &comp_quiet
                    };
                    tile(l, cycle, len)
                }
                _ => tile(&lead_loop, 2.0 * cycle, len),
            };
            if notes.is_empty() {
                continue;
            }
            scale_velocity(&mut notes, s.energy);
            let clip = plan.create(Command::AddMidiClip {
                track: p.track,
                start: at,
                length: len,
                name: Some(s.name.clone()),
            })?;
            plan.push(Command::AddNotes { clip, notes })?;
            playing.push(p.name.clone());
        }
        out_sections.push(json!({
            "name": s.name,
            "bar": (at / bpb).round() as i64 + 1,
            "bars": s.bars,
            "energy": s.energy,
            "parts": playing,
        }));
        at += len;
    }
    plan.commit(ctx)?;
    for l in loaded {
        tracks::note_preset(ctx, l);
    }
    Ok(reply(
        ctx,
        json!({
            "genre": pattern.genre,
            "key": key.name(),
            "tempo": tempo,
            "chords": chord_names,
            "tracks": made,
            "sections": out_sections,
            "ends_bar": (at / bpb).round() as i64 + 1,
            "next": "analyze_mix, then mix or mix_pass, master_chain, bounce",
        }),
    ))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    #[test]
    fn a_house_song_has_sections_parts_and_energy() {
        let mut s = Studio::new();
        let v = s.call("compose_song", json!({ "genre": "house" })).unwrap();
        assert_eq!(v["tempo"], 124.0);
        let secs = v["sections"].as_array().unwrap();
        assert_eq!(secs.len(), 7);
        let parts = |i: usize| secs[i]["parts"].as_array().unwrap().len();
        // The break is quieter than the drop: fewer parts.
        assert!(parts(3) < parts(2), "{secs:?}");
        assert!(secs[2]["parts"]
            .as_array()
            .unwrap()
            .contains(&json!("Lead")));
        assert_eq!(v["ends_bar"], 73);
        let p = s.session.project();
        assert_eq!(p.markers.len(), 7);
        // Five parts and a return with its reverb, the whole song one undo step.
        assert_eq!(p.tracks.len(), 6);
        let space = p.tracks.iter().find(|t| t.name == "Space").unwrap();
        assert_eq!(space.bus.effects.len(), 1, "the return has a reverb");
        s.call("undo", json!({})).unwrap();
        assert!(s.session.project().tracks.is_empty());
    }

    #[test]
    fn every_genre_composes_and_sounds() {
        for g in [
            "house",
            "techno",
            "hiphop",
            "trap",
            "dnb",
            "breakbeat",
            "rock",
            "disco",
            "funk",
            "reggaeton",
            "garage",
            "lofi",
            "synthwave",
            "dubstep",
            "afrobeats",
        ] {
            let mut s = Studio::new();
            let v = s
                .call("compose_song", json!({ "genre": g, "space": false }))
                .unwrap_or_else(|e| panic!("{g}: {e}"));
            // Every made track got its preset.
            for t in v["tracks"].as_array().unwrap() {
                assert!(t["instrument"]["preset"].is_string(), "{g}: {t}");
            }
        }
        let mut s = Studio::new();
        s.call(
            "compose_song",
            json!({ "genre": "lofi", "sections": [{ "name": "Verse", "bars": 2 }] }),
        )
        .unwrap();
        let audio = studio_engine::render(s.session.project(), 24_000, 0.0, Some(1.0));
        assert!(audio.left.iter().any(|x| x.abs() > 1e-3), "it makes sound");
    }

    #[test]
    fn own_sections_and_parts() {
        let mut s = Studio::new();
        let v = s
            .call(
                "compose_song",
                json!({ "genre": "synthwave", "key": "F# minor", "tempo": 96, "parts": ["drums", "chords"],
                    "sections": [
                        { "name": "Intro", "bars": 4 },
                        { "name": "Chorus", "bars": 8 },
                        { "name": "Tag", "bars": 2, "parts": ["chords"] }
                    ] }),
            )
            .unwrap();
        assert_eq!(v["key"], "F# minor");
        assert_eq!(v["sections"][2]["parts"], json!(["Chords"]));
        assert_eq!(v["sections"][1]["bar"], 5);
        let err = s
            .call(
                "compose_song",
                json!({ "genre": "house", "parts": ["vocals"] }),
            )
            .unwrap_err();
        assert!(err.contains("drums, bass"), "{err}");
        let err = s
            .call("compose_song", json!({ "genre": "polka" }))
            .unwrap_err();
        assert!(err.contains("house"), "{err}");
    }

    #[test]
    fn a_fill_leads_into_a_louder_section() {
        let p = crate::theory::rhythm::drum_pattern("rock").unwrap();
        let plain = super::drum_notes(p, 4, 4.0, 1.0, false).unwrap();
        let filled = super::drum_notes(p, 4, 4.0, 1.0, true).unwrap();
        let last_bar = |n: &[studio_core::NoteSpec]| {
            n.iter()
                .filter(|n| n.start >= 12.0)
                .map(|n| (n.pitch, (n.start * 4.0) as i64))
                .collect::<Vec<_>>()
        };
        assert_ne!(last_bar(&plain), last_bar(&filled));
        // A quiet section keeps only hats until its fill.
        let quiet = super::drum_notes(p, 4, 4.0, 0.3, true).unwrap();
        assert!(quiet
            .iter()
            .filter(|n| n.start < 12.0)
            .all(|n| n.pitch == 42 || n.pitch == 46 || n.pitch == 44));
        let fx = super::fx_notes(4, 4.0, true, true);
        assert_eq!(fx[0].pitch, 49);
        assert!(
            fx.last().unwrap().velocity > fx[1].velocity,
            "the riser builds"
        );
    }
}
