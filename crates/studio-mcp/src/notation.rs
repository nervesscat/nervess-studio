//! Compact text forms for notes, so an agent can write a pattern in one string: a note list
//! ("C4:1 E4:0.5 G4:0.5") or a step grid ("x...x...x...x..."). Parsed into `NoteSpec`s, and
//! notes are formatted back into the same note-list text for compact reading.
//!
//! Note list syntax (tokens separated by spaces, commas or `|`, which reads as a bar line):
//! - `C4`, `F#3`, `Bb2`, a MIDI number `60` or a drum name `kick`: one note at the cursor; the
//!   cursor then advances by the length.
//! - `:len` sets the length (and the step): beats (`0.5`) or a note value (`1/8`, dotted `1/8.`,
//!   triplet `1/8t`). Lengths are sticky: later tokens without one reuse it. Starts at 1 beat.
//! - `@vel`: velocity 0..1 (`@0.6`) or MIDI 1..127 (`@100`); not sticky, default 0.8.
//! - `*n`: repeat the token n times (`C2:1/8*8`).
//! - `[C4 E4 G4]` or `C4+E4+G4`: a chord (all notes at the cursor).
//! - `r` or `_`: a rest. `-` or `~`: a tie, extends the previous note or chord.
//! - `beats=` prefix: place the token at that beat of the clip (`2.5=C4:0.5`) instead of the cursor.
//!
//! Step grid syntax: one character per step (default a 16th): `x` hit, `X` accent, `o` ghost,
//! `1`-`9` velocity in ninths, `.` rest, `-` or `_` tie (holds the previous hit). Spaces and `|`
//! are ignored.

use crate::pitch;
use serde_json::Value;
use studio_core::{Beats, Note, NoteSpec};

pub const DEFAULT_VELOCITY: f32 = 0.8;
const EPS: f64 = 1e-6;

/// Beats (quarter notes) in one bar of a time signature.
pub fn beats_per_bar(ts: (u8, u8)) -> f64 {
    ts.0.max(1) as f64 * 4.0 / ts.1.max(1) as f64
}

/// `x` rounded up to a whole number of bars (at least one bar).
pub fn round_up_to_bar(x: Beats, bpb: f64) -> Beats {
    ((x - EPS) / bpb).ceil().max(1.0) * bpb
}

/// How lengths read, for tool descriptions and schemas (`concat!` it in): note values are
/// fractions of a whole note, so `1/2` is two beats, not half a beat.
macro_rules! lengths_doc {
    () => {
        "lengths: beats (0.5) or note values (1/2 = 2 beats, 1/4 = 1 beat, 1/8 = 0.5, 1/16 = 0.25)"
    };
}
pub(crate) use lengths_doc;

/// `x` rounded to `places` decimals, for JSON replies (`round(-11.6006, 1)` is `-11.6`).
pub fn round(x: f64, places: i32) -> f64 {
    let k = 10f64.powi(places);
    let r = (x * k).round() / k;
    if r == 0.0 {
        0.0
    } else {
        r
    }
}

/// An `f32` (a parameter value, a velocity) as JSON-ready `f64`, without the noise widening
/// adds (`0.2f32 as f64` is 0.20000000298023224): rounded to 6 significant digits, about all
/// an `f32` holds.
pub fn f32_num(x: f32) -> f64 {
    let x = x as f64;
    if x == 0.0 || !x.is_finite() {
        return x;
    }
    let e = 5 - x.abs().log10().floor() as i32;
    if e >= 0 {
        round(x, e)
    } else {
        let k = 10f64.powi(-e);
        (x / k).round() * k
    }
}

/// A number in short form: `1`, `0.5`, `0.333`.
pub fn num(x: f64) -> String {
    let s = format!("{:.3}", x);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" {
        "0".into()
    } else {
        s.into()
    }
}

