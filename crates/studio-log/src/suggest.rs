//! Concrete suggestions from the taste profile: what an agent should pick for a part (bass,
//! pad...), a device kind, or a new project, each with the evidence behind it and how sure it
//! is, plus what to avoid (devices the human removes, kinds of agent edit they undo, what they
//! said they dislike).
//!
//! Suggestions lean on the recency-weighted figures ([`Stats::recent`],
//! [`DeviceTaste::recent_kept_ratio`]): where the human is now, not where they were a year ago.

use crate::taste::{DeviceTaste, Fates, Feedback, Stats, TasteProfile};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt::Write;

/// What to suggest for. All empty: the project as a whole (tempo, key, instruments overall).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Request {
    /// A part: bass, lead, pad, drums, keys... (as read from track names).
    #[serde(default)]
    pub role: Option<String>,
    /// A device kind (`synth.mono`) to set up.
    #[serde(default)]
    pub kind: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    /// One or two old data points: a hint, not a habit.
    Low,
    Medium,
    /// A habit seen many times lately.
    High,
}

impl Confidence {
    /// From recency-weighted evidence (1 = one recent observation).
    pub fn of(weight: f64) -> Confidence {
        if weight >= 5.0 {
            Confidence::High
        } else if weight >= 2.0 {
            Confidence::Medium
        } else {
            Confidence::Low
        }
    }
}

/// A number to use: the recent value, the range seen, and how much it rests on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hint {
    pub value: f64,
    pub min: f64,
    pub max: f64,
    /// Observations behind it.
    pub evidence: usize,
    pub confidence: Confidence,
}

impl Hint {
    fn of(s: &Stats) -> Hint {
        Hint {
            value: s.recent,
            min: s.min,
            max: s.max,
            evidence: s.count,
            confidence: Confidence::of(s.weight),
        }
    }
}

