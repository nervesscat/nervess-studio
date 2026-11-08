//! `nervess validate`: is a project file sound? It opens (format, version), every device kind is
//! known (hosted plugins are noted, not checked), every parameter exists and is in range, ids are
//! unique, references (clips to tracks, sends, groups, sidechains) point at the right things,
//! notes are in range and audio clips' files exist.

use serde::Serialize;
use std::collections::HashSet;
use std::path::Path;
use studio_core::{ClipContent, Device, Id, Project, TrackKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Debug, Clone, Serialize)]
pub struct Problem {
    pub severity: Severity,
    /// Where: "track 3 (Bass)", "clip 7", "master".
    pub at: String,
    pub message: String,
}

#[derive(Debug, Serialize)]
pub struct Validation {
    pub ok: bool,
    pub errors: usize,
    pub warnings: usize,
    pub tracks: usize,
    pub clips: usize,
    pub notes: usize,
    pub length_beats: f64,
    pub problems: Vec<Problem>,
}

struct Check<'a> {
    problems: Vec<Problem>,
    base: Option<&'a Path>,
}

impl Check<'_> {
    fn error(&mut self, at: impl Into<String>, message: impl Into<String>) {
        self.problems.push(Problem {
            severity: Severity::Error,
            at: at.into(),
            message: message.into(),
        });
    }
    fn warn(&mut self, at: impl Into<String>, message: impl Into<String>) {
        self.problems.push(Problem {
            severity: Severity::Warning,
            at: at.into(),
            message: message.into(),
        });
    }

    fn device(&mut self, at: &str, d: &Device, instrument: bool, p: &Project) {
        let at = format!("{at}, device {} ({})", d.id, d.kind);
        if d.kind.starts_with("clap:") || d.kind.starts_with("vst3:") {
            self.warn(&at, "hosted plugin: not checked here");
            return;
        }
        let Some(info) = studio_engine::device_info(&d.kind) else {
            self.error(&at, format!("unknown device kind {:?}", d.kind));
            return;
        };
        let role_ok = matches!(
            (info.role, instrument),
            (studio_device::DeviceRole::Instrument, true)
                | (studio_device::DeviceRole::Effect, false)
        );
        if !role_ok {
            self.error(
                &at,
                if instrument {
                    "an effect in the instrument slot"
                } else {
                    "an instrument in an effect chain"
                },
            );
        }
        for (id, v) in &d.params {
            match info.params.iter().find(|pi| pi.id == id) {
                None => self.warn(&at, format!("unknown parameter {id:?} (ignored)")),
                Some(_) if !v.is_finite() => self.error(&at, format!("{id} is {v}")),
                Some(pi) if *v < pi.min || *v > pi.max => self.warn(
                    &at,
                    format!("{id} = {v} is outside {} to {}", pi.min, pi.max),
                ),
                _ => {}
            }
        }
        if let Some(sc) = d.sidechain {
            if !p.tracks.iter().any(|t| t.id == sc) {
                self.error(&at, format!("sidechain from missing track {sc}"));
            }
        }
    }
}