/// A length: beats (`0.5`), a note value (`1/8`, `1/8.`, `1/8t`), or `2 bars`, `1bar`, `3 beats`.
pub fn parse_length(s: &str, bpb: f64) -> Result<Beats, String> {
    let t = s.trim().to_ascii_lowercase();
    let bad = || {
        format!(
            "{s:?} is not a length: use beats (0.5), a note value (1/8, 1/8., 1/8t) or \"2 bars\""
        )
    };
    let v = if let Some(n) = strip_unit(&t, &["bars", "bar"]) {
        n.parse::<f64>().map_err(|_| bad())? * bpb
    } else if let Some(n) = strip_unit(&t, &["beats", "beat", "b"]) {
        n.parse::<f64>().map_err(|_| bad())?
    } else if let Some((a, b)) = t.split_once('/') {
        let (b, mult) = if let Some(b) = b.strip_suffix('.') {
            (b, 1.5)
        } else if let Some(b) = b.strip_suffix('t') {
            (b, 2.0 / 3.0)
        } else {
            (b, 1.0)
        };
        let a: f64 = a.trim().parse().map_err(|_| bad())?;
        let b: f64 = b.trim().parse().map_err(|_| bad())?;
        if b == 0.0 {
            return Err(bad());
        }
        4.0 * a / b * mult
    } else {
        t.parse::<f64>().map_err(|_| bad())?
    };
    if v.is_finite() && v > 0.0 {
        Ok(v)
    } else {
        Err(format!("length {s:?} must be more than 0"))
    }
}

fn strip_unit<'a>(t: &'a str, units: &[&str]) -> Option<&'a str> {
    units
        .iter()
        .find_map(|u| t.strip_suffix(u))
        .map(str::trim)
        .filter(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit() || c == '.'))
}

/// A position on the timeline: a JSON number is beats from the start; a string is
/// `"bar.beat"` or `"bar.beat.sixteenth"`, 1-based (`"5"` = bar 5, `"5.3"` = its third beat,
/// `"5.3.2"` = the second 16th of that), or a length (`"8 bars"` = after 8 bars).
pub fn parse_position(v: &Value, bpb: f64) -> Result<Beats, String> {
    if let Some(x) = v.as_f64() {
        return if x >= 0.0 && x.is_finite() {
            Ok(x)
        } else {
            Err(format!("position {x} must be 0 or more"))
        };
    }
    let Some(s) = v.as_str() else {
        return Err(format!(
            "a position is beats (number) or \"bar.beat\" (string), got {v}"
        ));
    };
    let t = s.trim();
    if t.chars().any(|c| c.is_ascii_alphabetic()) {
        return parse_length(t, bpb);
    }
    let parts: Vec<&str> = t.split('.').collect();
    if parts.len() > 3 {
        return Err(format!("position {s:?}: use bar.beat or bar.beat.16th"));
    }
    let int = |p: &str, what: &str| -> Result<f64, String> {
        p.trim()
            .parse::<u32>()
            .ok()
            .filter(|n| *n >= 1)
            .map(|n| n as f64)
            .ok_or_else(|| format!("position {s:?}: {what} must be a whole number from 1"))
    };
    let bar = int(parts[0], "the bar")?;
    let beat = parts
        .get(1)
        .map(|p| int(p, "the beat"))
        .transpose()?
        .unwrap_or(1.0);
    let six = parts
        .get(2)
        .map(|p| int(p, "the 16th"))
        .transpose()?
        .unwrap_or(1.0);
    Ok((bar - 1.0) * bpb + (beat - 1.0) + (six - 1.0) * 0.25)
}

/// `args[key]` as a position, if present.
pub fn position_arg(args: &Value, key: &str, bpb: f64) -> Result<Option<Beats>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => parse_position(v, bpb)
            .map(Some)
            .map_err(|e| format!("`{key}`: {e}")),
    }
}

/// `args[key]` as a length (number of beats or a length string), if present.
pub fn length_arg(args: &Value, key: &str, bpb: f64) -> Result<Option<Beats>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => parse_length(s, bpb)
            .map(Some)
            .map_err(|e| format!("`{key}`: {e}")),
        Some(v) => v
            .as_f64()
            .filter(|x| *x > 0.0 && x.is_finite())
            .map(Some)
            .ok_or_else(|| {
                format!("`{key}` must be a length in beats (> 0) or \"2 bars\", got {v}")
            }),
    }
}

/// A beat position as `"bar.beat"` (or `"bar.beat.16th"`), 1-based; finer positions get the
/// remaining beats appended (`"3.2+0.1"`).
pub fn format_position(beats: Beats, bpb: f64) -> String {
    let bar = (beats / bpb + EPS).floor();
    let rem = (beats - bar * bpb).max(0.0);
    let beat = (rem + EPS).floor();
    let frac = (rem - beat).max(0.0);
    let (bar, beat) = (bar as i64 + 1, beat as i64 + 1);
    if frac < EPS {
        format!("{bar}.{beat}")
    } else if ((frac * 4.0).round() - frac * 4.0).abs() < EPS {
        format!("{bar}.{beat}.{}", (frac * 4.0).round() as i64 + 1)
    } else {
        format!("{bar}.{beat}+{}", num(frac))
    }
}

