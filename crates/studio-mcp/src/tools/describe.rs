//! describe_project: the arrangement, sounds and mix as readable text, so an agent can take in
//! a whole project at a glance instead of reading the full JSON of get_project.

use crate::notation::{format_notes, format_position, num, specs, Bars, Meter};
use crate::theory::chord::{Chord, QUALITIES};
use crate::theory::scale::detect_key;
use crate::{args, catalog, pitch, resolve, Ctx, Tool};
use serde_json::{json, Value};
use studio_core::{Beats, ClipContent, Device, Id, Note, Project, Track, TrackKind};

pub fn tools() -> Vec<Tool> {
    vec![Tool {
        name: "describe_project",
        description: "A readable summary of the whole project, as markdown text: tempo, meter, length in bars, \
loop region, sections (markers) and an estimated key; then one block per track with its instrument and the \
parameters changed from their defaults, effects chain, volume (dB), pan, mute/solo, an activity strip with \
one character per bar (`#` notes start in that bar, `-` a clip is there but no note starts, `.` nothing; `|` \
every 4 bars), note count, pitch range, and for chordal tracks the chord heard in each bar \
(\"C | Am | F | G\", `–` silent, `?` unnamed). Ends with the master chain. `detail` \"brief\" (default) keeps \
it short; \"full\" also lists every clip with its id, position (bar.beat, 1-based), length in bars and its \
notes in the compact note text that add_notes and set_notes accept. `track` limits the output to one track \
(name or id). Read it first to orient yourself, and again after a batch of edits to check the arrangement \
reads as intended; use get_project when you need device or note ids.",
        input_schema: || json!({
            "type": "object",
            "properties": {
                "detail": { "type": "string", "enum": ["brief", "full"], "description": "brief (default) or full (adds every clip's notes)" },
                "track": { "type": ["string", "integer"], "description": "Only this track: its name or id" }
            }
        }),
        call: describe_project,
    }]
}

fn describe_project(ctx: &mut Ctx, args: &Value) -> Result<Value, String> {
    let full = match args::opt_str(args, "detail")?.unwrap_or("brief") {
        "brief" => false,
        "full" => true,
        d => return Err(format!("`detail` is \"brief\" or \"full\", got {d:?}")),
    };
    let p = ctx.session.project();
    let only = match args.get("track").filter(|v| !v.is_null()) {
        Some(v) => Some(resolve::track(p, v)?),
        None => None,
    };
    Ok(Value::String(describe(p, full, only)))
}

/// The 0-based bar `beat` is in.
fn bar_index(ruler: &Bars, beat: f64) -> usize {
    (ruler.locate(beat).0 - 1.0).max(0.0) as usize
}

/// How many bars it takes to reach `beat`, the last one counted whole.
fn bar_count(ruler: &Bars, beat: f64) -> usize {
    (ruler.between(0.0, beat) - 1e-6).ceil().max(0.0) as usize
}

