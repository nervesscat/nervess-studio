//! Finding tracks, clips and devices by id or by name, so agents can say `"track": "Bass"`.
//!
//! Every function takes a `&Project`, so it works on the session's project and on a
//! [`crate::plan::Plan`]'s scratch copy alike. Names match case-insensitively; an ambiguous name is
//! an error that lists the candidates with their ids.

use serde_json::{json, Value};
use studio_core::{Clip, Device, Id, Project, Track};

/// Where a device sits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    Instrument,
    /// Index in the chain.
    Effect(usize),
}

/// A device and where it is: `track` is `None` for the master chain.
#[derive(Debug, Clone, Copy)]
pub struct Located<'a> {
    pub track: Option<&'a Track>,
    pub slot: Slot,
    pub device: &'a Device,
}

fn pick<'a, T>(
    what: &str,
    name: &str,
    items: impl Iterator<Item = &'a T>,
    name_of: impl Fn(&T) -> &str,
    id_of: impl Fn(&T) -> Id,
) -> Result<Id, String>
where
    T: 'a,
{
    let found: Vec<&T> = items
        .filter(|t| name_of(t).eq_ignore_ascii_case(name.trim()))
        .collect();
    match found.as_slice() {
        [one] => Ok(id_of(one)),
        [] => Err(format!("no {what} named {name:?}")),
        many => Err(format!(
            "{} {what}s are named {name:?} (ids {}); use an id, or `all_named: true` where a tool takes it",
            many.len(),
            many.iter()
                .map(|t| id_of(t).to_string())
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

fn as_id(v: &Value) -> Option<Id> {
    v.as_u64()
        .or_else(|| {
            v.as_f64()
                .filter(|x| *x >= 0.0 && x.fract() == 0.0)
                .map(|x| x as u64)
        })
        .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
}

/// A track by id (number) or name (string).
pub fn track(p: &Project, v: &Value) -> Result<Id, String> {
    // A name first: a track called "808" is that track, not track 808.
    if let Some(t) = v.as_str().and_then(|s| {
        p.tracks
            .iter()
            .find(|t| t.name.eq_ignore_ascii_case(s.trim()))
    }) {
        return Ok(t.id);
    }
    if let Some(id) = as_id(v) {
        return p
            .track(id)
            .map(|t| t.id)
            .ok_or_else(|| format!("no track {id}; tracks: {}", track_list(p)));
    }
    match v.as_str() {
        Some(name) => pick("track", name, p.tracks.iter(), |t| &t.name, |t| t.id)
            .map_err(|e| format!("{e}; tracks: {}", track_list(p))),
        None => Err(format!("a track is an id or a name, got {v}")),
    }
}

fn track_list(p: &Project) -> String {
    if p.tracks.is_empty() {
        return "none yet".into();
    }
    p.tracks
        .iter()
        .map(|t| format!("{} {:?}", t.id, t.name))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The track named by `args[key]`.
pub fn track_arg(p: &Project, args: &Value, key: &str) -> Result<Id, String> {
    match args.get(key) {
        None | Some(Value::Null) => Err(format!("missing argument `{key}` (track id or name)")),
        Some(v) => track(p, v),
    }
}

/// A clip by id, or by name (unique across the project).
pub fn clip(p: &Project, v: &Value) -> Result<Id, String> {
    if let Some(name) = v.as_str() {
        // A clip named "2024" is found by its name before clip 2024 is looked for.
        if p.clips
            .iter()
            .any(|c| c.name.eq_ignore_ascii_case(name.trim()))
        {
            return pick("clip", name, p.clips.iter(), |c| &c.name, |c| c.id).map_err(|e| {
                if e.contains(" are named ") {
                    format!("{e}, or \"<track>/{}\" for one track's", name.trim())
                } else {
                    e
                }
            });
        }
        // "Chords/Bridge": the clip named Bridge on the Chords track (a section's clips share
        // its name across tracks).
        if let Some((t, c)) = name.split_once('/') {
            if let Ok(track) = track(p, &json!(t)) {
                return pick(
                    "clip",
                    c,
                    p.clips.iter().filter(|x| x.track == track),
                    |x| &x.name,
                    |x| x.id,
                )
                .map_err(|e| format!("{e} on track {t:?}"));
            }
        }
    }
    if let Some(id) = as_id(v) {
        return p
            .clip(id)
            .map(|c| c.id)
            .ok_or_else(|| format!("no clip {id}"));
    }
    match v.as_str() {
        Some(name) => pick("clip", name, p.clips.iter(), |c| &c.name, |c| c.id),
        None => Err(format!("a clip is an id or a name, got {v}")),
    }
}

pub fn clip_arg(p: &Project, args: &Value, key: &str) -> Result<Id, String> {
    match args.get(key) {
        None | Some(Value::Null) => Err(format!("missing argument `{key}` (clip id or name)")),
        Some(v) => clip(p, v),
    }
}

/// The clips `args[key]` names: one id or name; a list of ids and names; or, with
/// `all_named: true`, every clip with that name (copies made by `repeat` or `duplicate_clip`
/// share their original's name); or, with no clip, every note clip on `track`. Time order, no
/// repeats; linked clips count once, since an edit to
/// one of them already reaches the rest.
pub fn clips_arg(p: &Project, args: &Value, key: &str) -> Result<Vec<Id>, String> {
    // No clip but a track: every MIDI clip on it (linked copies once).
    if args.get(key).is_none_or(Value::is_null) {
        if let Some(t) = args.get("track").filter(|v| !v.is_null()) {
            let track = track(p, t)?;
            let mut seen = Vec::new();
            let ids: Vec<Id> = p
                .clips
                .iter()
                .filter(|c| {
                    c.track == track && matches!(c.content, studio_core::ClipContent::Midi { .. })
                })
                .filter(|c| match c.link {
                    Some(g) if seen.contains(&g) => false,
                    Some(g) => {
                        seen.push(g);
                        true
                    }
                    None => true,
                })
                .map(|c| c.id)
                .collect();
            if ids.is_empty() {
                return Err(format!(
                    "track {:?} has no note clips",
                    p.track(track).map_or("", |t| t.name.as_str())
                ));
            }
            return Ok(ids);
        }
    }
    let all_named = matches!(args.get("all_named"), Some(Value::Bool(true)));
    let mut ids: Vec<Id> = match args.get(key) {
        None | Some(Value::Null) => {
            return Err(format!("missing argument `{key}` (clip id or name)"))
        }
        Some(Value::Array(items)) => items.iter().map(|v| clip(p, v)).collect::<Result<_, _>>()?,
        Some(Value::String(name)) if all_named && as_id(&Value::String(name.clone())).is_none() => {
            let found: Vec<Id> = p
                .clips
                .iter()
                .filter(|c| c.name.eq_ignore_ascii_case(name.trim()))
                .map(|c| c.id)
                .collect();
            if found.is_empty() {
                return Err(format!("no clip named {name:?}"));
            }
            found
        }
        Some(v) => vec![clip(p, v)?],
    };
    ids.sort_by(|a, b| {
        let start = |id: &Id| p.clip(*id).map_or(0.0, |c| c.start);
        start(a).total_cmp(&start(b))
    });
    ids.dedup();
    let mut seen = Vec::new();
    ids.retain(|id| match p.clip(*id).and_then(|c| c.link) {
        Some(g) if seen.contains(&g) => false,
        Some(g) => {
            seen.push(g);
            true
        }
        None => true,
    });
    Ok(ids)
}

/// Every device in the project, instruments first per track, then the master chain.
pub fn devices(p: &Project) -> Vec<Located<'_>> {
    let mut out = Vec::new();
    for t in &p.tracks {
        if let Some(d) = &t.instrument {
            out.push(Located {
                track: Some(t),
                slot: Slot::Instrument,
                device: d,
            });
        }
        for (i, d) in t.bus.effects.iter().enumerate() {
            out.push(Located {
                track: Some(t),
                slot: Slot::Effect(i),
                device: d,
            });
        }
    }
    for (i, d) in p.master.effects.iter().enumerate() {
        out.push(Located {
            track: None,
            slot: Slot::Effect(i),
            device: d,
        });
    }
    out
}

pub fn locate(p: &Project, id: Id) -> Option<Located<'_>> {
    devices(p).into_iter().find(|l| l.device.id == id)
}

/// A device by id (number), or by a path string:
/// - `"Bass"`: the instrument of track "Bass";
/// - `"Bass/Bitcrush"` or `"Bass/fx.bitcrush"` or `"Bass/1"`: an effect on that track by name,
///   kind or 1-based position in its chain;
/// - `"master/Limiter"`: an effect on the master chain.
pub fn device(p: &Project, v: &Value) -> Result<Id, String> {
    if let Some(id) = as_id(v) {
        return locate(p, id)
            .map(|l| l.device.id)
            .ok_or_else(|| format!("no device {id}"));
    }
    let Some(path) = v.as_str() else {
        return Err(format!(
            "a device is an id or a path like \"Bass/Bitcrush\", got {v}"
        ));
    };
    let (owner, rest) = match path.split_once('/') {
        Some((a, b)) => (a.trim(), Some(b.trim())),
        None => (path.trim(), None),
    };
    let chain: &[Device] = if owner.eq_ignore_ascii_case("master")
        && !p
            .tracks
            .iter()
            .any(|t| t.name.eq_ignore_ascii_case("master"))
    {
        &p.master.effects
    } else {
        let tid = track(p, &Value::String(owner.into()))?;
        let t = p.track(tid).unwrap();
        match rest {
            None => {
                return t
                    .instrument
                    .as_ref()
                    .map(|d| d.id)
                    .ok_or_else(|| format!("track {:?} has no instrument", t.name))
            }
            Some(r) if r.eq_ignore_ascii_case("instrument") => {
                return t
                    .instrument
                    .as_ref()
                    .map(|d| d.id)
                    .ok_or_else(|| format!("track {:?} has no instrument", t.name))
            }
            Some(_) => &t.bus.effects,
        }
    };
    let Some(sel) = rest else {
        return Err("name an effect on the master chain, e.g. \"master/Limiter\"".into());
    };
    if let Ok(n) = sel.parse::<usize>() {
        return chain.get(n.wrapping_sub(1)).map(|d| d.id).ok_or_else(|| {
            format!(
                "{owner:?} has {} effects; positions start at 1",
                chain.len()
            )
        });
    }
    let found: Vec<&Device> = chain
        .iter()
        .filter(|d| d.name.eq_ignore_ascii_case(sel) || d.kind.eq_ignore_ascii_case(sel))
        .collect();
    match found.as_slice() {
        [one] => Ok(one.id),
        [] => Err(format!(
            "no effect {sel:?} on {owner:?}; chain: {}",
            chain
                .iter()
                .enumerate()
                .map(|(i, d)| format!("{} {:?} ({})", i + 1, d.name, d.kind))
                .collect::<Vec<_>>()
                .join(", ")
        )),
        many => Err(format!(
            "{} effects match {sel:?}; use a position or an id",
            many.len()
        )),
    }
}

pub fn device_arg(p: &Project, args: &Value, key: &str) -> Result<Id, String> {
    match args.get(key) {
        None | Some(Value::Null) => Err(format!(
            "missing argument `{key}` (device id, or \"Track\" for its instrument, \"Track/Effect\", \"master/Effect\")"
        )),
        Some(v) => device(p, v),
    }
}

/// The clips of a track, in time order.
pub fn clips_of(p: &Project, track: Id) -> Vec<&Clip> {
    let mut v: Vec<&Clip> = p.clips.iter().filter(|c| c.track == track).collect();
    v.sort_by(|a, b| a.start.total_cmp(&b.start));
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use studio_core::{apply, Command, TrackKind};

    #[test]
    fn finds_by_name_and_path() {
        let mut p = Project::default();
        let t = apply(
            &mut p,
            &Command::AddTrack {
                name: "Bass".into(),
                kind: TrackKind::Instrument,
                color: None,
                index: None,
            },
        )
        .unwrap()
        .created[0];
        let i = apply(
            &mut p,
            &Command::SetInstrument {
                track: t,
                kind: "synth.basic".into(),
                name: None,
            },
        )
        .unwrap()
        .created[0];
        let fx = apply(
            &mut p,
            &Command::AddEffect {
                track: Some(t),
                kind: "fx.bitcrush".into(),
                name: Some("Crush".into()),
                index: None,
            },
        )
        .unwrap()
        .created[0];
        assert_eq!(track(&p, &json!("bass")).unwrap(), t);
        assert_eq!(track(&p, &json!(t)).unwrap(), t);
        assert_eq!(device(&p, &json!("Bass")).unwrap(), i);
        assert_eq!(device(&p, &json!("Bass/crush")).unwrap(), fx);
        assert_eq!(device(&p, &json!("Bass/fx.bitcrush")).unwrap(), fx);
        assert_eq!(device(&p, &json!("Bass/1")).unwrap(), fx);
        assert!(track(&p, &json!("Drums")).unwrap_err().contains("tracks: "));
    }
}

#[cfg(test)]
mod friendly_tests {
    use crate::testing::Studio;
    use serde_json::json;
    use studio_core::{Clip, ClipContent};

    fn starts(c: &Clip) -> Vec<f64> {
        match &c.content {
            ClipContent::Midi { notes } => notes.iter().map(|n| n.start).collect(),
            _ => Vec::new(),
        }
    }

    #[test]
    fn a_track_named_like_a_number_is_found_by_its_name() {
        let mut s = Studio::new();
        s.call(
            "create_track",
            json!({ "name": "808", "instrument": "synth.mono" }),
        )
        .unwrap();
        let v = s
            .call(
                "add_clip",
                json!({ "track": "808", "start": "1.1", "notes": "C2:1 C2:1" }),
            )
            .unwrap();
        assert_eq!(v["notes"], 2);
        // An id still works as an id.
        let id = s.session.project().tracks[0].id;
        s.call("update_track", json!({ "track": id, "name": "Sub" }))
            .unwrap();
        assert_eq!(s.session.project().tracks[0].name, "Sub");
    }

    #[test]
    fn a_section_clip_is_found_by_track_and_name() {
        let mut s = Studio::new();
        for t in ["Drums", "Chords"] {
            s.call(
                "create_track",
                json!({ "name": t, "instrument": "synth.poly" }),
            )
            .unwrap();
            s.call(
                "add_clip",
                json!({ "track": t, "start": "1.1", "notes": "C4:1", "name": "Bridge" }),
            )
            .unwrap();
        }
        let err = s.call("humanize", json!({ "clip": "Bridge" })).unwrap_err();
        assert!(err.contains("\"<track>/Bridge\""), "{err}");
        s.call(
            "transpose_in_key",
            json!({ "clip": "Chords/Bridge", "key": "C major", "steps": 2 }),
        )
        .unwrap();
        let p = s.session.project();
        let chords = p.tracks.iter().find(|t| t.name == "Chords").unwrap().id;
        let c = p.clips.iter().find(|c| c.track == chords).unwrap();
        assert!(matches!(&c.content, ClipContent::Midi { notes } if notes[0].pitch == 64));
        let err = s
            .call("humanize", json!({ "clip": "Chords/Verse" }))
            .unwrap_err();
        assert!(err.contains("on track"), "{err}");
    }

    #[test]
    fn note_tools_take_a_whole_track() {
        let mut s = Studio::new();
        s.call(
            "create_track",
            json!({ "name": "Keys", "instrument": "synth.poly" }),
        )
        .unwrap();
        s.call(
            "add_clip",
            json!({ "track": "Keys", "start": "1.1", "notes": "C4:1 E4:1 G4:1 C5:1", "repeat": 3 }),
        )
        .unwrap();
        let before = starts(&s.session.project().clips[2]);
        s.call(
            "humanize",
            json!({ "track": "Keys", "timing": 0.05, "seed": 4 }),
        )
        .unwrap();
        let p = s.session.project();
        assert_eq!(p.clips.len(), 3);
        let after = starts(&p.clips[2]);
        assert_ne!(before, after, "the last copy moved too");
        s.call(
            "apply_groove",
            json!({ "track": "Keys", "groove": "mpc_58" }),
        )
        .unwrap();
        let err = s.call("quantize", json!({ "track": "Nope" })).unwrap_err();
        assert!(err.contains("Keys"), "{err}");
        let err = s.call("quantize", json!({})).unwrap_err();
        assert!(err.contains("clip"), "{err}");
    }

    #[test]
    fn add_effect_takes_kind_like_create_track() {
        let mut s = Studio::new();
        s.call("create_track", json!({ "name": "Verb", "kind": "return" }))
            .unwrap();
        s.call(
            "add_effect",
            json!({ "track": "Verb", "kind": "fx.reverb" }),
        )
        .unwrap();
        assert_eq!(s.session.project().tracks[0].bus.effects.len(), 1);
        let err = s
            .call("add_effect", json!({ "track": "Verb" }))
            .unwrap_err();
        assert!(err.contains("`effect`"), "{err}");
    }
}
