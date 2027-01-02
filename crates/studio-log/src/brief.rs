//! The taste profile as a short list of facts: what an agent needs before it makes music for
//! this human, in few tokens, each fact with its evidence count and how sure it is. The human's
//! corrections ([`crate::corrections`]) are applied: forgotten facts are gone, pinned ones
//! replace what was learnt.
//!
//! Every fact has a key (`tempo`, `device:fx.delay`, `param:synth.mono/cutoff`...) by which the
//! human pins or forgets it and an agent asks why ([`explain`]).

use crate::corrections::Corrections;
use crate::suggest::Confidence;
use crate::taste::{Stats, TasteProfile};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fmt::Write;

/// Device kinds in a brief, most used first.
const DEVICES: usize = 8;
/// Parameters per device.
const PARAMS: usize = 3;
/// Roles in a brief.
const ROLES: usize = 6;
/// Feedback lines, newest.
const SAID: usize = 5;
/// Habits of editing agents' values afterwards.
const ADJUSTED: usize = 6;
/// Lives of a device kind before it counts as preferred or avoided.
const MIN_LIVES: usize = 2;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Fact {
    pub key: String,
    /// A number or a word: what to use.
    pub value: Value,
    /// The fact in a few words, with its range or ratio.
    pub text: String,
    /// Observations behind it (projects, device lives, edits...); 0 for a pin with no data.
    pub evidence: usize,
    pub confidence: Confidence,
    /// Set by the human: holds whatever the log says.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Brief {
    /// Entries learnt from: 0 means no taste to go on yet, only pins.
    pub learnt_from: usize,
    pub facts: Vec<Fact>,
}

impl Brief {
    pub fn get(&self, key: &str) -> Option<&Fact> {
        self.facts.iter().find(|f| f.key == key)
    }
}

/// Rounds for reading: whole numbers above 100, one decimal above 10, else two.
pub fn round(v: f64) -> f64 {
    let places = if v.abs() >= 100.0 {
        0
    } else if v.abs() >= 10.0 {
        1
    } else if v.abs() >= 1.0 {
        2
    } else {
        3
    };
    let m = 10f64.powi(places);
    (v * m).round() / m
}

fn num(v: f64) -> String {
    let r = round(v);
    if r.fract() == 0.0 {
        format!("{r:.0}")
    } else {
        format!("{r}")
    }
}

/// "120–128", or "-9 to 1" below zero, where a dash reads as another minus.
fn span(min: f64, max: f64) -> String {
    let dash = if min < 0.0 { " to " } else { "–" };
    format!("{}{dash}{}", num(min), num(max))
}

fn stat_fact(key: &str, s: &Stats, unit: &str) -> Fact {
    let u = if unit.is_empty() {
        String::new()
    } else {
        format!(" {unit}")
    };
    Fact {
        key: key.to_owned(),
        value: json!(round(s.recent)),
        text: if s.count > 1 && s.max > s.min {
            format!("{}{u} ({})", num(s.recent), span(s.min, s.max))
        } else {
            format!("{}{u}", num(s.recent))
        },
        evidence: s.count,
        confidence: Confidence::of(s.weight),
        pinned: false,
    }
}

fn word_fact(key: &str, value: &str, text: String, evidence: usize) -> Fact {
    Fact {
        key: key.to_owned(),
        value: json!(value),
        text,
        evidence,
        confidence: Confidence::of(evidence as f64),
        pinned: false,
    }
}

fn projects(n: usize) -> String {
    if n == 1 {
        "1 project".into()
    } else {
        format!("{n} projects")
    }
}

fn pct(x: f64) -> String {
    format!("{:.0}%", (x * 100.0).clamp(0.0, 100.0))
}

/// The facts learnt in `p` with `c` applied (pass the profile as built: forgets are applied
/// here).
pub fn brief(p: &TasteProfile, c: &Corrections) -> Brief {
    brief_with_devices(p, c, &|_, _| None)
}

/// A device parameter's default: `(kind, param)` → value, from the devices' own descriptions.
pub type Defaults<'a> = &'a dyn Fn(&str, &str) -> Option<f64>;