/// The markdown summary of `p`. `only` limits the track blocks to one track.
pub fn describe(p: &Project, full: bool, only: Option<Id>) -> String {
    let ruler = Bars::of(p);
    let length = p.length_beats();
    let bars = bar_count(&ruler, length);
    let mut out = String::new();
    let name = if p.name.is_empty() {
        "Untitled"
    } else {
        &p.name
    };
    out.push_str(&format!(
        "# {name}\n{} BPM, {}/{}, {bars} bar{} ({:.1} s)",
        num(p.tempo_bpm),
        p.time_signature.0,
        p.time_signature.1,
        if bars == 1 { "" } else { "s" },
        p.beats_to_seconds(length),
    ));
    if let Some(key) = key_estimate(p, None) {
        out.push_str(&format!(", key ≈ {key}"));
    }
    out.push('\n');
    if !p.tempo_changes.is_empty() {
        let shown: Vec<String> = p
            .tempo_changes
            .iter()
            .take(8)
            .map(|c| format!("{} → {}", format_position(c.beat, &ruler), num(c.bpm)))
            .collect();
        let more = p.tempo_changes.len().saturating_sub(shown.len());
        out.push_str(&format!(
            "Tempo changes: {}{}\n",
            shown.join(", "),
            if more > 0 {
                format!(" and {more} more (get_tempo_map)")
            } else {
                String::new()
            }
        ));
    }
    if !p.meter_changes.is_empty() {
        let shown: Vec<String> = p
            .meter_changes
            .iter()
            .map(|c| {
                format!(
                    "{}/{} from bar {}",
                    c.numerator,
                    c.denominator,
                    ruler.locate(c.beat).0
                )
            })
            .collect();
        out.push_str(&format!("Meter changes: {}\n", shown.join(", ")));
    }
    if let Some((a, b)) = p.loop_region {
        out.push_str(&format!(
            "Loop: {} to {}\n",
            format_position(a, &ruler),
            format_position(b, &ruler)
        ));
    }
    if !p.markers.is_empty() {
        let mut markers: Vec<_> = p.markers.iter().collect();
        markers.sort_by(|a, b| a.beat.total_cmp(&b.beat));
        let list: Vec<String> = markers
            .iter()
            .map(|m| format!("{} @ bar {}", m.name, ruler.locate(m.beat).0))
            .collect();
        out.push_str(&format!("Sections: {}\n", list.join(", ")));
    }
    if p.tracks.is_empty() {
        out.push_str("\nNo tracks yet: create_track adds one with an instrument.\n");
    }
    let soloed = p.tracks.iter().any(|t| t.solo);
    for t in p.tracks.iter().filter(|t| only.is_none_or(|id| id == t.id)) {
        out.push('\n');
        track_block(&mut out, p, t, bars, full, soloed);
    }
    if only.is_none() {
        out.push_str(&format!(
            "\n## Master\nvolume {} dB",
            num(p.master.volume_db as f64)
        ));
        if p.master.effects.is_empty() {
            out.push_str(", no effects\n");
        } else {
            out.push_str(&format!("\neffects: {}\n", chain(&p.master.effects)));
        }
    }
    out
}

fn chain(effects: &[Device]) -> String {
    effects
        .iter()
        .map(device_line)
        .collect::<Vec<_>>()
        .join(" → ")
}

