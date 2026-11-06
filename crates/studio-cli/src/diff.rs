//! `nervess diff`: what changed between two project files, in the studio's own terms (tracks,
//! devices, parameters, mixer, clips, notes, markers), matched by id.

use serde::Serialize;
use std::collections::BTreeMap;
use studio_core::{Bus, Clip, ClipContent, Device, Project, Track};

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Change {
    /// "project", "track 3 (Bass)", "clip 7 (Verse)", "master", ...
    pub at: String,
    /// "added", "removed" or "changed".
    pub op: &'static str,
    pub what: String,
}

struct Diff(Vec<Change>);

impl Diff {
    fn push(&mut self, at: &str, op: &'static str, what: impl Into<String>) {
        self.0.push(Change {
            at: at.into(),
            op,
            what: what.into(),
        });
    }

    fn value<T: PartialEq + std::fmt::Debug>(&mut self, at: &str, name: &str, a: &T, b: &T) {
        if a != b {
            self.push(at, "changed", format!("{name}: {a:?} -> {b:?}"));
        }
    }

    fn device(&mut self, at: &str, a: &Device, b: &Device) {
        let at = format!("{at}, {} ({})", b.name, b.kind);
        self.value(&at, "kind", &a.kind, &b.kind);
        self.value(&at, "name", &a.name, &b.name);
        self.value(&at, "bypass", &a.bypass, &b.bypass);
        self.value(&at, "sidechain", &a.sidechain, &b.sidechain);
        let info = studio_engine::device_info(&b.kind);
        let default = |id: &str| {
            info.and_then(|i| i.params.iter().find(|p| p.id == id))
                .map(|p| p.default)
        };
        let keys: std::collections::BTreeSet<&String> =
            a.params.keys().chain(b.params.keys()).collect();
        for k in keys {
            let va = a.params.get(k).copied().or_else(|| default(k));
            let vb = b.params.get(k).copied().or_else(|| default(k));
            if va != vb {
                let show = |v: Option<f32>| v.map_or("unset".into(), |v| format!("{v}"));
                self.push(&at, "changed", format!("{k}: {} -> {}", show(va), show(vb)));
            }
        }
        if a.data != b.data {
            self.push(&at, "changed", "device state data");
        }
    }

    fn chain(&mut self, at: &str, a: &[Device], b: &[Device]) {
        for d in a {
            match b.iter().find(|x| x.id == d.id) {
                Some(x) => self.device(at, d, x),
                None => self.push(at, "removed", format!("effect {} ({})", d.name, d.kind)),
            }
        }
        for d in b.iter().filter(|d| !a.iter().any(|x| x.id == d.id)) {
            self.push(at, "added", format!("effect {} ({})", d.name, d.kind));
        }
        let order = |c: &[Device]| -> Vec<u64> {
            c.iter()
                .filter(|d| a.iter().any(|x| x.id == d.id) && b.iter().any(|x| x.id == d.id))
                .map(|d| d.id)
                .collect()
        };
        if order(a) != order(b) {
            self.push(at, "changed", "effect order");
        }
    }

    fn bus(&mut self, at: &str, a: &Bus, b: &Bus) {
        self.value(at, "volume_db", &a.volume_db, &b.volume_db);
        self.value(at, "pan", &a.pan, &b.pan);
        self.chain(at, &a.effects, &b.effects);
    }

    fn track(&mut self, a: &Track, b: &Track) {
        let at = format!("track {} ({})", b.id, b.name);
        self.value(&at, "name", &a.name, &b.name);
        self.value(&at, "color", &a.color, &b.color);
        self.value(&at, "mute", &a.mute, &b.mute);
        self.value(&at, "solo", &a.solo, &b.solo);
        self.value(&at, "group", &a.group, &b.group);
        let sends = |t: &Track| -> Vec<String> {
            t.sends
                .iter()
                .map(|s| {
                    format!(
                        "{} at {} dB{}",
                        s.target,
                        s.level_db,
                        if s.pre_fader { " pre" } else { "" }
                    )
                })
                .collect()
        };
        self.value(&at, "sends", &sends(a), &sends(b));
        match (&a.instrument, &b.instrument) {
            (Some(x), Some(y)) if x.id == y.id => self.device(&at, x, y),
            (Some(x), Some(y)) => self.push(
                &at,
                "changed",
                format!("instrument {} -> {}", x.kind, y.kind),
            ),
            (None, Some(y)) => self.push(&at, "added", format!("instrument {}", y.kind)),
            (Some(x), None) => self.push(&at, "removed", format!("instrument {}", x.kind)),
            (None, None) => {}
        }
        self.bus(&at, &a.bus, &b.bus);
    }

    fn clip(&mut self, a: &Clip, b: &Clip) {
        let at = format!("clip {} ({})", b.id, b.name);
        self.value(&at, "name", &a.name, &b.name);
        self.value(&at, "track", &a.track, &b.track);
        self.value(&at, "start", &a.start, &b.start);
        self.value(&at, "length", &a.length, &b.length);
        match (&a.content, &b.content) {
            (ClipContent::Midi { notes: na }, ClipContent::Midi { notes: nb }) => {
                let ia: BTreeMap<_, _> = na.iter().map(|n| (n.id, n)).collect();
                let ib: BTreeMap<_, _> = nb.iter().map(|n| (n.id, n)).collect();
                let added = ib.keys().filter(|k| !ia.contains_key(k)).count();
                let removed = ia.keys().filter(|k| !ib.contains_key(k)).count();
                let changed = ia
                    .iter()
                    .filter(|(k, n)| ib.get(k).is_some_and(|m| m != *n))
                    .count();
                if added > 0 {
                    self.push(&at, "added", format!("{added} notes"));
                }
                if removed > 0 {
                    self.push(&at, "removed", format!("{removed} notes"));
                }
                if changed > 0 {
                    self.push(&at, "changed", format!("{changed} notes"));
                }
            }
            (x, y) if x != y => self.push(&at, "changed", "audio clip settings"),
            _ => {}
        }
    }
}