/// [`brief`], with the devices' defaults known: EQ moves (`eq:<kind>`) can then place a band
/// whose gain the human set but whose frequency they left alone.
pub fn brief_with_devices(p: &TasteProfile, c: &Corrections, defaults: Defaults) -> Brief {
    let mut p = p.clone();
    c.apply(&mut p);
    let mut facts = Vec::new();

    if let Some(t) = &p.tempo {
        facts.push(stat_fact("tempo", t, "bpm"));
    }
    if let Some(ts) = p.time_signatures.first() {
        facts.push(word_fact(
            "time_signature",
            &ts.name,
            format!("{} in {}", ts.name, projects(ts.count)),
            ts.count,
        ));
    }
    if let Some(k) = &p.notes.overall_key {
        let projects: usize = p.notes.keys.iter().map(|k| k.count).sum();
        let mut f = word_fact(
            "key",
            &k.name,
            format!("{} ({} in key)", k.name, pct(k.in_key)),
            projects.max(1),
        );
        if k.confidence < 0.5 {
            f.confidence = Confidence::Low;
        }
        facts.push(f);
    }
    if let Some(s) = p.notes.scales.first() {
        facts.push(word_fact(
            "scale",
            &s.name,
            format!("{} in {}", s.name, projects(s.count)),
            s.count,
        ));
    }

    let m = &p.mix;
    if let Some(s) = &m.track_volume_db {
        facts.push(stat_fact("mix:level", s, "dB"));
    }
    if let Some(s) = &m.pan_abs {
        let mut f = stat_fact("mix:width", s, "|pan|");
        f.text = if m.panned_share <= 0.0 || s.max <= 0.0 {
            "every track centred".to_owned()
        } else {
            format!(
                "{} of tracks off centre, panned up to {}",
                pct(m.panned_share),
                pct(s.max)
            )
        };
        facts.push(f);
    }
    if let Some(s) = &m.effects_per_track {
        facts.push(stat_fact("mix:effects", s, "per track"));
    }
    if let Some(c) = m.chains.first() {
        facts.push(word_fact(
            "mix:chain",
            &c.name,
            format!(
                "{} on {} track{}",
                c.name,
                c.count,
                if c.count == 1 { "" } else { "s" }
            ),
            c.count,
        ));
    }
    if let Some(s) = &m.master_volume_db {
        facts.push(stat_fact("mix:master_level", s, "dB"));
    }
    if let Some(c) = m.master_chains.first() {
        facts.push(word_fact(
            "mix:master_chain",
            &c.name,
            format!("{} in {}", c.name, projects(c.count)),
            c.count,
        ));
    }
    if let Some((kind, s)) = reverb_amount(&p) {
        let mut f = stat_fact("mix:reverb", s, "");
        f.text = format!("{} wet on {kind}", f.text);
        facts.push(f);
    }

    for d in p.devices.iter().filter(|d| d.added > 0).take(DEVICES) {
        let lives = d.kept + d.removed + d.undone;
        let verdict = if lives >= MIN_LIVES && d.recent_kept_ratio >= 0.6 {
            "prefer"
        } else if lives >= MIN_LIVES && d.recent_kept_ratio < 0.34 {
            "avoid"
        } else {
            "uses"
        };
        facts.push(word_fact(
            &format!("device:{}", d.kind),
            verdict,
            format!(
                "{verdict}: kept {} of {lives}, lately {}",
                d.kept,
                pct(d.recent_kept_ratio)
            ),
            lives,
        ));
        let mut params: Vec<_> = d
            .params
            .iter()
            .filter_map(|(name, t)| t.settled.as_ref().map(|s| (name, s, t.human_tweaks)))
            .collect();
        params.sort_by(|a, b| (b.2, b.1.count).cmp(&(a.2, a.1.count)).then(a.0.cmp(b.0)));
        for (name, s, tweaks) in params.into_iter().take(PARAMS) {
            let mut f = stat_fact(&format!("param:{}/{name}", d.kind), s, "");
            if tweaks > 0 {
                f.text = format!("{}, turned {tweaks}×", f.text);
            }
            facts.push(f);
        }
        if let Some(pr) = d.presets.iter().find(|pr| pr.kept > 0) {
            facts.push(word_fact(
                &format!("preset:{}/{}", d.kind, pr.name),
                "keeps",
                if pr.replaced > 0 {
                    format!(
                        "kept {}, dropped {}, swapped for another {}×",
                        pr.kept, pr.removed, pr.replaced
                    )
                } else {
                    format!("kept {}, dropped {}", pr.kept, pr.removed)
                },
                pr.kept + pr.removed,
            ));
        }
    }

    for d in p.devices.iter().filter(|d| d.kept > 0).take(DEVICES) {
        let key = format!("eq:{}", d.kind);
        if c.is_forgotten(&key) {
            continue;
        }
        let moves = eq_moves(d, defaults);
        if moves.is_empty() {
            continue;
        }
        let text: Vec<String> = moves.iter().map(EqMove::text).collect();
        let evidence = moves.iter().map(|m| m.count).max().unwrap_or(0);
        let weight = moves.iter().map(|m| m.weight).fold(f64::INFINITY, f64::min);
        facts.push(Fact {
            key,
            value: json!(moves.len()),
            text: text.join(", "),
            evidence,
            confidence: Confidence::of(weight),
            pinned: false,
        });
    }

    for r in p.roles.iter().take(ROLES) {
        let Some(inst) = r.instruments.first() else {
            continue;
        };
        let mut text = inst.name.clone();
        if let Some(c) = r.chains.first().filter(|c| !c.name.is_empty()) {
            let _ = write!(text, " > {}", c.name);
        }
        if let Some(v) = &r.volume_db {
            let _ = write!(text, ", {} dB", num(v.recent));
        }
        if let (Some(lo), Some(hi)) = (&r.notes.lowest, &r.notes.highest) {
            let _ = write!(text, ", {lo}–{hi}");
        }
        facts.push(word_fact(
            &format!("role:{}", r.role),
            &inst.name,
            text,
            r.tracks,
        ));
    }

    for a in p.agents.iter().filter(|a| a.fates.steps > 0) {
        let mut text = format!(
            "keeps {} of {} edits, lately {}",
            pct(a.acceptance),
            a.fates.steps,
            pct(a.recent_acceptance)
        );
        let worst = a
            .by_command
            .iter()
            .filter(|(_, f)| f.steps >= 2 && f.undone + f.reverted > 0)
            .max_by(|x, y| {
                (x.1.undone + x.1.reverted)
                    .cmp(&(y.1.undone + y.1.reverted))
                    .then(y.0.cmp(x.0))
            });
        if let Some((cmd, f)) = worst {
            let _ = write!(
                text,
                "; takes back {cmd} {} of {}",
                f.undone + f.reverted,
                f.steps
            );
        }
        facts.push(Fact {
            key: format!("agent:{}", a.agent),
            value: json!(round(a.acceptance)),
            text,
            evidence: a.fates.steps,
            confidence: Confidence::of(a.fates.steps as f64 / 2.0),
            pinned: false,
        });
    }

    for h in p
        .adjustments
        .iter()
        .filter(|h| h.direction != "mixed")
        .take(ADJUSTED)
    {
        facts.push(Fact {
            key: format!("adjust:{}", h.key),
            value: json!(round(h.delta.recent)),
            text: format!(
                "you turn agents' values {}: {} → {} ({}×)",
                h.direction,
                num(h.from.recent),
                num(h.to.recent),
                h.count
            ),
            evidence: h.count,
            confidence: Confidence::of(h.delta.weight),
            pinned: false,
        });
    }

    for f in p.feedback.iter().rev().take(SAID) {
        let mut text = format!("\"{}\"", f.text);
        if let Some(a) = &f.about {
            let _ = write!(text, " about {a}");
        }
        if let Some(s) = &f.sentiment {
            let _ = write!(text, " ({s})");
        }
        facts.push(Fact {
            key: format!("said:{}", f.seq),
            value: json!(f.text),
            text,
            evidence: 1,
            confidence: Confidence::High,
            pinned: false,
        });
    }

    for pin in &c.pins {
        let shown = match &pin.value {
            Value::String(s) => s.clone(),
            Value::Number(n) => n.to_string(),
            v => v.to_string(),
        };
        let text = match &pin.note {
            Some(n) => format!("{shown} (pinned: \"{n}\")"),
            None => format!("{shown} (pinned)"),
        };
        match facts.iter_mut().find(|f| f.key == pin.key) {
            Some(f) => {
                f.value = pin.value.clone();
                f.text = text;
                f.confidence = Confidence::High;
                f.pinned = true;
            }
            None => facts.push(Fact {
                key: pin.key.clone(),
                value: pin.value.clone(),
                text,
                evidence: 0,
                confidence: Confidence::High,
                pinned: true,
            }),
        }
    }

    Brief {
        learnt_from: p.span.entries,
        facts,
    }
}