pub fn validate(p: &Project, base: Option<&Path>) -> Validation {
    let mut c = Check {
        problems: Vec::new(),
        base,
    };
    let mut ids: HashSet<Id> = HashSet::new();
    let mut max_id = 0;
    let mut seen = |c: &mut Check, id: Id, what: &str| {
        max_id = max_id.max(id);
        if !ids.insert(id) {
            c.error(format!("{what} {id}"), "duplicate id");
        }
    };

    if !(p.tempo_bpm.is_finite() && (20.0..=999.0).contains(&p.tempo_bpm)) {
        c.error(
            "project",
            format!("tempo {} BPM is out of range", p.tempo_bpm),
        );
    }
    let (num, den) = p.time_signature;
    if num == 0 || !matches!(den, 1 | 2 | 4 | 8 | 16 | 32) {
        c.error("project", format!("time signature {num}/{den}"));
    }
    if let Some((a, b)) = p.loop_region {
        if !(a.is_finite() && b.is_finite() && b > a && a >= 0.0) {
            c.error("project", format!("loop region {a} to {b}"));
        }
    }

    let track_kind = |id: Id| p.tracks.iter().find(|t| t.id == id).map(|t| t.kind);
    for t in &p.tracks {
        seen(&mut c, t.id, "track");
        let at = format!("track {} ({})", t.id, t.name);
        match (&t.instrument, t.kind) {
            (Some(d), TrackKind::Instrument) => {
                seen(&mut c, d.id, "device");
                c.device(&at, d, true, p);
            }
            (Some(_), _) => c.error(&at, "only instrument tracks hold an instrument"),
            (None, TrackKind::Instrument) => c.warn(&at, "no instrument: it plays nothing"),
            _ => {}
        }
        for d in &t.bus.effects {
            seen(&mut c, d.id, "device");
            c.device(&at, d, false, p);
        }
        if !t.bus.volume_db.is_finite() || !(-1.0..=1.0).contains(&t.bus.pan) {
            c.error(&at, "volume or pan out of range");
        }
        if let Some(g) = t.group {
            match track_kind(g) {
                Some(TrackKind::Group) if g != t.id => {}
                Some(_) => c.error(&at, format!("in track {g}, which is not a group")),
                None => c.error(&at, format!("in missing group {g}")),
            }
        }
        for s in &t.sends {
            match track_kind(s.target) {
                Some(TrackKind::Return) if t.kind != TrackKind::Return => {}
                Some(TrackKind::Return) => c.error(&at, "a return track sends"),
                Some(_) => c.error(&at, format!("sends to track {}, not a return", s.target)),
                None => c.error(&at, format!("sends to missing track {}", s.target)),
            }
        }
    }
    // Group cycles.
    for t in &p.tracks {
        let mut g = t.group;
        let mut hops = 0;
        while let Some(id) = g {
            hops += 1;
            if hops > p.tracks.len() {
                c.error(
                    format!("track {} ({})", t.id, t.name),
                    "groups nest in a loop",
                );
                break;
            }
            g = p.tracks.iter().find(|x| x.id == id).and_then(|x| x.group);
        }
    }
    for d in &p.master.effects {
        seen(&mut c, d.id, "device");
        c.device("master", d, false, p);
    }
    for m in &p.markers {
        seen(&mut c, m.id, "marker");
    }

    let mut notes = 0;
    for clip in &p.clips {
        seen(&mut c, clip.id, "clip");
        let at = format!("clip {} ({})", clip.id, clip.name);
        if !(clip.start.is_finite() && clip.start >= 0.0) {
            c.error(&at, format!("starts at {}", clip.start));
        }
        if !(clip.length.is_finite() && clip.length > 0.0) {
            c.error(&at, format!("length {}", clip.length));
        }
        let kind = track_kind(clip.track);
        match (&clip.content, kind) {
            (_, None) => c.error(&at, format!("on missing track {}", clip.track)),
            (ClipContent::Midi { .. }, Some(TrackKind::Instrument))
            | (ClipContent::Audio { .. }, Some(TrackKind::Audio)) => {}
            (_, Some(k)) => c.error(&at, format!("this clip cannot be on a {k:?} track")),
        }
        match &clip.content {
            ClipContent::Midi { notes: ns } => {
                notes += ns.len();
                for n in ns {
                    seen(&mut c, n.id, "note");
                    if n.pitch > 127 {
                        c.error(&at, format!("note {} pitch {}", n.id, n.pitch));
                    }
                    if !(n.length.is_finite() && n.length > 0.0) {
                        c.error(&at, format!("note {} length {}", n.id, n.length));
                    }
                    if !(n.start.is_finite() && n.start >= 0.0) {
                        c.error(&at, format!("note {} starts at {}", n.id, n.start));
                    } else if n.start >= clip.length {
                        c.warn(&at, format!("note {} starts after the clip ends", n.id));
                    }
                    if !(0.0..=1.0).contains(&n.velocity) {
                        c.error(&at, format!("note {} velocity {}", n.id, n.velocity));
                    }
                }
            }
            ClipContent::Audio { source, .. } => {
                let path = Path::new(source);
                let path = match c.base {
                    Some(b) if path.is_relative() => b.join(path),
                    _ => path.to_path_buf(),
                };
                if !path.exists() {
                    c.warn(&at, format!("audio file {source:?} not found"));
                }
            }
        }
    }
    if max_id >= p.next_id {
        c.error(
            "project",
            format!("next_id {} is not above the largest id {max_id}", p.next_id),
        );
    }

    let errors = c
        .problems
        .iter()
        .filter(|x| x.severity == Severity::Error)
        .count();
    let warnings = c.problems.len() - errors;
    Validation {
        ok: errors == 0,
        errors,
        warnings,
        tracks: p.tracks.len(),
        clips: p.clips.len(),
        notes,
        length_beats: p.length_beats(),
        problems: c.problems,
    }
}