/// GM drum note of a drum name (`kick`, `snare`, `clap`, `hat`, `open_hat`, `tom`...).
pub fn drum_pitch(name: &str) -> Option<u8> {
    let n = name.trim().to_ascii_lowercase().replace([' ', '-'], "_");
    Some(match n.as_str() {
        "kick" | "bd" | "bass_drum" => 36,
        "rim" | "rs" | "rimshot" | "side_stick" => 37,
        "snare" | "sd" | "sn" => 38,
        "clap" | "cp" | "handclap" => 39,
        "hat" | "hh" | "chh" | "ch" | "closed_hat" | "closed_hihat" | "hihat" => 42,
        "pedal_hat" | "phh" => 44,
        "open_hat" | "ohh" | "oh" | "open_hihat" => 46,
        "low_tom" | "lt" | "tom" => 41,
        "mid_tom" | "mt" => 45,
        "high_tom" | "ht" | "hi_tom" => 48,
        "crash" | "cr" | "cy" => 49,
        "ride" | "rd" => 51,
        "tambourine" | "tamb" => 54,
        "cowbell" | "cb" => 56,
        "shaker" | "maracas" | "sh" => 70,
        _ => return None,
    })
}

/// The name a grid row uses for a GM drum note (the first of [`drum_pitch`]'s names).
pub fn drum_name(pitch: u8) -> Option<&'static str> {
    Some(match pitch {
        36 => "kick",
        37 => "rim",
        38 => "snare",
        39 => "clap",
        41 => "low_tom",
        42 => "hat",
        44 => "pedal_hat",
        45 => "mid_tom",
        46 => "open_hat",
        48 => "high_tom",
        49 => "crash",
        51 => "ride",
        54 => "tambourine",
        56 => "cowbell",
        70 => "shaker",
        _ => return None,
    })
}

/// The grid character for a hit at `velocity`: `x` (0.8), `X` (full), `o` (0.5), else 1-9.
fn grid_char(velocity: f32) -> char {
    let near = |v: f32| (velocity - v).abs() < 0.03;
    if near(DEFAULT_VELOCITY) {
        'x'
    } else if velocity >= 0.97 {
        'X'
    } else if near(0.5) {
        'o'
    } else {
        let d = (velocity * 9.0).round().clamp(1.0, 9.0) as u32;
        char::from_digit(d, 10).unwrap_or('x')
    }
}

/// Notes as step-grid rows, the form [`parse_grid`] reads: one row per pitch (keyed by drum
/// name or note name), `steps` steps of `step` beats, a `|` every bar. Notes longer than a step
/// hold with `-`. Returns the rows (lowest pitch first) and how many notes start off the grid
/// (they are placed on the nearest step).
pub fn format_grid(
    notes: &[NoteSpec],
    length: Beats,
    step: Beats,
    bpb: f64,
    drums: bool,
) -> (Vec<(String, String)>, usize) {
    let steps = ((length / step) - EPS).ceil().max(1.0) as usize;
    let per_bar = ((bpb / step).round() as usize).max(1);
    let mut pitches: Vec<u8> = notes.iter().map(|n| n.pitch).collect();
    pitches.sort_unstable();
    pitches.dedup();
    let mut off = 0;
    let mut rows = Vec::new();
    for pitch in pitches {
        let mut cells = vec!['.'; steps];
        let mut mine: Vec<&NoteSpec> = notes.iter().filter(|n| n.pitch == pitch).collect();
        mine.sort_by(|a, b| a.start.total_cmp(&b.start));
        for n in mine {
            let at = n.start / step;
            if (at - at.round()).abs() > 1e-6 {
                off += 1;
            }
            let i = at.round().max(0.0) as usize;
            if i >= steps {
                continue;
            }
            cells[i] = grid_char(n.velocity);
            let held = ((n.length / step) - EPS).ceil().max(1.0) as usize;
            for c in cells.iter_mut().take((i + held).min(steps)).skip(i + 1) {
                if *c == '.' {
                    *c = '-';
                }
            }
        }
        let mut row = String::with_capacity(steps + steps / per_bar);
        for (i, c) in cells.iter().enumerate() {
            if i > 0 && i % per_bar == 0 {
                row.push('|');
            }
            row.push(*c);
        }
        let key = match drum_name(pitch).filter(|_| drums) {
            Some(d) => d.to_string(),
            None => pitch::name(pitch),
        };
        rows.push((key, row));
    }
    (rows, off)
}