/// Bands per EQ fact, the biggest moves first.
const EQ_BANDS: usize = 3;
/// Gains closer to 0 dB than this are left as they were, not a move.
const EQ_MIN_DB: f64 = 1.0;

/// One band the human keeps cut or boosted.
#[derive(Debug, Clone, PartialEq)]
pub struct EqMove {
    pub freq_hz: f64,
    pub gain_db: f64,
    /// Kept devices it rests on, and their recency weight.
    pub count: usize,
    pub weight: f64,
}

impl EqMove {
    fn text(&self) -> String {
        let way = if self.gain_db < 0.0 { "cuts" } else { "boosts" };
        let f = if self.freq_hz >= 1000.0 {
            format!("{} kHz", num(self.freq_hz / 1000.0))
        } else {
            format!("{} Hz", num(self.freq_hz))
        };
        format!("{way} {} dB at {f}", num(self.gain_db.abs()))
    }
}

/// The bands of an EQ-like device (parameters `<band>_gain` in dB beside `<band>_freq`) where
/// the human leaves the gain away from 0 on the devices they keep. A band's frequency is where
/// it settled, else the device's default.
pub fn eq_moves(d: &crate::taste::DeviceTaste, defaults: Defaults) -> Vec<EqMove> {
    let mut out: Vec<EqMove> = d
        .params
        .iter()
        .filter_map(|(name, t)| {
            let band = name.strip_suffix("_gain")?;
            let gain = t.settled.as_ref()?;
            if gain.recent.abs() < EQ_MIN_DB {
                return None;
            }
            let freq_param = format!("{band}_freq");
            let freq = d
                .params
                .get(&freq_param)
                .and_then(|f| f.settled.as_ref())
                .map(|f| f.recent)
                .or_else(|| defaults(&d.kind, &freq_param))?;
            Some(EqMove {
                freq_hz: freq,
                gain_db: gain.recent,
                count: gain.count,
                weight: gain.weight,
            })
        })
        .collect();
    out.sort_by(|a, b| b.gain_db.abs().total_cmp(&a.gain_db.abs()));
    out.truncate(EQ_BANDS);
    out.sort_by(|a, b| a.freq_hz.total_cmp(&b.freq_hz));
    out
}

