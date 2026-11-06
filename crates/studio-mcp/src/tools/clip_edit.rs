//! Cutting and gluing clips, the way a DAW's knife and glue tools do: `split_clip` cuts a clip
//! at one or more song positions (or into equal pieces), `join_clips` glues a track's MIDI clips
//! into one. Each is one undoable step, built from the ordinary clip and note commands.

use crate::notation::{beats_per_bar, format_position, parse_position};
use crate::plan::{reply, Plan};
use crate::{args, resolve, Ctx, Tool};
use serde_json::{json, Value};
use studio_core::{Beats, Clip, ClipContent, Command, Id, Note, NoteSpec, Project};

/// Cuts closer than this (beats) to a clip edge or to each other are refused.
const MIN_PIECE: Beats = 1.0 / 64.0;
/// The most pieces one split may make.
const MAX_PIECES: usize = 256;

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "split_clip",
            description: "Cut a clip into pieces in one undoable step, like a DAW's knife: at `at` (one song position or a list, beats or \"bar.beat\", strictly inside the clip) or into pieces of `every` (bars, e.g. 1 or 0.5) from the clip's start. MIDI notes go to the piece they start in, and a note crossing a cut is shortened to end at it. Audio pieces play on from where the sample was cut (their offset follows the tempo map); the fade-out stays on the last piece, the fade-in on the first. Each piece keeps the clip's name. Returns the pieces in order, first the original clip: {id, start, length (beats), notes}. Example: {\"clip\": 4, \"at\": [\"5.1\", \"9.1\"]}.",
            input_schema: || json!({ "type": "object", "properties": {
                "clip": { "type": ["integer", "string"], "description": "Clip id or name" },
                "at": { "description": "Song position(s) to cut at: beats or \"bar.beat\", or a list of them" },
                "every": { "type": "number", "description": "Or cut into pieces this many bars long, from the clip's start" },
            }, "required": ["clip"] }),
            call: split_clip,
        },
        Tool {
            name: "join_clips",
            description: "Glue MIDI clips of one track into one clip in one undoable step, like a DAW's glue/consolidate: `clips` lists at least two (ids or names). The result is the earliest clip, spanning from the first clip's start to the last one's end, holding every note at its place in the song (gaps between clips become silence; where clips overlap both sets of notes are kept); the others are removed. Returns the joined clip {id, start, length, notes}.",
            input_schema: || json!({ "type": "object", "properties": {
                "clips": { "type": "array", "items": { "type": ["integer", "string"] }, "description": "Clip ids or names, two or more, all on one track" },
            }, "required": ["clips"] }),
            call: join_clips,
        },
    ]
}

fn spec(n: &Note) -> NoteSpec {
    NoteSpec {
        pitch: n.pitch,
        start: n.start,
        length: n.length,
        velocity: n.velocity,
    }
}

fn note_count(p: &Project, id: Id) -> usize {
    match p.clip(id).map(|c| &c.content) {
        Some(ClipContent::Midi { notes }) => notes.len(),
        _ => 0,
    }
}

fn piece_json(p: &Project, id: Id, bpb: f64) -> Value {
    let c = p.clip(id);
    json!({
        "id": id,
        "start": c.map(|c| format_position(c.start, bpb)),
        "start_beats": c.map(|c| c.start),
        "length": c.map(|c| c.length),
        "notes": note_count(p, id),
    })
}