/// A pitch from a note name, a MIDI number or a drum name.
pub fn parse_pitch(s: &str) -> Result<u8, String> {
    drum_pitch(s).map(Ok).unwrap_or_else(|| pitch::parse(s))
}

/// A pitch given as a JSON number or string.
pub fn pitch_value(v: &Value) -> Result<u8, String> {
    match v {
        Value::String(s) => parse_pitch(s),
        _ => v
            .as_u64()
            .filter(|n| *n <= 127)
            .map(|n| n as u8)
            .ok_or_else(|| format!("a pitch is a MIDI number 0..127 or a name like C4, got {v}")),
    }
}

/// A note velocity as tools and raw commands give it: 0..1 stays as it is; a MIDI velocity
/// (1..127) is divided by 127; anything else is refused. `studio-core` keeps notes at 0..1.
pub fn velocity_value(v: f64) -> Result<f32, String> {
    if !v.is_finite() || v < 0.0 || v > 127.0 {
        return Err(format!("velocity {v} must be 0..1 or 1..127"));
    }
    Ok(if v > 1.0 {
        (v / 127.0) as f32
    } else {
        v as f32
    })
}

fn parse_velocity(s: &str) -> Result<f32, String> {
    let v: f64 = s
        .trim()
        .parse()
        .map_err(|_| format!("velocity {s:?} is not a number"))?;
    velocity_value(v).map_err(|_| format!("velocity {s} must be 0..1 or 1..127"))
}

/// Notes parsed from text, with where the cursor ended (the pattern's length).
#[derive(Debug, Clone, PartialEq)]
pub struct Parsed {
    pub notes: Vec<NoteSpec>,
    pub end: Beats,
}