/// Where the human leaves the wet amount of their reverbs, if they kept any.
fn reverb_amount(p: &TasteProfile) -> Option<(&str, &Stats)> {
    p.devices
        .iter()
        .filter(|d| d.kind.contains("reverb") || d.kind.contains("plate"))
        .find_map(|d| {
            ["mix", "wet", "amount", "dry_wet"]
                .iter()
                .find_map(|n| d.params.get(*n).and_then(|t| t.settled.as_ref()))
                .map(|s| (d.kind.as_str(), s))
        })
}

/// One line per fact, `key = text [evidence, confidence]`: the cheapest form for a prompt.
pub fn to_text(b: &Brief) -> String {
    if b.facts.is_empty() {
        return if b.learnt_from == 0 {
            "No taste learnt yet: nothing in the action log.".to_owned()
        } else {
            format!("Nothing settled yet from {} logged actions.", b.learnt_from)
        };
    }
    let mut out = format!(
        "Taste (from {} actions; [evidence, confidence]; pinned = the human's own word):\n",
        b.learnt_from
    );
    for f in &b.facts {
        let conf = match f.confidence {
            Confidence::Low => "low",
            Confidence::Medium => "med",
            Confidence::High => "high",
        };
        let _ = writeln!(out, "{} = {} [{}, {conf}]", f.key, f.text, f.evidence);
    }
    out
}

/// Why the profile says what it says under `key`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Explanation {
    pub key: String,
    /// The fact as the brief has it; none when there is none (forgotten, or never learnt).
    pub fact: Option<Fact>,
    /// The human forgot it: the profile leaves it out until it is pinned or unset.
    pub forgotten: bool,
    /// What was learnt under a pin, when the human pinned something else.
    pub learnt: Option<Fact>,
    /// The figures behind it, a line each.
    pub because: Vec<String>,
    /// A `query_actions` filter for the log entries it was learnt from.
    pub query: Option<Value>,
}

/// Explains `key` from `p` (as built) and `c`.
pub fn explain(p: &TasteProfile, c: &Corrections, key: &str) -> Explanation {
    explain_with_devices(p, c, key, &|_, _| None)
}