/// The song positions to cut `c` at, sorted, each strictly inside it and apart from the others.
fn cuts(c: &Clip, a: &Value, bpb: f64) -> Result<Vec<Beats>, String> {
    let at = a.get("at").filter(|v| !v.is_null());
    let every = args::opt_f64(a, "every")?;
    let end = c.start + c.length;
    let mut cuts: Vec<Beats> = match (at, every) {
        (Some(_), Some(_)) => return Err("give `at` or `every`, not both".into()),
        (None, None) => return Err("give `at` (where to cut) or `every` (bars per piece)".into()),
        (Some(Value::Array(list)), None) => list
            .iter()
            .map(|v| parse_position(v, bpb))
            .collect::<Result<_, _>>()?,
        (Some(v), None) => vec![parse_position(v, bpb)?],
        (None, Some(bars)) => {
            let step = bars * bpb;
            if !step.is_finite() || step < MIN_PIECE {
                return Err(format!(
                    "`every` must be a positive number of bars, got {bars}"
                ));
            }
            let pieces = (c.length / step - 1e-9).ceil();
            if pieces > MAX_PIECES as f64 {
                return Err(format!("that makes {pieces} pieces; at most {MAX_PIECES}"));
            }
            (1..pieces as usize)
                .map(|i| c.start + i as f64 * step)
                .collect()
        }
    };
    if cuts.len() >= MAX_PIECES {
        return Err(format!("at most {} cuts", MAX_PIECES - 1));
    }
    cuts.sort_by(f64::total_cmp);
    cuts.dedup_by(|b, a| (*b - *a).abs() < MIN_PIECE);
    let mut prev = c.start;
    for &x in &cuts {
        if !(x - c.start >= MIN_PIECE && end - x >= MIN_PIECE) || x - prev < MIN_PIECE {
            return Err(format!(
                "cannot cut at {}: the clip runs {}..{}; cuts go strictly inside it",
                format_position(x, bpb),
                format_position(c.start, bpb),
                format_position(end, bpb)
            ));
        }
        prev = x;
    }
    if cuts.is_empty() {
        return Err("nothing to cut: the clip is shorter than one piece".into());
    }
    Ok(cuts)
}

fn split_clip(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let bpb = beats_per_bar(p.time_signature);
    let id = resolve::clip_arg(p, a, "clip")?;
    let c = p.clip(id).unwrap().clone();
    let cuts = cuts(&c, a, bpb)?;
    let end = c.start + c.length;
    // Piece boundaries in song time: [start, cut1), [cut1, cut2), ..., [cutN, end).
    let mut bounds = vec![c.start];
    bounds.extend(&cuts);
    bounds.push(end);

    let mut plan = Plan::new(ctx);
    let mut pieces = vec![id];
    // Copies first (each a duplicate of the untouched original), then trim the original.
    for w in bounds.windows(2).skip(1) {
        let (from, to) = (w[0], w[1]);
        let piece = plan.create(Command::DuplicateClip {
            clip: id,
            start: Some(from),
        })?;
        plan.push(Command::ResizeClip {
            clip: piece,
            length: to - from,
        })?;
        pieces.push(piece);
    }
    plan.push(Command::ResizeClip {
        clip: id,
        length: bounds[1] - c.start,
    })?;
    match &c.content {
        ClipContent::Midi { notes } => {
            for (piece, w) in pieces.iter().zip(bounds.windows(2)) {
                let (from, to) = (w[0] - c.start, w[1] - c.start);
                let mine: Vec<NoteSpec> = notes
                    .iter()
                    .filter(|n| n.start >= from - 1e-9 && n.start < to - 1e-9)
                    .map(|n| NoteSpec {
                        start: n.start - from,
                        length: n.length.min(to - n.start),
                        ..spec(n)
                    })
                    .collect();
                plan.push(Command::SetNotes {
                    clip: *piece,
                    notes: mine,
                })?;
            }
        }
        ClipContent::Audio {
            offset_seconds,
            fade_in_beats,
            fade_out_beats,
            ..
        } => {
            let last = pieces.len() - 1;
            for (i, (piece, w)) in pieces.iter().zip(bounds.windows(2)).enumerate() {
                let into = p.beats_to_seconds(w[0]) - p.beats_to_seconds(c.start);
                plan.push(Command::SetAudioClip {
                    clip: *piece,
                    offset_seconds: Some(offset_seconds + into),
                    gain_db: None,
                    fade_in_beats: Some(if i == 0 { *fade_in_beats } else { 0.0 }),
                    fade_out_beats: Some(if i == last { *fade_out_beats } else { 0.0 }),
                })?;
            }
        }
    }
    plan.commit(ctx)?;
    let p = ctx.session.project();
    let out: Vec<Value> = pieces.iter().map(|&i| piece_json(p, i, bpb)).collect();
    Ok(reply(ctx, json!({ "pieces": out })))
}