fn tokens(text: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut depth = 0;
    for c in text.chars() {
        match c {
            '[' => {
                depth += 1;
                cur.push(c);
            }
            ']' => {
                if depth == 0 {
                    return Err("a `]` without its `[`".into());
                }
                depth -= 1;
                cur.push(c);
            }
            c if depth > 0 && (c.is_whitespace() || c == ',') => cur.push(' '),
            c if c.is_whitespace() || c == ',' || c == '|' => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if depth > 0 {
        return Err("a `[` without its `]`".into());
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    Ok(out)
}

/// Parses note-list text (see the module docs).
pub fn parse_notes(text: &str, bpb: f64) -> Result<Parsed, String> {
    let mut notes: Vec<NoteSpec> = Vec::new();
    let mut cursor = 0.0;
    let mut length = 1.0;
    let mut end: f64 = 0.0;
    let mut last: Vec<usize> = Vec::new();
    for tok in tokens(text)? {
        let err = |e: String| format!("in {tok:?}: {e}");
        let (at, body) = match tok.split_once('=') {
            Some((a, b)) => {
                let a: f64 = a
                    .trim()
                    .parse()
                    .ok()
                    .filter(|x: &f64| *x >= 0.0)
                    .ok_or_else(|| err(format!("{a:?} before `=` must be a beat number")))?;
                (Some(a), b)
            }
            None => (None, tok.as_str()),
        };
        let (head, rest) = if let Some(inner) = body.strip_prefix('[') {
            let close = inner.find(']').ok_or_else(|| err("missing `]`".into()))?;
            (&inner[..close], &inner[close + 1..])
        } else {
            let cut = body.find([':', '@', '*']).unwrap_or(body.len());
            (&body[..cut], &body[cut..])
        };
        let mut velocity = DEFAULT_VELOCITY;
        let mut repeat = 1usize;
        let mut rest = rest;
        while !rest.is_empty() {
            let mark = rest.as_bytes()[0];
            let tail = &rest[1..];
            let cut = tail.find([':', '@', '*']).unwrap_or(tail.len());
            let val = &tail[..cut];
            match mark {
                b':' => length = parse_length(val, bpb).map_err(err)?,
                b'@' => velocity = parse_velocity(val).map_err(err)?,
                b'*' => {
                    repeat = val
                        .parse()
                        .ok()
                        .filter(|n| (1..=1024).contains(n))
                        .ok_or_else(|| err(format!("repeat {val:?} must be 1..1024")))?
                }
                _ => return Err(err(format!("unexpected {rest:?}"))),
            }
            rest = &tail[cut..];
        }
        if let Some(a) = at {
            cursor = a;
        }
        let head = head.trim();
        for _ in 0..repeat {
            match head {
                "r" | "R" | "_" | "rest" => {}
                "-" | "~" => {
                    if last.is_empty() {
                        return Err(err("a tie needs a note before it".into()));
                    }
                    for &i in &last {
                        notes[i].length += length;
                    }
                }
                _ => {
                    let names: Vec<&str> = head
                        .split(|c: char| c.is_whitespace() || c == '+')
                        .filter(|s| !s.is_empty())
                        .collect();
                    if names.is_empty() {
                        return Err(err("no note".into()));
                    }
                    last.clear();
                    for n in names {
                        let pitch = parse_pitch(n).map_err(err)?;
                        last.push(notes.len());
                        notes.push(NoteSpec {
                            pitch,
                            start: cursor,
                            length,
                            velocity,
                        });
                    }
                }
            }
            cursor += length;
            end = end.max(cursor);
        }
    }
    Ok(Parsed { notes, end })
}

/// Parses one grid row for one pitch; `step` is the length of a step in beats.
pub fn parse_grid(pattern: &str, pitch: u8, step: Beats) -> Result<Parsed, String> {
    let mut notes: Vec<NoteSpec> = Vec::new();
    let mut i = 0usize;
    let mut held = false;
    for c in pattern.chars() {
        let vel = match c {
            ' ' | '|' | '\t' | '\n' => continue,
            'x' => Some(DEFAULT_VELOCITY),
            'X' => Some(1.0),
            'o' | 'O' => Some(0.5),
            '1'..='9' => Some(c.to_digit(10).unwrap() as f32 / 9.0),
            '.' => {
                held = false;
                None
            }
            '-' | '_' | '=' => {
                if held {
                    if let Some(n) = notes.last_mut() {
                        n.length += step;
                    }
                }
                None
            }
            _ => {
                return Err(format!(
                    "grid {pattern:?}: {c:?} is not a step (x X o 1-9 hit, . rest, - tie)"
                ))
            }
        };
        if let Some(velocity) = vel {
            notes.push(NoteSpec {
                pitch,
                start: i as f64 * step,
                length: step,
                velocity,
            });
            held = true;
        }
        i += 1;
    }
    Ok(Parsed {
        notes,
        end: i as f64 * step,
    })
}

/// The note specs of a clip's notes.
pub fn specs(notes: &[Note]) -> Vec<NoteSpec> {
    notes
        .iter()
        .map(|n| NoteSpec {
            pitch: n.pitch,
            start: n.start,
            length: n.length,
            velocity: n.velocity,
        })
        .collect()
}

/// Notes as note-list text that [`parse_notes`] reads back to the same notes.
pub fn format_notes(notes: &[NoteSpec]) -> String {
    let mut sorted: Vec<&NoteSpec> = notes.iter().collect();
    sorted.sort_by(|a, b| {
        a.start
            .total_cmp(&b.start)
            .then(a.length.total_cmp(&b.length))
            .then(a.velocity.total_cmp(&b.velocity))
            .then(a.pitch.cmp(&b.pitch))
    });
    // Notes sharing start, length and velocity become one chord token.
    let mut groups: Vec<Vec<&NoteSpec>> = Vec::new();
    for n in sorted {
        match groups.last_mut() {
            Some(g)
                if (g[0].start - n.start).abs() < EPS
                    && (g[0].length - n.length).abs() < EPS
                    && (g[0].velocity - n.velocity).abs() < 1e-4 =>
            {
                g.push(n)
            }
            _ => groups.push(vec![n]),
        }
    }
    let mut out: Vec<String> = Vec::new();
    let mut cursor = 0.0;
    let mut length = 1.0;
    for g in groups {
        let (start, len, vel) = (g[0].start, g[0].length, g[0].velocity);
        let mut tok = String::new();
        if start > cursor + EPS {
            let gap = start - cursor;
            if (gap - length).abs() < EPS {
                out.push("r".into());
            } else {
                out.push(format!("r:{}", num(gap)));
                length = gap;
            }
        } else if start < cursor - EPS {
            tok.push_str(&format!("{}=", num(start)));
        }
        if g.len() == 1 {
            tok.push_str(&pitch::name(g[0].pitch));
        } else {
            let names: Vec<String> = g.iter().map(|n| pitch::name(n.pitch)).collect();
            tok.push_str(&format!("[{}]", names.join(" ")));
        }
        if (len - length).abs() > EPS {
            tok.push_str(&format!(":{}", num(len)));
            length = len;
        }
        if (vel - DEFAULT_VELOCITY).abs() > 1e-3 {
            tok.push_str(&format!("@{}", num(vel as f64)));
        }
        out.push(tok);
        cursor = start + len;
    }
    out.join(" ")
}

/// Notes from a tool's arguments: `notes` as text or as an array of
/// `{pitch, start, length, velocity?}` (pitch a number or name), or `grid` as a string (with
/// `pitch`) or an object of rows (`{"kick": "x...x...", "hat": "..x...x."}`), steps of `step`
/// (default 1/16). `None` when neither is given.
pub fn notes_arg(args: &Value, bpb: f64) -> Result<Option<Parsed>, String> {
    if let Some(v) = args.get("notes").filter(|v| !v.is_null()) {
        return match v {
            Value::String(s) => parse_notes(s, bpb)
                .map(Some)
                .map_err(|e| format!("`notes`: {e}")),
            Value::Array(items) => {
                let mut notes = Vec::new();
                for (i, it) in items.iter().enumerate() {
                    notes.push(note_object(it, bpb).map_err(|e| format!("`notes[{i}]`: {e}"))?);
                }
                let end = notes
                    .iter()
                    .map(|n| n.start + n.length)
                    .fold(0.0, f64::max);
                Ok(Some(Parsed { notes, end }))
            }
            _ => Err(
                "`notes` is text like \"C4:1 E4:0.5\" or an array of {pitch, start, length, velocity}"
                    .into(),
            ),
        };
    }
    let Some(grid) = args.get("grid").filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    let step = length_arg(args, "step", bpb)?.unwrap_or(0.25);
    match grid {
        Value::String(s) => {
            let pitch = match args.get("pitch") {
                Some(p) if !p.is_null() => pitch_value(p)?,
                _ => {
                    return Err(
                        "a `grid` string needs `pitch` (C4, 36, kick...), or give rows: {\"kick\": \"x...\"}"
                            .into(),
                    )
                }
            };
            parse_grid(s, pitch, step).map(Some)
        }
        Value::Object(rows) => {
            let mut all = Parsed {
                notes: Vec::new(),
                end: 0.0,
            };
            for (k, row) in rows {
                let pitch = parse_pitch(k).map_err(|e| format!("grid row {k:?}: {e}"))?;
                let row = row
                    .as_str()
                    .ok_or_else(|| format!("grid row {k:?} must be a string like \"x...\""))?;
                let p = parse_grid(row, pitch, step)?;
                all.notes.extend(p.notes);
                all.end = all.end.max(p.end);
            }
            all.notes
                .sort_by(|a, b| a.start.total_cmp(&b.start).then(a.pitch.cmp(&b.pitch)));
            Ok(Some(all))
        }
        _ => Err("`grid` is a string (with `pitch`) or an object of rows".into()),
    }
}

fn note_object(v: &Value, bpb: f64) -> Result<NoteSpec, String> {
    let pitch = pitch_value(v.get("pitch").unwrap_or(&Value::Null))?;
    let start = v
        .get("start")
        .and_then(Value::as_f64)
        .filter(|x| *x >= 0.0)
        .ok_or("`start` (beats from the clip start, >= 0) is required")?;
    let length = length_arg(v, "length", bpb)?.ok_or("`length` is required")?;
    let velocity = match v.get("velocity") {
        None | Some(Value::Null) => DEFAULT_VELOCITY,
        Some(x) => parse_velocity(&x.to_string())?,
    };
    Ok(NoteSpec {
        pitch,
        start,
        length,
        velocity,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn rounding_for_replies() {
        assert_eq!(round(-11.600616455078125, 1), -11.6);
        assert_eq!(round(-0.04, 1), 0.0);
        assert_eq!(f32_num(0.2), 0.2);
        assert_eq!(f32_num(12345.678), 12345.7);
        assert_eq!(f32_num(-0.001234567), -0.00123457);
        assert_eq!(f32_num(0.0), 0.0);
        assert_eq!(json!(f32_num(0.7)).to_string(), "0.7");
    }

    fn sorted(mut v: Vec<NoteSpec>) -> Vec<NoteSpec> {
        v.sort_by(|x, y| x.start.total_cmp(&y.start).then(x.pitch.cmp(&y.pitch)));
        v
    }

    #[test]
    fn note_text_parses_and_round_trips() {
        let p = parse_notes("C4:1 E4:0.5 G4 | r [C4 E4 G4]:2@0.5 - B3:1/8*2", 4.0).unwrap();
        let starts: Vec<f64> = p.notes.iter().map(|n| n.start).collect();
        assert_eq!(starts, vec![0.0, 1.0, 1.5, 2.5, 2.5, 2.5, 6.5, 7.0]);
        assert_eq!(p.notes[3].length, 4.0, "the tie extends the chord");
        assert_eq!(p.notes[3].velocity, 0.5);
        assert_eq!(p.notes[6].length, 0.5);
        assert_eq!(p.end, 7.5);
        let text = format_notes(&p.notes);
        let back = parse_notes(&text, 4.0).unwrap();
        assert_eq!(sorted(p.notes.clone()), sorted(back.notes), "{text}");
        assert!(parse_notes("C4:1 H4", 4.0).unwrap_err().contains("H4"));
        // Overlapping notes get explicit positions.
        let o = parse_notes("C4:4 1=E4:1", 4.0).unwrap();
        assert_eq!(o.notes[1].start, 1.0);
        let back = parse_notes(&format_notes(&o.notes), 4.0).unwrap();
        assert_eq!(sorted(back.notes), sorted(o.notes));
    }

    #[test]
    fn velocities_take_unit_and_midi_scales() {
        assert_eq!(velocity_value(0.0).unwrap(), 0.0);
        assert_eq!(velocity_value(0.5).unwrap(), 0.5);
        assert_eq!(velocity_value(1.0).unwrap(), 1.0);
        assert!((velocity_value(100.0).unwrap() as f64 - 100.0 / 127.0).abs() < 1e-6);
        assert_eq!(velocity_value(127.0).unwrap(), 1.0);
        for bad in [-1.0, 127.5, 128.0, f64::NAN, f64::INFINITY] {
            let e = velocity_value(bad).unwrap_err();
            assert!(e.contains("0..1 or 1..127"), "{bad}: {e}");
        }
        assert_eq!(
            parse_velocity("100").unwrap(),
            velocity_value(100.0).unwrap()
        );
        assert_eq!(parse_velocity("0.25").unwrap(), 0.25);
        assert!(parse_velocity("128")
            .unwrap_err()
            .contains("0..1 or 1..127"));
    }

    #[test]
    fn grids_positions_and_lengths() {
        let g = parse_grid("x..X|o-..", 36, 0.25).unwrap();
        assert_eq!(g.notes.len(), 3);
        assert_eq!(g.notes[1].velocity, 1.0);
        assert_eq!(g.notes[2].length, 0.5);
        assert_eq!(g.end, 2.0);
        assert_eq!(parse_position(&json!("2.3"), 4.0).unwrap(), 6.0);
        assert_eq!(parse_position(&json!("1.1.3"), 4.0).unwrap(), 0.5);
        assert_eq!(parse_position(&json!(5.5), 4.0).unwrap(), 5.5);
        assert_eq!(format_position(6.5, 4.0), "2.3.3");
        assert_eq!(parse_length("2 bars", 3.0).unwrap(), 6.0);
        assert_eq!(parse_length("1/8.", 4.0).unwrap(), 0.75);
        assert_eq!(round_up_to_bar(4.5, 4.0), 8.0);
        let rows = notes_arg(&json!({ "grid": { "kick": "x...", "hat": "..x." } }), 4.0)
            .unwrap()
            .unwrap();
        assert_eq!(
            rows.notes.iter().map(|n| n.pitch).collect::<Vec<_>>(),
            vec![36, 42]
        );
    }
}