/// The commands that repair what can be repaired: parameters out of range (clamped) or not
/// finite (back to the default), clips on missing tracks (removed), sends to tracks that are
/// gone or not returns (removed). Each with a line saying what it fixes.
pub fn fixes(p: &Project) -> Vec<(studio_core::Command, String)> {
    use studio_core::Command;
    let mut out = Vec::new();
    let mut devices: Vec<(String, &Device)> = Vec::new();
    for t in &p.tracks {
        let at = format!("track {} ({})", t.id, t.name);
        devices.extend(t.instrument.iter().map(|d| (at.clone(), d)));
        devices.extend(t.bus.effects.iter().map(|d| (at.clone(), d)));
    }
    devices.extend(p.master.effects.iter().map(|d| ("master".to_string(), d)));
    for (at, d) in devices {
        let Some(info) = studio_engine::device_info(&d.kind) else {
            continue;
        };
        let mut params = std::collections::BTreeMap::new();
        let mut what = Vec::new();
        for (id, v) in &d.params {
            let Some(pi) = info.params.iter().find(|pi| pi.id == id) else {
                continue;
            };
            let fixed = if !v.is_finite() {
                pi.default
            } else {
                v.clamp(pi.min, pi.max)
            };
            if fixed != *v {
                params.insert(id.clone(), fixed);
                what.push(format!("{id} {v} -> {fixed}"));
            }
        }
        if !params.is_empty() {
            out.push((
                Command::SetParams {
                    device: d.id,
                    params,
                },
                format!("{at}, {} ({}): {}", d.name, d.kind, what.join(", ")),
            ));
        }
    }
    for c in &p.clips {
        if !p.tracks.iter().any(|t| t.id == c.track) {
            out.push((
                Command::RemoveClip { clip: c.id },
                format!(
                    "clip {} ({}): on missing track {}, removed",
                    c.id, c.name, c.track
                ),
            ));
        }
    }
    for t in &p.tracks {
        for s in &t.sends {
            let ok = p
                .tracks
                .iter()
                .any(|r| r.id == s.target && r.kind == TrackKind::Return)
                && t.kind != TrackKind::Return;
            if !ok {
                out.push((
                    Command::RemoveSend {
                        track: t.id,
                        target: s.target,
                    },
                    format!("track {} ({}): send to {} removed", t.id, t.name, s.target),
                ));
            }
        }
    }
    out
}

pub fn markdown(file: &str, v: &Validation) -> String {
    let mut s = format!(
        "{file}: {} ({} tracks, {} clips, {} notes; {} errors, {} warnings)\n",
        if v.ok { "ok" } else { "INVALID" },
        v.tracks,
        v.clips,
        v.notes,
        v.errors,
        v.warnings
    );
    for p in &v.problems {
        let tag = match p.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
        };
        s.push_str(&format!("- {tag}: {}: {}\n", p.at, p.message));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_core::{apply, Command};

    fn with_track() -> Project {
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
    fn a_project_made_by_commands_is_valid() {
        let v = validate(&with_track(), None);
        assert!(v.ok, "{:?}", v.problems);
        assert_eq!(v.errors, 0);
    }

    #[test]
    fn fixes_clamp_params_and_drop_dangling_clips() {
        let mut p = with_track();
        let dev = p.tracks[0].instrument.as_ref().unwrap().id;
        apply(
            &mut p,
            &Command::SetParam {
                device: dev,
                param: "cutoff".into(),
                value: 1.0e9,
            },
        )
        .unwrap();
        p.clips.push(studio_core::Clip {
            id: p.next_id,
            track: 999,
            name: "lost".into(),
            start: 0.0,
            length: 4.0,
            content: ClipContent::Midi { notes: vec![] },
            takes: Vec::new(),
            active_take: None,
            link: None,
            controllers: Vec::new(),
        });
        p.next_id += 1;
        let f = fixes(&p);
        assert_eq!(f.len(), 2, "{f:?}");
        let mut s = studio_core::Session::new(p);
        s.execute_batch(
            &studio_core::Actor::human(),
            studio_core::Source::Script,
            f.into_iter().map(|(c, _)| c).collect(),
        )
        .unwrap();
        let v = validate(s.project(), None);
        assert!(v.ok, "{:?}", v.problems);
        assert_eq!(v.warnings, 0, "{:?}", v.problems);
    }

    #[test]
    fn unknown_kinds_dangling_clips_and_bad_ids_are_errors() {
        let mut p = with_track();
        p.tracks[0].instrument.as_mut().unwrap().kind = "synth.nope".into();
        let mut clip = p.clips.first().cloned().unwrap_or(studio_core::Clip {
            id: 50,
            track: 999,
            name: "x".into(),
            start: 0.0,
            length: 4.0,
            content: ClipContent::Midi { notes: vec![] },
            takes: Vec::new(),
            active_take: None,
            link: None,
            controllers: Vec::new(),
        });
        clip.track = 999;
        p.clips.push(clip);
        p.next_id = 2;
        let v = validate(&p, None);
        assert!(!v.ok);
        let msgs: Vec<_> = v.problems.iter().map(|p| p.message.clone()).collect();
        assert!(
            msgs.iter().any(|m| m.contains("unknown device kind")),
            "{msgs:?}"
        );
        assert!(
            msgs.iter().any(|m| m.contains("missing track 999")),
            "{msgs:?}"
        );
        assert!(msgs.iter().any(|m| m.contains("next_id")), "{msgs:?}");
    }
}