pub fn diff(a: &Project, b: &Project) -> Vec<Change> {
    let mut d = Diff(Vec::new());
    d.value("project", "name", &a.name, &b.name);
    d.value("project", "tempo_bpm", &a.tempo_bpm, &b.tempo_bpm);
    d.value(
        "project",
        "time_signature",
        &a.time_signature,
        &b.time_signature,
    );
    d.value("project", "loop_region", &a.loop_region, &b.loop_region);
    let changes = |p: &Project| -> Vec<String> {
        p.tempo_changes.iter().map(|t| format!("{:?}", t)).collect()
    };
    if changes(a) != changes(b) {
        d.push("project", "changed", "tempo changes");
    }
    let markers = |p: &Project| -> Vec<(String, f64)> {
        p.markers.iter().map(|m| (m.name.clone(), m.beat)).collect()
    };
    d.value("project", "markers", &markers(a), &markers(b));

    for t in &a.tracks {
        match b.tracks.iter().find(|x| x.id == t.id) {
            Some(x) => d.track(t, x),
            None => d.push(
                &format!("track {} ({})", t.id, t.name),
                "removed",
                format!("{:?} track", t.kind),
            ),
        }
    }
    for t in b
        .tracks
        .iter()
        .filter(|t| !a.tracks.iter().any(|x| x.id == t.id))
    {
        let what = match &t.instrument {
            Some(i) => format!("{:?} track with {}", t.kind, i.kind),
            None => format!("{:?} track", t.kind),
        };
        d.push(&format!("track {} ({})", t.id, t.name), "added", what);
    }
    let order = |p: &Project, q: &Project| -> Vec<u64> {
        p.tracks
            .iter()
            .filter(|t| q.tracks.iter().any(|x| x.id == t.id))
            .map(|t| t.id)
            .collect()
    };
    if order(a, b) != order(b, a) {
        d.push("project", "changed", "track order");
    }
    d.bus("master", &a.master, &b.master);

    for c in &a.clips {
        match b.clips.iter().find(|x| x.id == c.id) {
            Some(x) => d.clip(c, x),
            None => d.push(&format!("clip {} ({})", c.id, c.name), "removed", "clip"),
        }
    }
    for c in b
        .clips
        .iter()
        .filter(|c| !a.clips.iter().any(|x| x.id == c.id))
    {
        let what = match &c.content {
            ClipContent::Midi { notes } => format!(
                "MIDI clip on track {} at beat {} ({} notes)",
                c.track,
                c.start,
                notes.len()
            ),
            ClipContent::Audio { source, .. } => {
                format!(
                    "audio clip {source:?} on track {} at beat {}",
                    c.track, c.start
                )
            }
        };
        d.push(&format!("clip {} ({})", c.id, c.name), "added", what);
    }
    d.0
}

pub fn markdown(changes: &[Change]) -> String {
    if changes.is_empty() {
        return "No changes.\n".into();
    }
    let mut s = String::new();
    for c in changes {
        let sign = match c.op {
            "added" => "+",
            "removed" => "-",
            _ => "~",
        };
        s.push_str(&format!("{sign} {}: {}\n", c.at, c.what));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_core::{apply, Command, TrackKind};

    fn base() -> Project {
        let mut p = Project::default();
        let t = apply(
            &mut p,
            &Command::AddTrack {
                name: "Lead".into(),
                kind: TrackKind::Instrument,
                color: None,
                index: None,
            },
        )
        .unwrap()
        .created[0];
        apply(
            &mut p,
            &Command::SetInstrument {
                track: t,
                kind: "synth.poly".into(),
                name: None,
            },
        )
        .unwrap();
        p
    }

    #[test]
    fn identical_projects_have_no_changes() {
        assert!(diff(&base(), &base()).is_empty());
    }

    #[test]
    fn edits_show_up_by_id() {
        let a = base();
        let mut b = a.clone();
        let t = b.tracks[0].id;
        let dev = b.tracks[0].instrument.as_ref().unwrap().id;
        for c in [
            Command::SetTempo { bpm: 90.0 },
            Command::RenameTrack {
                track: t,
                name: "Hook".into(),
            },
            Command::SetParam {
                device: dev,
                param: "cutoff".into(),
                value: 300.0,
            },
            Command::AddMidiClip {
                track: t,
                start: 0.0,
                length: 4.0,
                name: None,
            },
        ] {
            apply(&mut b, &c).unwrap();
        }
        let ch = diff(&a, &b);
        let text = markdown(&ch);
        assert!(text.contains("tempo_bpm: 120.0 -> 90.0"), "{text}");
        assert!(text.contains("name: \"Lead\" -> \"Hook\""), "{text}");
        assert!(text.contains("cutoff:"), "{text}");
        assert!(text.contains("+ clip"), "{text}");
    }
}