fn track_block(out: &mut String, p: &Project, t: &Track, bars: usize, full: bool, soloed: bool) {
    let ruler = Bars::of(p);
    let mut flags = Vec::new();
    if t.mute {
        flags.push("MUTED");
    }
    if t.solo {
        flags.push("SOLO");
    } else if soloed && !t.mute {
        flags.push("silent: another track is soloed");
    }
    out.push_str(&format!(
        "## {} (id {}){}\n",
        t.name,
        t.id,
        if flags.is_empty() {
            String::new()
        } else {
            format!(" [{}]", flags.join(", "))
        }
    ));
    match (&t.instrument, t.kind) {
        (Some(d), _) => out.push_str(&format!("instrument: {}\n", device_line(d))),
        (None, TrackKind::Group) => {
            let members: Vec<&str> = p
                .tracks
                .iter()
                .filter(|m| m.group == Some(t.id))
                .map(|m| m.name.as_str())
                .collect();
            out.push_str(&format!(
                "group bus of: {}\n",
                if members.is_empty() {
                    "no tracks".to_string()
                } else {
                    members.join(", ")
                }
            ));
        }
        (None, TrackKind::Return) => out.push_str("return bus (plays what tracks send it)\n"),
        (None, _) => out.push_str("instrument: none (audio track)\n"),
    }
    if let Some(g) = t.group.and_then(|g| p.track(g)) {
        out.push_str(&format!("in group: {} (id {})\n", g.name, g.id));
    }
    if !t.bus.effects.is_empty() {
        out.push_str(&format!("effects: {}\n", chain(&t.bus.effects)));
    }
    let words = super::semantic::track_words(t);
    if !words.is_empty() {
        out.push_str(&format!(
            "sound: {} (apply_adjective changes it)\n",
            words.join(", ")
        ));
    }
    out.push_str(&format!(
        "mix: {} dB, pan {}\n",
        num(t.bus.volume_db as f64),
        pan_text(t.bus.pan)
    ));

    let clips = resolve::clips_of(p, t.id);
    if clips.is_empty() {
        out.push_str("no clips\n");
        return;
    }
    // Notes in song time, and which bars hold a clip.
    let mut notes: Vec<Note> = Vec::new();
    let mut has_clip = vec![false; bars];
    let mut audio = 0;
    for c in &clips {
        let first = bar_index(&ruler, c.start);
        let last = bar_count(&ruler, c.start + c.length);
        for b in has_clip.iter_mut().take(last.min(bars)).skip(first) {
            *b = true;
        }
        match &c.content {
            ClipContent::Midi { notes: ns } => notes.extend(
                ns.iter()
                    .filter(|n| n.start < c.length - 1e-9)
                    .map(|n| Note {
                        start: n.start + c.start,
                        length: n.length.min(c.length - n.start),
                        ..n.clone()
                    }),
            ),
            ClipContent::Audio { .. } => audio += 1,
        }
    }
    let mut active = vec![false; bars];
    for n in &notes {
        let b = bar_index(&ruler, n.start);
        if b < bars {
            active[b] = true;
        }
    }
    for (b, a) in active.iter_mut().enumerate() {
        // Audio clips have no notes: count the bars they cover as playing.
        if audio > 0 && has_clip[b] && notes.is_empty() {
            *a = true;
        }
    }
    let strip: String = (0..bars)
        .map(|b| {
            let ch = if active[b] {
                '#'
            } else if has_clip[b] {
                '-'
            } else {
                '.'
            };
            if b > 0 && b % 4 == 0 {
                format!("|{ch}")
            } else {
                ch.to_string()
            }
        })
        .collect();
    out.push_str(&format!(
        "{} clip{}{}, {} note{}",
        clips.len(),
        if clips.len() == 1 { "" } else { "s" },
        if audio > 0 {
            format!(" ({audio} audio)")
        } else {
            String::new()
        },
        notes.len(),
        if notes.len() == 1 { "" } else { "s" },
    ));
    let drums = is_drums(t);
    if let (Some(lo), Some(hi)) = (
        notes.iter().map(|n| n.pitch).min(),
        notes.iter().map(|n| n.pitch).max(),
    ) {
        out.push_str(&format!(", {} to {}", pitch::name(lo), pitch::name(hi)));
        if drums {
            out.push_str(" (drums)");
        } else if let Some(key) = key_estimate(p, Some(&notes)) {
            out.push_str(&format!(", key ≈ {key}"));
        }
    }
    out.push('\n');
    if bars > 0 {
        out.push_str(&format!("bars: {strip}\n"));
    }
    if !drums && polyphony(&notes) >= 2.5 {
        let chords: Vec<String> = (0..bars)
            .map(|b| {
                let (a, e) = (ruler.bar(b as f64 + 1.0).0, ruler.bar(b as f64 + 2.0).0);
                chord_in(&notes, a, e).unwrap_or_else(|| "–".into())
            })
            .collect();
        // Leave out trailing silence so the line stays short.
        let used = chords.iter().rposition(|c| c != "–").map_or(0, |i| i + 1);
        if used > 0 {
            out.push_str(&format!("chords: {}\n", chords[..used].join(" | ")));
        }
    }
    if full {
        for c in &clips {
            let body = match &c.content {
                ClipContent::Midi { notes } if notes.is_empty() => "(empty)".to_string(),
                ClipContent::Midi { notes } => format_notes(&specs(notes)),
                ClipContent::Audio {
                    source,
                    gain_db,
                    warp,
                    ..
                } => {
                    let mut s = format!("audio {source}, {} dB", num(*gain_db as f64));
                    if let Some(w) = super::warp::summary(warp) {
                        s.push_str(&format!(", {w}"));
                    }
                    s
                }
            };
            out.push_str(&format!(
                "- clip \"{}\" (id {}) at {}, {} bars: {}\n",
                c.name,
                c.id,
                format_position(c.start, &ruler),
                num(ruler.between(c.start, c.start + c.length)),
                body
            ));
        }
    }
}