fn join_clips(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let bpb = beats_per_bar(p.time_signature);
    let list = a
        .get("clips")
        .and_then(Value::as_array)
        .ok_or("`clips` is a list of clip ids or names")?;
    let mut ids: Vec<Id> = list
        .iter()
        .map(|v| resolve::clip(p, v))
        .collect::<Result<_, _>>()?;
    ids.sort_unstable();
    ids.dedup();
    if ids.len() < 2 {
        return Err("join needs at least two different clips".into());
    }
    let mut clips: Vec<&Clip> = ids.iter().map(|&i| p.clip(i).unwrap()).collect();
    clips.sort_by(|x, y| x.start.total_cmp(&y.start).then(x.id.cmp(&y.id)));
    let track = clips[0].track;
    if let Some(c) = clips.iter().find(|c| c.track != track) {
        return Err(format!(
            "clips {} and {} are on different tracks; join works within one track",
            clips[0].id, c.id
        ));
    }
    if let Some(c) = clips
        .iter()
        .find(|c| matches!(c.content, ClipContent::Audio { .. }))
    {
        return Err(format!(
            "clip {} is audio: only MIDI clips can be joined (bounce audio to join it)",
            c.id
        ));
    }
    let first = clips[0];
    let end = clips
        .iter()
        .map(|c| c.start + c.length)
        .fold(f64::MIN, f64::max);
    let mut notes: Vec<NoteSpec> = Vec::new();
    for c in &clips {
        if let ClipContent::Midi { notes: ns } = &c.content {
            notes.extend(ns.iter().map(|n| NoteSpec {
                start: n.start + c.start - first.start,
                ..spec(n)
            }));
        }
    }
    notes.sort_by(|x, y| x.start.total_cmp(&y.start).then(x.pitch.cmp(&y.pitch)));
    let (keep, others): (Id, Vec<Id>) = (first.id, clips[1..].iter().map(|c| c.id).collect());

    let mut plan = Plan::new(ctx);
    for clip in others {
        plan.push(Command::RemoveClip { clip })?;
    }
    plan.push(Command::ResizeClip {
        clip: keep,
        length: end - first.start,
    })?;
    plan.push(Command::SetNotes { clip: keep, notes })?;
    plan.commit(ctx)?;
    let p = ctx.session.project();
    Ok(reply(ctx, json!({ "clip": piece_json(p, keep, bpb) })))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;
    use studio_core::ClipContent;

    fn notes_of(s: &Studio, id: u64) -> Vec<(u8, f64, f64)> {
        match &s.project().clip(id).unwrap().content {
            ClipContent::Midi { notes } => {
                notes.iter().map(|n| (n.pitch, n.start, n.length)).collect()
            }
            _ => vec![],
        }
    }

    /// A 2-bar clip on a new track: C4 on every beat, and a long G4 across the middle.
    fn two_bars(s: &mut Studio) -> u64 {
        s.ok(
            "create_track",
            json!({ "name": "Keys", "instrument": "basic", "notes": "C4*8 3=G4:2" }),
        );
        s.project().clips.last().unwrap().id
    }

    #[test]
    fn splits_midi_at_a_position_and_undoes_in_one_step() {
        let mut s = Studio::new();
        let clip = two_bars(&mut s);
        let before = s.project().clone();
        let r = s.ok("split_clip", json!({ "clip": clip, "at": "2.1" }));
        let pieces = r["pieces"].as_array().unwrap();
        assert_eq!(pieces.len(), 2, "{r}");
        let second = pieces[1]["id"].as_u64().unwrap();
        assert_eq!(
            (
                pieces[0]["length"].clone(),
                pieces[1]["start_beats"].clone()
            ),
            (json!(4.0), json!(4.0))
        );
        // The G4 at beat 3 crossed the cut: it ends at it now.
        assert!(
            notes_of(&s, clip).contains(&(67, 3.0, 1.0)),
            "{:?}",
            notes_of(&s, clip)
        );
        assert_eq!(notes_of(&s, clip).len(), 5);
        assert_eq!(notes_of(&s, second).len(), 4);
        assert_eq!(notes_of(&s, second)[0], (60, 0.0, 1.0));

        s.ok("undo", json!({}));
        assert_eq!(s.project().clips, before.clips);
    }

    #[test]
    fn splits_into_equal_pieces_and_joins_them_back() {
        let mut s = Studio::new();
        let clip = two_bars(&mut s);
        let r = s.ok("split_clip", json!({ "clip": clip, "every": 0.5 }));
        let ids: Vec<u64> = r["pieces"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["id"].as_u64().unwrap())
            .collect();
        assert_eq!(ids.len(), 4);
        let total: usize = ids.iter().map(|&i| notes_of(&s, i).len()).sum();
        assert_eq!(total, 9);

        let j = s.ok("join_clips", json!({ "clips": ids }));
        assert_eq!(j["clip"]["id"].as_u64().unwrap(), clip);
        assert_eq!(j["clip"]["length"], 8.0);
        assert_eq!(s.project().clips.len(), 1);
        // The G4 was cut at beat 4 by the split: joined it stays one beat long.
        let n = notes_of(&s, clip);
        assert_eq!(n.len(), 9);
        assert!(n.contains(&(67, 3.0, 1.0)), "{n:?}");
    }

    #[test]
    fn refuses_bad_cuts_and_joins() {
        let mut s = Studio::new();
        let clip = two_bars(&mut s);
        for bad in [
            json!({ "clip": clip }),
            json!({ "clip": clip, "at": 0 }),
            json!({ "clip": clip, "at": 8 }),
            json!({ "clip": clip, "at": 12 }),
            json!({ "clip": clip, "at": 2, "every": 1 }),
            json!({ "clip": clip, "every": 0 }),
            json!({ "clip": clip, "every": 4 }),
            json!({ "clip": clip, "every": 1e-9 }),
        ] {
            assert!(s.call("split_clip", bad.clone()).is_err(), "{bad}");
        }
        assert!(s.call("join_clips", json!({ "clips": [clip] })).is_err());
        assert!(s
            .call("join_clips", json!({ "clips": [clip, clip] }))
            .is_err());
        s.ok(
            "create_track",
            json!({ "name": "Bass", "instrument": "basic", "notes": "C2" }),
        );
        let other = s.project().clips.last().unwrap().id;
        assert!(s
            .call("join_clips", json!({ "clips": [clip, other] }))
            .is_err());
        assert_eq!(s.project().clips.len(), 2);
    }

    #[test]
    fn splits_audio_with_the_sample_offset_following_the_cut() {
        let mut s = Studio::new();
        let t = s.ok("create_track", json!({ "name": "Loop", "kind": "audio" }));
        let track = t["track"].as_u64().unwrap();
        s.ok(
            "execute",
            json!({ "commands": [
                { "type": "add_audio_clip", "track": track, "start": 0.0, "length": 8.0, "source": "loop.wav", "name": null },
            ] }),
        );
        let clip = s.project().clips[0].id;
        let r = s.ok("split_clip", json!({ "clip": clip, "at": 4 }));
        let second = r["pieces"][1]["id"].as_u64().unwrap();
        match &s.project().clip(second).unwrap().content {
            // 4 beats at 120 bpm.
            ClipContent::Audio { offset_seconds, .. } => {
                assert!((offset_seconds - 2.0).abs() < 1e-9)
            }
            c => panic!("{c:?}"),
        }
        assert!(s
            .call("join_clips", json!({ "clips": [clip, second] }))
            .is_err());
    }
}