/// [`explain`] with the devices' defaults known (see [`brief_with_devices`]).
pub fn explain_with_devices(
    p: &TasteProfile,
    c: &Corrections,
    key: &str,
    defaults: Defaults,
) -> Explanation {
    let fact = brief_with_devices(p, c, defaults).get(key).cloned();
    let learnt = c.pinned(key).and_then(|_| {
        brief_with_devices(p, &Corrections::default(), defaults)
            .get(key)
            .cloned()
    });
    let mut because = Vec::new();
    let mut query = None;
    let st = |s: &Stats| {
        format!(
            "{} values, {}–{}, median {}, mean {}, lately {} (recency weight {:.1})",
            s.count,
            num(s.min),
            num(s.max),
            num(s.median),
            num(s.mean),
            num(s.recent),
            s.weight
        )
    };
    let (area, rest) = key.split_once(':').unwrap_or((key, ""));
    match area {
        "tempo" => {
            if let Some(s) = &p.tempo {
                because.push(format!("tempos of the projects as left: {}", st(s)));
            }
            query = Some(json!({ "command_types": ["set_tempo"] }));
        }
        "time_signature" => {
            for t in &p.time_signatures {
                because.push(format!("{} in {} projects", t.name, t.count));
            }
        }
        "key" | "scale" => {
            if let Some(k) = &p.notes.overall_key {
                because.push(format!(
                    "all kept notes together read as {} (fit {:.2}, {} in key)",
                    k.name,
                    k.confidence,
                    pct(k.in_key)
                ));
            }
            for k in p.notes.keys.iter().chain(&p.notes.scales) {
                because.push(format!("{}: {} projects", k.name, k.count));
            }
            query = Some(json!({ "command_types": ["add_notes", "set_notes"] }));
        }
        "mix" => {
            let m = &p.mix;
            let s = match rest {
                "level" => m.track_volume_db.as_ref(),
                "width" => m.pan_abs.as_ref(),
                "effects" => m.effects_per_track.as_ref(),
                "master_level" => m.master_volume_db.as_ref(),
                "reverb" => reverb_amount(p).map(|(_, s)| s),
                _ => None,
            };
            if let Some(s) = s {
                because.push(format!("over {} tracks as left: {}", m.tracks, st(s)));
            }
            let list = match rest {
                "chain" => &m.chains,
                "master_chain" => &m.master_chains,
                _ => &m.track_effects,
            };
            for c in list.iter().take(5) {
                because.push(format!("{}: {}", c.name, c.count));
            }
            query = Some(
                json!({ "command_types": ["set_track_volume", "set_track_pan", "add_effect", "set_param"], "actor_kind": "human" }),
            );
        }
        "device" | "param" | "preset" => {
            let kind = rest.split('/').next().unwrap_or(rest);
            if let Some(d) = p.device(kind) {
                because.push(format!(
                    "added {} times ({} by the human, {} by agents): kept {}, removed {}, undone {}",
                    d.added, d.added_by_human, d.added_by_agent, d.kept, d.removed, d.undone
                ));
                because.push(format!(
                    "kept {} overall, {} lately",
                    pct(d.kept_ratio),
                    pct(d.recent_kept_ratio)
                ));
                if let Some(name) = rest.split_once('/').map(|(_, n)| n) {
                    if area == "param" {
                        if let Some(t) = d.params.get(name) {
                            if let Some(s) = &t.settled {
                                because.push(format!("settled on kept devices: {}", st(s)));
                            }
                            because.push(format!("the human turned it {} times", t.human_tweaks));
                        }
                    } else if let Some(pr) = d.presets.iter().find(|pr| pr.name == name) {
                        because.push(format!(
                            "browsed {}, loaded {}, kept {}, dropped {}, swapped for another {}",
                            pr.browsed, pr.loaded, pr.kept, pr.removed, pr.replaced
                        ));
                    }
                }
            }
            query = Some(json!({ "device": kind }));
        }
        "eq" => {
            if let Some(d) = p.device(rest) {
                for m in eq_moves(d, defaults) {
                    because.push(format!("{} on {} kept devices", m.text(), m.count));
                }
                because.push(format!("{} kept of {} added", d.kept, d.added));
            }
            query = Some(json!({ "device": rest }));
        }
        "role" => {
            if let Some(r) = p.roles.iter().find(|r| r.role == rest) {
                because.push(format!("{} tracks named as {}", r.tracks, r.role));
                for i in &r.instruments {
                    because.push(format!("instrument {}: {}", i.name, i.count));
                }
                for c in r.chains.iter().take(3) {
                    because.push(format!("chain {}: {}", c.name, c.count));
                }
            }
        }
        "agent" => {
            if let Some(a) = p.agents.iter().find(|a| a.agent == rest) {
                let f = &a.fates;
                because.push(format!(
                    "{} edits judged: kept {}, adjusted {}, reverted {}, undone {} (withdrawn {})",
                    f.steps, f.kept, f.adjusted, f.reverted, f.undone, f.withdrawn
                ));
                for (cmd, f) in &a.by_command {
                    because.push(format!(
                        "{cmd}: kept {} of {}, undone {}, reverted {}",
                        f.kept, f.steps, f.undone, f.reverted
                    ));
                }
            }
            query = Some(json!({ "actor_name": rest }));
        }
        "adjust" => {
            if let Some(h) = p.adjustments.iter().find(|h| h.key == rest) {
                because.push(format!(
                    "{} agent values changed by the human, {}: from {} to {} lately",
                    h.count,
                    h.direction,
                    num(h.from.recent),
                    num(h.to.recent)
                ));
                because.push(format!("change: {}", st(&h.delta)));
                because.push(format!("agents: {}", h.agents.join(", ")));
            }
            query = Some(
                json!({ "actor_kind": "human", "command_types": ["set_param", "set_params", "set_track_volume", "set_track_pan", "set_master_volume", "set_tempo"] }),
            );
        }
        "said" => {
            if let Some(f) = p.feedback.iter().find(|f| f.seq.to_string() == rest) {
                because.push(format!("logged by {} at seq {}", f.by, f.seq));
            }
            query = Some(json!({ "event_whats": ["feedback"] }));
        }
        _ => {}
    }
    if let Some(pin) = c.pinned(key) {
        because.insert(0, format!("pinned by the human (Unix ms {})", pin.at_ms));
    }
    let forgotten = c.is_forgotten(key);
    if forgotten {
        because.insert(0, "the human told the profile to forget this".to_owned());
    }
    Explanation {
        key: key.to_owned(),
        fact,
        forgotten,
        learnt,
        because,
        query,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::taste::{AgentAcceptance, Count, DeviceTaste, Fates, ParamTaste};

    fn profile() -> TasteProfile {
        let mut p = TasteProfile {
            tempo: Stats::of(&[120.0, 124.0, 128.0]),
            time_signatures: vec![Count {
                name: "4/4".into(),
                count: 3,
            }],
            ..Default::default()
        };
        p.span.entries = 40;
        let mut rev = DeviceTaste {
            kind: "fx.reverb".into(),
            added: 4,
            kept: 3,
            removed: 1,
            kept_ratio: 0.75,
            recent_kept_ratio: 0.8,
            ..Default::default()
        };
        rev.params.insert(
            "mix".into(),
            ParamTaste {
                settled: Stats::of(&[0.2, 0.25, 0.3]),
                human_tweaks: 5,
            },
        );
        let chorus = DeviceTaste {
            kind: "fx.chorus".into(),
            added: 3,
            removed: 3,
            ..Default::default()
        };
        p.devices = vec![rev, chorus];
        let mut by_command = std::collections::BTreeMap::new();
        by_command.insert(
            "set_param".into(),
            Fates {
                steps: 4,
                kept: 1,
                undone: 3,
                ..Default::default()
            },
        );
        p.agents = vec![AgentAcceptance {
            agent: "claude".into(),
            fates: Fates {
                steps: 10,
                kept: 7,
                undone: 3,
                ..Default::default()
            },
            acceptance: 0.7,
            recent_acceptance: 0.6,
            by_command,
            ..Default::default()
        }];
        p
    }

    #[test]
    fn a_brief_states_facts_with_evidence() {
        let b = brief(&profile(), &Corrections::default());
        let tempo = b.get("tempo").unwrap();
        assert_eq!((tempo.value.as_f64(), tempo.evidence), (Some(124.0), 3));
        assert_eq!(tempo.text, "124 bpm (120–128)");
        assert_eq!(b.get("device:fx.reverb").unwrap().value, "prefer");
        assert_eq!(b.get("device:fx.chorus").unwrap().value, "avoid");
        assert_eq!(b.get("param:fx.reverb/mix").unwrap().value, 0.25);
        assert!(b.get("mix:reverb").unwrap().text.contains("fx.reverb"));
        let agent = b.get("agent:claude").unwrap();
        assert!(
            agent.text.contains("takes back set_param 3 of 4"),
            "{}",
            agent.text
        );
        assert_eq!(span(-9.0, 1.0), "-9 to 1");
        assert_eq!(span(120.0, 128.0), "120–128");
        let mut p = profile();
        p.mix.pan_abs = Stats::of(&[0.0, 0.0, 0.5]);
        p.mix.panned_share = 1.0 / 3.0;
        let w = brief(&p, &Corrections::default());
        assert_eq!(
            w.get("mix:width").unwrap().text,
            "33% of tracks off centre, panned up to 50%"
        );
        p.mix.pan_abs = Stats::of(&[0.0]);
        p.mix.panned_share = 0.0;
        let w = brief(&p, &Corrections::default());
        assert_eq!(w.get("mix:width").unwrap().text, "every track centred");
        let text = to_text(&b);
        assert!(
            text.contains("tempo = 124 bpm (120–128) [3, med]"),
            "{text}"
        );
        assert!(text.len() < 1_000, "cheap: {} bytes", text.len());
    }

    #[test]
    fn corrections_shape_the_brief() {
        let mut c = Corrections::default();
        c.pin("tempo", json!(140), Some("I only do 140".into()), 1);
        c.pin("key", json!("F minor"), None, 1);
        c.forget("device:fx.chorus", 1);
        let b = brief(&profile(), &c);
        let tempo = b.get("tempo").unwrap();
        assert!(tempo.pinned && tempo.value == 140 && tempo.evidence == 3);
        assert_eq!(tempo.text, "140 (pinned: \"I only do 140\")");
        let key = b.get("key").unwrap();
        assert!(key.pinned && key.evidence == 0, "pinned without data");
        assert!(b.get("device:fx.chorus").is_none());

        let e = explain(&profile(), &c, "tempo");
        assert_eq!(e.fact.unwrap().value, 140);
        assert_eq!(e.learnt.unwrap().value, 124.0);
        assert!(e.because[0].starts_with("pinned"));
        let e = explain(&profile(), &c, "device:fx.chorus");
        assert!(e.forgotten && e.fact.is_none());
        assert_eq!(e.query, Some(json!({ "device": "fx.chorus" })));
        assert!(e.because.iter().any(|l| l.contains("removed 3")));
    }

    #[test]
    fn eq_moves_read_as_cuts_and_boosts() {
        let mut p = profile();
        let mut eq = DeviceTaste {
            kind: "fx.eq".into(),
            added: 3,
            kept: 3,
            ..Default::default()
        };
        let set = |v: &[f64]| ParamTaste {
            settled: Stats::of(v),
            human_tweaks: 1,
        };
        eq.params.insert("b2_gain".into(), set(&[-3.0, -3.5, -2.5]));
        eq.params.insert("b4_gain".into(), set(&[2.0, 2.0]));
        eq.params.insert("b4_freq".into(), set(&[8000.0, 8000.0]));
        eq.params.insert("b1_gain".into(), set(&[0.5]));
        eq.params.insert("output".into(), set(&[-1.0]));
        p.devices.push(eq);
        // Without the device's defaults, band 2's frequency is unknown: only band 4 shows.
        let b = brief(&p, &Corrections::default());
        assert_eq!(b.get("eq:fx.eq").unwrap().text, "boosts 2 dB at 8 kHz");
        let defaults =
            |kind: &str, param: &str| (kind == "fx.eq" && param == "b2_freq").then_some(400.0);
        let b = brief_with_devices(&p, &Corrections::default(), &defaults);
        let f = b.get("eq:fx.eq").unwrap();
        assert_eq!(f.text, "cuts 3 dB at 400 Hz, boosts 2 dB at 8 kHz");
        assert_eq!(f.evidence, 3);
        let mut c = Corrections::default();
        c.forget("device:fx.eq", 1);
        assert!(brief_with_devices(&p, &c, &defaults)
            .get("eq:fx.eq")
            .is_none());
    }

    #[test]
    fn an_empty_profile_says_so() {
        let b = brief(&TasteProfile::default(), &Corrections::default());
        assert!(b.facts.is_empty());
        assert!(to_text(&b).starts_with("No taste learnt yet"));
        assert_eq!(round(123.4), 123.0);
        assert_eq!(round(-18.46), -18.5);
        assert_eq!(round(-8.456), -8.46);
        assert_eq!(round(0.12345), 0.123);
    }
}