/// `Poly Synth "Warm Pad" (cutoff 1200, res 0.4)`: the device, its name when it differs from
/// the kind's, the params set away from their defaults (up to six), `[bypassed]` when it is.
fn device_line(d: &Device) -> String {
    let info = catalog::info(&d.kind);
    let kind_name = info.map_or(d.kind.as_str(), |i| i.name);
    let mut s = if d.name.is_empty() || d.name == kind_name {
        format!("{kind_name} ({})", d.kind)
    } else {
        format!("{kind_name} \"{}\" ({})", d.name, d.kind)
    };
    if let Some(info) = info {
        let changed: Vec<String> = info
            .params
            .iter()
            .filter_map(|pi| {
                let v = *d.params.get(pi.id)?;
                let span = (pi.max - pi.min).abs().max(1e-6);
                ((v - pi.default).abs() / span > 1e-3).then(|| {
                    if pi.choices.is_empty() {
                        format!("{} {}", pi.id, num(v as f64))
                    } else {
                        let i = (v.round().max(0.0) as usize).min(pi.choices.len() - 1);
                        format!("{} {}", pi.id, pi.choices[i])
                    }
                })
            })
            .collect();
        if !changed.is_empty() {
            let shown = changed.len().min(6);
            s.push_str(&format!(" {{{}", changed[..shown].join(", ")));
            if changed.len() > shown {
                s.push_str(&format!(", +{} more", changed.len() - shown));
            }
            s.push('}');
        }
    }
    if d.bypass {
        s.push_str(" [bypassed]");
    }
    s
}

fn pan_text(pan: f32) -> String {
    if pan.abs() < 0.005 {
        "center".into()
    } else if pan < 0.0 {
        format!("{}% L", (-pan * 100.0).round())
    } else {
        format!("{}% R", (pan * 100.0).round())
    }
}

pub(crate) fn is_drums(t: &Track) -> bool {
    t.instrument.as_ref().is_some_and(|d| {
        let k = d.kind.to_ascii_lowercase();
        k.contains("drum") || k.contains("808") || k.contains("909") || k.contains("perc")
    })
}

/// Average number of notes sounding at each note start: about 2.5 or more reads as chords.
fn polyphony(notes: &[Note]) -> f64 {
    if notes.is_empty() {
        return 0.0;
    }
    let total: usize = notes
        .iter()
        .map(|a| {
            notes
                .iter()
                .filter(|b| b.start <= a.start + 1e-6 && b.start + b.length > a.start + 1e-6)
                .count()
        })
        .sum();
    total as f64 / notes.len() as f64
}