/// A named choice (an instrument kind, a preset, an effect chain), best first in its list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pick {
    pub name: String,
    pub evidence: usize,
    pub confidence: Confidence,
    /// Why, in a few words: "kept 4 of 5".
    pub why: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ProjectHints {
    pub tempo_bpm: Option<Hint>,
    pub time_signature: Option<Pick>,
    /// `"A minor"`.
    pub key: Option<Pick>,
    /// The scale the notes keep to, on its tonic: `"A dorian"`, `"E minor pentatonic"`. Music
    /// tools take it as a key.
    #[serde(default)]
    pub scale: Option<Pick>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NoteHints {
    pub lowest: Option<String>,
    pub highest: Option<String>,
    /// MIDI pitch the part centres on.
    pub pitch: Option<Hint>,
    pub velocity: Option<Hint>,
    pub length_beats: Option<Hint>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DeviceHints {
    pub kind: String,
    pub kept_ratio: f64,
    pub recent_kept_ratio: f64,
    /// Where each parameter settled on devices the human kept.
    pub params: BTreeMap<String, Hint>,
    /// The parameters the human turns most, most first: what they care about on this device.
    pub most_tweaked: Vec<String>,
    pub presets: Vec<Pick>,
}

/// Something not to do.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Avoid {
    /// A device kind, an agent command type (`set_param`), or what feedback was about.
    pub what: String,
    pub why: String,
    pub confidence: Confidence,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Suggestions {
    pub request: Request,
    /// Entries the profile was learnt from: 0 means there is no taste to go on yet.
    pub learnt_from: usize,
    pub project: ProjectHints,
    /// Instruments for the part (or overall), best first.
    pub instruments: Vec<Pick>,
    /// Effect chains for the part (or overall), best first.
    pub chains: Vec<Pick>,
    pub volume_db: Option<Hint>,
    pub pan: Option<Hint>,
    pub notes: Option<NoteHints>,
    /// How to set up the device asked for, or the first instrument suggested.
    pub device: Option<DeviceHints>,
    pub avoid: Vec<Avoid>,
    /// What the human said that bears on this, newest first.
    pub feedback: Vec<Feedback>,
}

/// Picks per list.
const PICKS: usize = 3;
/// Command types need this many judged agent steps before they count as a habit to avoid.
const MIN_STEPS_TO_AVOID: usize = 3;
/// Device kinds need this many lives before a low kept ratio counts.
const MIN_LIVES_TO_AVOID: usize = 2;

/// Suggestions for `req` from `p`.
pub fn suggest(p: &TasteProfile, req: &Request) -> Suggestions {
    let role = req
        .role
        .as_deref()
        .map(|r| r.trim().to_lowercase())
        .filter(|r| !r.is_empty());
    let kind = req.kind.as_deref().map(str::trim).filter(|k| !k.is_empty());
    let mut s = Suggestions {
        request: req.clone(),
        learnt_from: p.span.entries,
        project: project_hints(p),
        ..Default::default()
    };
    let role_taste = role
        .as_deref()
        .and_then(|r| p.roles.iter().find(|t| t.role == r));

    match role_taste {
        Some(rt) => {
            s.instruments =
                rank_instruments(p, rt.instruments.iter().map(|c| (c.name.as_str(), c.count)));
            s.chains = rt
                .chains
                .iter()
                .take(PICKS)
                .map(|c| {
                    pick(
                        &c.name,
                        c.count,
                        c.count as f64,
                        format!("on {} of {} {} tracks", c.count, rt.tracks, rt.role),
                    )
                })
                .collect();
            s.volume_db = rt.volume_db.as_ref().map(Hint::of);
            s.pan = rt.pan.as_ref().map(Hint::of);
            s.notes = Some(note_hints(&rt.notes));
        }
        None => {
            let synths = p
                .devices
                .iter()
                .filter(|d| d.kind.starts_with("synth.") && d.kept > 0)
                .map(|d| (d.kind.as_str(), d.kept));
            s.instruments = rank_instruments(p, synths);
            s.chains = p
                .mix
                .chains
                .iter()
                .take(PICKS)
                .map(|c| {
                    pick(
                        &c.name,
                        c.count,
                        c.count as f64,
                        format!("on {} of {} tracks", c.count, p.mix.tracks),
                    )
                })
                .collect();
            s.volume_db = p.mix.track_volume_db.as_ref().map(Hint::of);
            if role.is_none() && p.notes.notes > 0 {
                let n = &p.notes;
                s.notes = Some(NoteHints {
                    lowest: n.lowest.clone(),
                    highest: n.highest.clone(),
                    pitch: n.pitch.as_ref().map(Hint::of),
                    velocity: n.velocity.as_ref().map(Hint::of),
                    length_beats: n.length_beats.as_ref().map(Hint::of),
                });
            }
        }
    }
    // Notes on the instrument asked for, when the part has none of its own.
    if let (Some(k), true) = (kind, s.notes.is_none() || role_taste.is_none()) {
        if let Some(r) = p.notes.by_instrument.iter().find(|r| r.name == k) {
            s.notes = Some(note_hints(r));
        }
    }

    let device_kind = kind
        .map(str::to_owned)
        .or_else(|| s.instruments.first().map(|i| i.name.clone()));
    s.device = device_kind
        .as_deref()
        .and_then(|k| p.device(k))
        .map(device_hints);

    s.avoid = avoid(p, role.as_deref(), kind);
    s.feedback = relevant_feedback(p, role.as_deref(), kind);
    s
}

fn pick(name: &str, evidence: usize, weight: f64, why: String) -> Pick {
    Pick {
        name: name.to_owned(),
        evidence,
        confidence: Confidence::of(weight),
        why,
    }
}

fn project_hints(p: &TasteProfile) -> ProjectHints {
    let projects = p.span.projects.max(1);
    ProjectHints {
        tempo_bpm: p.tempo.as_ref().map(Hint::of),
        time_signature: p.time_signatures.first().map(|c| {
            pick(
                &c.name,
                c.count,
                c.count as f64,
                format!("{} of {} projects", c.count, projects),
            )
        }),
        key: p
            .notes
            .keys
            .first()
            .map(|c| {
                pick(
                    &c.name,
                    c.count,
                    c.count as f64,
                    format!("{} of {} projects", c.count, projects),
                )
            })
            .or_else(|| {
                p.notes
                    .overall_key
                    .as_ref()
                    .filter(|k| k.confidence >= 0.6)
                    .map(|k| {
                        pick(
                            &k.name,
                            1,
                            1.0,
                            format!("all notes together, {:.0}% in key", k.in_key * 100.0),
                        )
                    })
            }),
        scale: p.notes.scales.first().map(|c| {
            pick(
                &c.name,
                c.count,
                c.count as f64,
                format!("{} of {} projects", c.count, projects),
            )
        }),
    }
}

/// Instrument kinds by use, weighed by how often the human keeps them lately.
fn rank_instruments<'a>(
    p: &TasteProfile,
    used: impl Iterator<Item = (&'a str, usize)>,
) -> Vec<Pick> {
    let mut v: Vec<(f64, Pick)> = used
        .map(|(kind, count)| {
            let d = p.device(kind);
            let kept = d.map_or(1.0, |d| d.recent_kept_ratio);
            let why = match d {
                Some(d) => format!(
                    "used {count}×, kept {} of {}",
                    d.kept,
                    d.kept + d.removed + d.undone
                ),
                None => format!("used {count}×"),
            };
            let score = count as f64 * (0.25 + kept);
            (score, pick(kind, count, count as f64 * kept.max(0.2), why))
        })
        .collect();
    v.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
    v.into_iter().take(PICKS).map(|(_, p)| p).collect()
}

fn note_hints(r: &crate::taste::NoteRange) -> NoteHints {
    NoteHints {
        lowest: r.lowest.clone(),
        highest: r.highest.clone(),
        pitch: r.pitch.as_ref().map(Hint::of),
        velocity: r.velocity.as_ref().map(Hint::of),
        length_beats: r.length_beats.as_ref().map(Hint::of),
    }
}

fn device_hints(d: &DeviceTaste) -> DeviceHints {
    let params = d
        .params
        .iter()
        .filter_map(|(name, t)| Some((name.clone(), Hint::of(t.settled.as_ref()?))))
        .collect();
    let mut tweaked: Vec<(&String, usize)> = d
        .params
        .iter()
        .filter(|(_, t)| t.human_tweaks > 0)
        .map(|(n, t)| (n, t.human_tweaks))
        .collect();
    tweaked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    let mut presets: Vec<_> = d
        .presets
        .iter()
        .filter(|pr| pr.kept > 0 || pr.loaded > pr.removed)
        .collect();
    presets.sort_by(|a, b| {
        let score = |p: &&crate::taste::PresetTaste| {
            p.kept as i64 * 2 - p.removed as i64 * 2 + p.loaded as i64
        };
        score(b).cmp(&score(a)).then_with(|| a.name.cmp(&b.name))
    });
    DeviceHints {
        kind: d.kind.clone(),
        kept_ratio: d.kept_ratio,
        recent_kept_ratio: d.recent_kept_ratio,
        params,
        most_tweaked: tweaked
            .into_iter()
            .take(5)
            .map(|(n, _)| n.clone())
            .collect(),
        presets: presets
            .into_iter()
            .take(PICKS)
            .map(|pr| {
                let why = format!(
                    "loaded {}×, kept on {}, dropped on {}",
                    pr.loaded, pr.kept, pr.removed
                );
                pick(
                    &pr.name,
                    pr.loaded,
                    pr.kept as f64 + pr.loaded as f64 / 2.0,
                    why,
                )
            })
            .collect(),
    }
}

/// Whether `text` mentions the role or kind (or the kind's short name, `mono` for `synth.mono`).
fn mentions(text: &str, role: Option<&str>, kind: Option<&str>) -> bool {
    let t = text.to_lowercase();
    let short = kind.and_then(|k| k.rsplit('.').next());
    [role, kind, short]
        .into_iter()
        .flatten()
        .filter(|w| w.len() >= 2)
        .any(|w| t.contains(&w.to_lowercase()))
}

fn avoid(p: &TasteProfile, role: Option<&str>, kind: Option<&str>) -> Vec<Avoid> {
    let mut out = Vec::new();
    // Devices the human gets rid of. With a kind asked for, only that one and its namespace.
    let ns = kind.and_then(|k| k.split('.').next());
    for d in &p.devices {
        let lives = d.kept + d.removed + d.undone;
        if lives < MIN_LIVES_TO_AVOID || d.recent_kept_ratio >= 0.4 {
            continue;
        }
        if ns.is_some_and(|ns| !d.kind.starts_with(ns)) {
            continue;
        }
        out.push(Avoid {
            what: d.kind.clone(),
            why: format!(
                "the human removed {} and undid {} of {} added; kept {}",
                d.removed, d.undone, lives, d.kept
            ),
            confidence: Confidence::of((d.removed + d.undone) as f64),
        });
    }
    // Kinds of agent edit that do not stay.
    let mut by_command: BTreeMap<&str, Fates> = BTreeMap::new();
    for a in &p.agents {
        for (cmd, f) in &a.by_command {
            let t = by_command.entry(cmd).or_default();
            t.steps += f.steps;
            t.kept += f.kept;
            t.adjusted += f.adjusted;
            t.reverted += f.reverted;
            t.undone += f.undone;
        }
    }
    for (cmd, f) in by_command {
        if f.steps < MIN_STEPS_TO_AVOID || f.acceptance() >= 0.5 {
            continue;
        }
        out.push(Avoid {
            what: cmd.to_owned(),
            why: format!(
                "agent {cmd} edits: {} of {} kept ({} adjusted, {} reverted, {} undone): check with the human or stay close to their values",
                f.kept, f.steps, f.adjusted, f.reverted, f.undone
            ),
            confidence: Confidence::of((f.steps - f.kept) as f64),
        });
    }
    // What the human said they dislike, on this or (with nothing asked for) on anything.
    for f in p.feedback.iter().rev() {
        if f.sentiment.as_deref() != Some("dislike") {
            continue;
        }
        let about = f.about.clone().unwrap_or_default();
        if (role.is_some() || kind.is_some())
            && !mentions(&format!("{about} {}", f.text), role, kind)
        {
            continue;
        }
        out.push(Avoid {
            what: if about.is_empty() {
                "feedback".into()
            } else {
                about
            },
            why: format!("the human said: \"{}\"", f.text),
            confidence: Confidence::High,
        });
    }
    out
}

fn relevant_feedback(p: &TasteProfile, role: Option<&str>, kind: Option<&str>) -> Vec<Feedback> {
    let all = role.is_none() && kind.is_none();
    p.feedback
        .iter()
        .rev()
        .filter(|f| {
            all || mentions(
                &format!("{} {}", f.about.as_deref().unwrap_or(""), f.text),
                role,
                kind,
            )
        })
        .take(10)
        .cloned()
        .collect()
}

/// The suggestions as short markdown, for an agent to read before it acts.
pub fn to_markdown(s: &Suggestions) -> String {
    let mut m = String::new();
    let what = match (&s.request.role, &s.request.kind) {
        (Some(r), Some(k)) => format!("a {r} part on {k}"),
        (Some(r), None) => format!("a {r} part"),
        (None, Some(k)) => k.clone(),
        (None, None) => "a new project".into(),
    };
    let _ = writeln!(m, "# Suggestions for {what}\n");
    if s.learnt_from == 0 {
        m.push_str("Nothing logged yet: no taste to go on. Ask the human.\n");
        return m;
    }
    let hint = |h: &Hint, unit: &str| {
        let conf = match h.confidence {
            Confidence::Low => "low",
            Confidence::Medium => "medium",
            Confidence::High => "high",
        };
        let seen = match h.evidence {
            1 => "once".to_owned(),
            n if h.min == h.max => format!("always, {n} times"),
            n => format!("{}–{}{unit}, {n} times", num(h.min), num(h.max)),
        };
        format!("{}{unit} (seen {seen}, {conf} confidence)", num(h.value))
    };
    let picks = |m: &mut String, title: &str, v: &[Pick]| {
        if v.is_empty() {
            return;
        }
        let items: Vec<String> = v
            .iter()
            .map(|p| format!("{} ({})", p.name, p.why))
            .collect();
        let _ = writeln!(m, "- {title}: {}", items.join("; "));
    };
    let p = &s.project;
    if let Some(t) = &p.tempo_bpm {
        let _ = writeln!(m, "- Tempo: {}", hint(t, " BPM"));
    }
    if let Some(ts) = &p.time_signature {
        let _ = writeln!(m, "- Time signature: {} ({})", ts.name, ts.why);
    }
    if let Some(k) = &p.key {
        let _ = writeln!(m, "- Key: {} ({})", k.name, k.why);
    }
    if let Some(sc) = p
        .scale
        .as_ref()
        .filter(|sc| p.key.as_ref().is_none_or(|k| k.name != sc.name))
    {
        let _ = writeln!(m, "- Scale: {} ({}; pass it as the key)", sc.name, sc.why);
    }
    picks(&mut m, "Instrument", &s.instruments);
    picks(&mut m, "Effect chain", &s.chains);
    if let Some(v) = &s.volume_db {
        let _ = writeln!(m, "- Level: {}", hint(v, " dB"));
    }
    if let Some(v) = &s.pan {
        let _ = writeln!(m, "- Pan: {}", hint(v, ""));
    }
    if let Some(n) = &s.notes {
        if let (Some(lo), Some(hi)) = (&n.lowest, &n.highest) {
            let _ = writeln!(m, "- Notes: {lo} to {hi}");
        }
        if let Some(v) = &n.velocity {
            let _ = writeln!(m, "- Velocity: {}", hint(v, ""));
        }
        if let Some(l) = &n.length_beats {
            let _ = writeln!(m, "- Note length: {}", hint(l, " beats"));
        }
    }
    if let Some(d) = &s.device {
        let _ = writeln!(
            m,
            "\n## {} (kept {:.0}% lately)\n",
            d.kind,
            d.recent_kept_ratio * 100.0
        );
        picks(&mut m, "Presets", &d.presets);
        for (name, h) in &d.params {
            let _ = writeln!(m, "- {name}: {}", hint(h, ""));
        }
        if !d.most_tweaked.is_empty() {
            let _ = writeln!(m, "- The human turns most: {}", d.most_tweaked.join(", "));
        }
    }
    if !s.avoid.is_empty() {
        m.push_str("\n## Avoid\n\n");
        for a in &s.avoid {
            let _ = writeln!(m, "- {}: {}", a.what, a.why);
        }
    }
    if !s.feedback.is_empty() {
        m.push_str("\n## The human said\n\n");
        for f in &s.feedback {
            let sentiment = f
                .sentiment
                .as_deref()
                .map(|x| format!(" ({x})"))
                .unwrap_or_default();
            let _ = writeln!(m, "- \"{}\"{sentiment}", f.text);
        }
    }
    m
}

fn num(x: f64) -> String {
    let r = (x * 100.0).round() / 100.0;
    if r == r.trunc() {
        format!("{}", r as i64)
    } else {
        format!("{r}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::taste::{
        AgentAcceptance, Count, NoteRange, NoteTaste, ParamTaste, PresetTaste, RoleTaste, Span,
    };

    fn stats(v: &[f64]) -> Stats {
        Stats::of(v).unwrap()
    }

    fn device(kind: &str, kept: usize, removed: usize) -> DeviceTaste {
        let lives = (kept + removed) as f64;
        DeviceTaste {
            kind: kind.into(),
            added: kept + removed,
            kept,
            removed,
            kept_ratio: kept as f64 / lives,
            recent_kept_ratio: kept as f64 / lives,
            ..Default::default()
        }
    }

    fn profile() -> TasteProfile {
        let mut mono = device("synth.mono", 4, 1);
        mono.params.insert(
            "cutoff".into(),
            ParamTaste {
                settled: Some(stats(&[0.3, 0.32, 0.35, 0.3])),
                human_tweaks: 9,
            },
        );
        mono.params.insert(
            "glide".into(),
            ParamTaste {
                settled: Some(stats(&[0.1])),
                human_tweaks: 1,
            },
        );
        mono.presets = vec![
            PresetTaste {
                name: "Fat Bass".into(),
                browsed: 3,
                loaded: 4,
                kept: 3,
                removed: 0,
                replaced: 0,
            },
            PresetTaste {
                name: "Thin".into(),
                browsed: 1,
                loaded: 2,
                kept: 0,
                removed: 2,
                replaced: 0,
            },
        ];
        let mut agent = AgentAcceptance {
            agent: "claude".into(),
            ..Default::default()
        };
        agent.by_command.insert(
            "add_effect".into(),
            Fates {
                steps: 5,
                kept: 1,
                undone: 3,
                reverted: 1,
                ..Default::default()
            },
        );
        agent.by_command.insert(
            "add_notes".into(),
            Fates {
                steps: 6,
                kept: 6,
                ..Default::default()
            },
        );
        TasteProfile {
            span: Span {
                entries: 500,
                projects: 4,
                ..Default::default()
            },
            devices: vec![
                mono,
                device("synth.basic", 2, 0),
                device("fx.reverb", 0, 3),
                device("fx.eq", 6, 0),
            ],
            tempo: Some(stats(&[88.0, 90.0, 92.0, 90.0])),
            time_signatures: vec![Count {
                name: "4/4".into(),
                count: 4,
            }],
            notes: NoteTaste {
                keys: vec![Count {
                    name: "D minor".into(),
                    count: 3,
                }],
                scales: vec![Count {
                    name: "D dorian".into(),
                    count: 2,
                }],
                ..Default::default()
            },
            roles: vec![RoleTaste {
                role: "bass".into(),
                tracks: 4,
                instruments: vec![
                    Count {
                        name: "synth.mono".into(),
                        count: 3,
                    },
                    Count {
                        name: "synth.basic".into(),
                        count: 1,
                    },
                ],
                chains: vec![Count {
                    name: "fx.eq > fx.comp".into(),
                    count: 3,
                }],
                volume_db: Some(stats(&[-8.0, -7.0, -9.0])),
                pan: Some(stats(&[0.0, 0.0, 0.0])),
                notes: NoteRange {
                    name: "bass".into(),
                    notes: 120,
                    lowest: Some("E1".into()),
                    highest: Some("G2".into()),
                    pitch: Some(stats(&[36.0, 40.0, 43.0])),
                    ..Default::default()
                },
            }],
            agents: vec![agent],
            feedback: vec![
                Feedback {
                    seq: 10,
                    at_ms: 1,
                    by: "claude".into(),
                    text: "too much reverb on the bass".into(),
                    about: Some("bass".into()),
                    sentiment: Some("dislike".into()),
                },
                Feedback {
                    seq: 20,
                    at_ms: 2,
                    by: "claude".into(),
                    text: "love the pads".into(),
                    about: Some("pad".into()),
                    sentiment: Some("like".into()),
                },
            ],
            ..Default::default()
        }
    }

    #[test]
    fn a_bass_part_gets_its_instrument_settings_range_and_warnings() {
        let s = suggest(
            &profile(),
            &Request {
                role: Some("Bass".into()),
                kind: None,
            },
        );
        assert_eq!(s.instruments[0].name, "synth.mono");
        assert_eq!(s.chains[0].name, "fx.eq > fx.comp");
        assert_eq!(s.volume_db.as_ref().unwrap().value, -8.0);
        assert_eq!(s.notes.as_ref().unwrap().lowest.as_deref(), Some("E1"));
        assert_eq!(s.project.tempo_bpm.as_ref().unwrap().value, 90.0);
        // The device set-up follows the first instrument.
        let d = s.device.as_ref().unwrap();
        assert_eq!(d.kind, "synth.mono");
        let cutoff = &d.params["cutoff"];
        assert!((0.3..=0.35).contains(&cutoff.value));
        assert_eq!(cutoff.confidence, Confidence::Medium);
        assert_eq!(d.params["glide"].confidence, Confidence::Low);
        assert_eq!(d.most_tweaked[0], "cutoff");
        assert_eq!(
            d.presets.len(),
            1,
            "a preset always dropped is not suggested"
        );
        assert_eq!(d.presets[0].name, "Fat Bass");
        // Avoid: the reverb the human removes, the effects agents add that get undone, and
        // what they said about the bass; not the pads they like.
        let avoid: Vec<&str> = s.avoid.iter().map(|a| a.what.as_str()).collect();
        assert!(avoid.contains(&"fx.reverb"), "{avoid:?}");
        assert!(avoid.contains(&"add_effect"), "{avoid:?}");
        assert!(!avoid.contains(&"add_notes"), "{avoid:?}");
        assert!(avoid.contains(&"bass"), "{avoid:?}");
        assert_eq!(s.feedback.len(), 1);
        let md = to_markdown(&s);
        assert!(md.contains("# Suggestions for a Bass part"), "{md}");
        assert!(md.contains("synth.mono (used 3×, kept 4 of 5)"), "{md}");
        assert!(md.contains("cutoff: 0.3"), "{md}");
        assert!(md.contains("too much reverb"), "{md}");
    }

    #[test]
    fn a_device_kind_and_the_whole_project() {
        let p = profile();
        let s = suggest(
            &p,
            &Request {
                role: None,
                kind: Some("synth.mono".into()),
            },
        );
        assert_eq!(s.device.as_ref().unwrap().kind, "synth.mono");
        assert!(
            s.avoid.iter().all(|a| a.what != "fx.reverb"),
            "only synths for a synth"
        );
        assert_eq!(s.feedback.len(), 0, "no feedback mentions the mono synth");

        let all = suggest(&p, &Request::default());
        assert_eq!(all.instruments[0].name, "synth.mono");
        assert_eq!(all.project.time_signature.as_ref().unwrap().name, "4/4");
        assert_eq!(all.feedback.len(), 2);
        assert!(to_markdown(&all).contains("# Suggestions for a new project"));
        assert_eq!(all.project.key.as_ref().unwrap().name, "D minor");
        let scale = all.project.scale.as_ref().unwrap();
        assert_eq!((scale.name.as_str(), scale.evidence), ("D dorian", 2));
        assert!(
            to_markdown(&all).contains("- Scale: D dorian (2 of 4 projects"),
            "{}",
            to_markdown(&all)
        );

        let empty = suggest(&TasteProfile::default(), &Request::default());
        assert!(empty.instruments.is_empty());
        assert!(to_markdown(&empty).contains("no taste to go on"));
    }

    #[test]
    fn suggestions_from_a_real_log() {
        use crate::Entry;
        use std::sync::{Arc, Mutex};
        use studio_core::{
            Action, ActionSink, Actor, Command, Project, Session, Source, TrackKind,
        };
        struct Sink(Arc<Mutex<Vec<Entry>>>);
        impl ActionSink for Sink {
            fn record(
                &mut self,
                actor: &Actor,
                source: Source,
                action: &Action,
                project: &Project,
            ) {
                let mut v = self.0.lock().unwrap();
                let seq = v.len() as u64 + 1;
                v.push(Entry {
                    seq,
                    at_ms: 1_000_000 + seq * 1000,
                    actor: actor.clone(),
                    source,
                    action: action.clone(),
                    project: project.name.clone(),
                    tempo_bpm: project.tempo_bpm,
                });
            }
        }
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut s = Session::new(Project::default()).with_sink(Box::new(Sink(log.clone())));
        let h = Actor::human();
        s.execute(&h, Source::Ui, Command::SetTempo { bpm: 124.0 })
            .unwrap();
        let t = s
            .execute(
                &h,
                Source::Ui,
                Command::AddTrack {
                    name: "Bass".into(),
                    kind: TrackKind::Instrument,
                    color: None,
                    index: None,
                },
            )
            .unwrap()
            .created[0];
        let synth = s
            .execute(
                &h,
                Source::Ui,
                Command::SetInstrument {
                    track: t,
                    kind: "synth.basic".into(),
                    name: None,
                },
            )
            .unwrap()
            .created[0];
        s.execute(
            &h,
            Source::Ui,
            Command::SetParam {
                device: synth,
                param: "cutoff".into(),
                value: 0.25,
            },
        )
        .unwrap();
        let entries = log.lock().unwrap().clone();
        let p = TasteProfile::build(&entries);
        let sg = suggest(
            &p,
            &Request {
                role: Some("bass".into()),
                kind: None,
            },
        );
        assert_eq!(sg.instruments[0].name, "synth.basic");
        assert_eq!(sg.project.tempo_bpm.as_ref().unwrap().value, 124.0);
        assert_eq!(
            sg.device.as_ref().unwrap().params["cutoff"].value,
            0.25_f32 as f64
        );
    }
}