/// The chord that names the notes sounding in `[a, b)`: the pitch classes held for a real part
/// of the span, matched exactly against the chord qualities. Inversions name the root (voice-led
/// pads are inverted all the time); where a set has two readings (C6 and Am7) the bass note
/// decides. `?` when notes sound but no chord matches; `None` when silent.
fn chord_in(notes: &[Note], a: Beats, b: Beats) -> Option<String> {
    let mut weight = [0.0f64; 12];
    let mut bass: Option<u8> = None;
    for n in notes {
        let overlap = (n.start + n.length).min(b) - n.start.max(a);
        if overlap > 1e-6 {
            weight[(n.pitch % 12) as usize] += overlap;
            bass = Some(bass.map_or(n.pitch, |p| p.min(n.pitch)));
        }
    }
    let max = weight.iter().cloned().fold(0.0, f64::max);
    if max <= 0.0 {
        return None;
    }
    let set: Vec<u8> = (0..12u8)
        .filter(|&pc| weight[pc as usize] >= max * 0.3)
        .collect();
    let bass_pc = bass.map(|p| p % 12);
    let mut best: Option<(i32, String)> = None;
    for &root in &set {
        for (suffix, intervals) in QUALITIES {
            let mut classes: Vec<u8> = intervals.iter().map(|i| (root + i) % 12).collect();
            classes.sort_unstable();
            classes.dedup();
            if classes != set {
                continue;
            }
            let Some(chord) = Chord::new(root, suffix) else {
                continue;
            };
            let score = if Some(root) == bass_pc { 100 } else { 0 } - suffix.len() as i32;
            if best.as_ref().is_none_or(|(s, _)| score > *s) {
                best = Some((score, chord.name()));
            }
        }
    }
    Some(best.map_or_else(|| "?".to_string(), |(_, n)| n))
}

/// `A minor (0.82)`: the best-fitting key for these notes (or every pitched, unmuted note of the
/// project), weighted by duration, with its correlation. `None` with under 8 notes or no clear
/// fit.
fn key_estimate(p: &Project, notes: Option<&[Note]>) -> Option<String> {
    let mut hist = [0.0f64; 12];
    let mut count = 0;
    let mut add = |n: &Note| {
        hist[(n.pitch % 12) as usize] += n.length.max(0.05);
        count += 1;
    };
    match notes {
        Some(ns) => ns.iter().for_each(&mut add),
        None => {
            for t in p.tracks.iter().filter(|t| !is_drums(t) && !t.mute) {
                for c in resolve::clips_of(p, t.id) {
                    if let ClipContent::Midi { notes } = &c.content {
                        notes.iter().for_each(&mut add);
                    }
                }
            }
        }
    }
    if count < 8 {
        return None;
    }
    let (key, r) = detect_key(&hist).into_iter().next()?;
    (r > 0.5).then(|| format!("{} ({:.2})", key.name(), r))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    fn text(v: &serde_json::Value) -> String {
        v["text"]
            .as_str()
            .expect("describe_project answers text")
            .to_string()
    }

    #[test]
    fn describes_tracks_activity_and_chords() {
        let mut s = Studio::new();
        assert!(text(&s.ok("describe_project", json!({}))).contains("No tracks yet"));

        s.ok(
            "create_track",
            json!({ "name": "Keys", "instrument": "synth.poly" }),
        );
        s.ok(
            "write_chords",
            json!({ "track": "Keys", "key": "C major", "progression": "I vi IV V" }),
        );
        let t = text(&s.ok("describe_project", json!({})));
        assert!(t.contains("## Keys"), "{t}");
        assert!(t.contains("bars: ####"), "{t}");
        assert!(t.contains("chords: C | Am | F | G"), "{t}");
        assert!(t.contains("## Master"), "{t}");

        let full = text(&s.ok(
            "describe_project",
            json!({ "detail": "full", "track": "Keys" }),
        ));
        assert!(full.contains("- clip"), "{full}");
        assert!(!full.contains("## Master"), "{full}");
        assert!(s
            .call("describe_project", json!({ "detail": "huge" }))
            .is_err());
        assert!(s
            .call("describe_project", json!({ "track": "Nope" }))
            .is_err());
    }

    #[test]
    fn shows_changed_params_mute_and_solo() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Bass", "instrument": "synth.mono" }),
        );
        s.ok(
            "create_track",
            json!({ "name": "Lead", "instrument": "synth.mono" }),
        );
        s.ok("update_track", json!({ "track": "Lead", "solo": true }));
        let t = text(&s.ok("describe_project", json!({})));
        assert!(t.contains("## Lead (id"), "{t}");
        assert!(t.contains("[SOLO]"), "{t}");
        assert!(t.contains("another track is soloed"), "{t}");
    }
}
