//! Semantic sound controls: "brighter", "warmer", "more space"... as parameter moves.
//!
//! Every built-in instrument and effect has a table (see [`tables`]) saying, per adjective,
//! which of its parameters move, by how much and within which musical range. Devices without a
//! table (hosted plugins, new devices) get a [`generic`] mapping read from their
//! [`ParamInfo`]s: units, ids, names and groups. Nothing here touches the project: [`plan`]
//! says what would change, and the caller turns that into one `Command::SetParams` per device
//! ([`Plan::command`]), so the edit is undoable like any other.
//!
//! `amount` scales a move: 1 is one clear, tasteful step; 0.5 half of it; 2 two steps; a
//! negative amount goes the other way ("brighter" by -1 is a step darker).

mod computed;
pub mod generic;
pub mod sends;
pub mod tables;

use serde::Serialize;
use std::collections::BTreeMap;
use studio_core::{Command, Id};
use studio_device::{DeviceInfo, ParamInfo, Unit};

/// A word for a change of sound.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Adjective {
    Brighter,
    Darker,
    Warmer,
    Punchier,
    Wider,
    MoreSpace,
    Dirtier,
    Softer,
}

impl Adjective {
    pub const ALL: [Adjective; 8] = [
        Adjective::Brighter,
        Adjective::Darker,
        Adjective::Warmer,
        Adjective::Punchier,
        Adjective::Wider,
        Adjective::MoreSpace,
        Adjective::Dirtier,
        Adjective::Softer,
    ];

    /// The id used over the wire: "brighter", "more_space", ...
    pub fn id(self) -> &'static str {
        match self {
            Adjective::Brighter => "brighter",
            Adjective::Darker => "darker",
            Adjective::Warmer => "warmer",
            Adjective::Punchier => "punchier",
            Adjective::Wider => "wider",
            Adjective::MoreSpace => "more_space",
            Adjective::Dirtier => "dirtier",
            Adjective::Softer => "softer",
        }
    }

    /// The label a person reads: "Brighter", "More space", ...
    pub fn label(self) -> &'static str {
        match self {
            Adjective::Brighter => "Brighter",
            Adjective::Darker => "Darker",
            Adjective::Warmer => "Warmer",
            Adjective::Punchier => "Punchier",
            Adjective::Wider => "Wider",
            Adjective::MoreSpace => "More space",
            Adjective::Dirtier => "Dirtier",
            Adjective::Softer => "Softer",
        }
    }

    /// What it does, in one line.
    pub fn description(self) -> &'static str {
        match self {
            Adjective::Brighter => {
                "More top end: filters open, treble and air up, upper harmonics in."
            }
            Adjective::Darker => "Less top end: filters close, treble down, highs damped.",
            Adjective::Warmer => "Fuller lows and low mids, gentler highs, a little saturation.",
            Adjective::Punchier => {
                "Sharper attacks and transients, tighter lows, snappier envelopes."
            }
            Adjective::Wider => "More stereo: width, spread, detune and unison.",
            Adjective::MoreSpace => "More room: reverb and delay up, longer tails and releases.",
            Adjective::Dirtier => "More drive, grit, noise and resonance.",
            Adjective::Softer => "Gentler: slower attacks, less drive and bite, smoother highs.",
        }
    }

    /// The adjective whose moves, negated, stand in when a device has none of its own.
    pub fn opposite(self) -> Option<Adjective> {
        match self {
            Adjective::Brighter => Some(Adjective::Darker),
            Adjective::Darker => Some(Adjective::Brighter),
            Adjective::Punchier => Some(Adjective::Softer),
            Adjective::Softer => Some(Adjective::Punchier),
            _ => None,
        }
    }

    /// Reads a phrase of one or more adjectives with optional degree words, each with its
    /// amount: "a bit brighter and much wider" is `[(Brighter, 0.5), (Wider, 2.0)]`; "less
    /// wide" is `[(Wider, -1.0)]`. Parts are separated by commas, "and", "&" or "+".
    pub fn parse_phrase(s: &str) -> Option<Vec<(Adjective, f32)>> {
        let lower = s
            .to_ascii_lowercase()
            .replace([',', '&', '+', ';'], " and ");
        let mut out = Vec::new();
        for part in lower.split(" and ") {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            if let Some(a) = Adjective::parse(part) {
                out.push((a, 1.0));
                continue;
            }
            if let Some((a, k)) = Adjective::parse_inverse(part) {
                out.push((a, k));
                continue;
            }
            let mut amount = 1.0;
            let mut rest = part;
            loop {
                let before = rest;
                for (w, k) in [
                    ("make it ", 1.0),
                    ("a tiny bit ", 0.25),
                    ("a touch ", 0.5),
                    ("a little ", 0.5),
                    ("a bit ", 0.5),
                    ("slightly ", 0.5),
                    ("somewhat ", 0.5),
                    ("much ", 2.0),
                    ("way ", 2.0),
                    ("a lot ", 2.0),
                    ("very ", 2.0),
                    ("lots ", 2.0),
                    ("less ", -1.0),
                ] {
                    if let Some(r) = rest.strip_prefix(w) {
                        amount *= k;
                        rest = r.trim_start();
                    }
                }
                if let Some(r) = rest.strip_suffix(" please") {
                    rest = r;
                }
                for w in [" a lot", " a little", " a bit"] {
                    if let Some(r) = rest.strip_suffix(w) {
                        amount *= if w == " a lot" { 2.0 } else { 0.5 };
                        rest = r;
                    }
                }
                if rest == before {
                    break;
                }
            }
            let (adj, sign) = match Adjective::parse(rest) {
                Some(a) => (a, 1.0),
                None => Adjective::parse_inverse(rest)?,
            };
            out.push((adj, amount * sign));
        }
        (!out.is_empty()).then_some(out)
    }

    /// Words for the other way of an adjective that has no opposite of its own: "drier" is
    /// more space by -1, "narrower" wider by -1, "cleaner" dirtier by -1, "thinner" warmer by -1.
    pub fn parse_inverse(s: &str) -> Option<(Adjective, f32)> {
        let n = s.trim().to_ascii_lowercase();
        let a = match n.as_str() {
            "drier" | "dryer" | "dry" | "closer" | "tighter room" | "less reverb"
            | "less space" | "more upfront" | "upfront" => Adjective::MoreSpace,
            "narrower" | "narrow" | "mono" | "more mono" | "less wide" => Adjective::Wider,
            "cleaner" | "clean" | "less dirty" | "less distorted" | "purer" | "pure" => {
                Adjective::Dirtier
            }
            "thinner" | "thin" | "leaner" | "lean" | "colder" | "cold" | "less warm" => {
                Adjective::Warmer
            }
            _ => return None,
        };
        Some((a, -1.0))
    }

    /// Reads an adjective from what a person or agent might type: "brighter", "bright",
    /// "More space", "more-space", "roomier", "dirty", "gentler", ...
    pub fn parse(s: &str) -> Option<Adjective> {
        let n: String = s
            .trim()
            .to_ascii_lowercase()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { ' ' })
            .collect();
        let n = n.split_whitespace().collect::<Vec<_>>().join(" ");
        let n = n.strip_prefix("make it ").unwrap_or(&n);
        let n = n.strip_prefix("more ").map_or(n.to_string(), |rest| {
            if rest == "space" || rest == "room" || rest == "ambience" || rest == "air" {
                format!("more {rest}")
            } else {
                rest.to_string()
            }
        });
        Some(match n.as_str() {
            "brighter" | "bright" | "brightness" | "more air" | "airy" | "airier" | "crisper"
            | "crisp" | "sharper" | "treble" => Adjective::Brighter,
            "darker" | "dark" | "duller" | "dull" | "muffled" | "less bright" => Adjective::Darker,
            "warmer" | "warm" | "warmth" | "fuller" | "full" | "fatter" | "fat" => {
                Adjective::Warmer
            }
            "punchier" | "punchy" | "punch" | "snappier" | "snappy" | "tighter" | "tight"
            | "harder" => Adjective::Punchier,
            "wider" | "wide" | "width" | "stereo" | "broader" | "bigger" => Adjective::Wider,
            "more space" | "space" | "spacious" | "more room" | "roomier" | "room"
            | "more ambience" | "ambience" | "wetter" | "wet" | "reverb" => Adjective::MoreSpace,
            "dirtier" | "dirty" | "dirt" | "grittier" | "gritty" | "grit" | "crunchier"
            | "crunchy" | "distorted" | "driven" | "nastier" | "rougher" | "rough" => {
                Adjective::Dirtier
            }
            "softer" | "soft" | "gentler" | "gentle" | "smoother" | "smooth" | "rounder"
            | "round" | "mellower" | "mellow" => Adjective::Softer,
            _ => return None,
        })
    }
}

/// How a parameter moves at `amount` 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    /// Adds this many units (dB, cents, 0..1 ...).
    Add(f32),
    /// Adds this many whole steps, rounding the result (unison voices, drawbars, choices).
    /// Growing from below a positive `lo` starts from `lo`, as [`Step::Mul`] does.
    Steps(f32),
    /// Multiplies by this factor (frequencies, times, ratios): ×2 is an octave up.
    Mul(f32),
    /// Sets this value when `amount` is at least 0.5 (a switch or a choice).
    Set(f32),
    /// Sets the second value when the parameter currently holds the first (turns a filter on,
    /// a mono delay stereo) and `amount` is at least 0.5.
    SetIf(f32, f32),
}

/// One parameter move of an adjective.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Move {
    pub param: &'static str,
    pub step: Step,
    /// The musical range: a move never pushes the value past these (though it leaves a value
    /// already beyond them where it is). Growing a [`Step::Mul`] starts from `lo` when the value
    /// is below it, so a near-zero attack still lengthens audibly.
    pub lo: f32,
    pub hi: f32,
    /// Only applies while this parameter holds this value (a filter's mode, say).
    pub when: Option<(&'static str, f32)>,
}

pub const fn add(param: &'static str, d: f32, lo: f32, hi: f32) -> Move {
    Move {
        param,
        step: Step::Add(d),
        lo,
        hi,
        when: None,
    }
}

pub const fn steps(param: &'static str, d: f32, lo: f32, hi: f32) -> Move {
    Move {
        param,
        step: Step::Steps(d),
        lo,
        hi,
        when: None,
    }
}

pub const fn mul(param: &'static str, f: f32, lo: f32, hi: f32) -> Move {
    Move {
        param,
        step: Step::Mul(f),
        lo,
        hi,
        when: None,
    }
}

pub const fn set(param: &'static str, v: f32) -> Move {
    Move {
        param,
        step: Step::Set(v),
        lo: f32::NEG_INFINITY,
        hi: f32::INFINITY,
        when: None,
    }
}

pub const fn set_if(param: &'static str, from: f32, to: f32) -> Move {
    Move {
        param,
        step: Step::SetIf(from, to),
        lo: f32::NEG_INFINITY,
        hi: f32::INFINITY,
        when: None,
    }
}

impl Move {
    pub const fn when(mut self, param: &'static str, value: f32) -> Self {
        self.when = Some((param, value));
        self
    }

    /// The value after this move at `amount`, from `v`, kept inside `info`'s range.
    pub fn apply(&self, info: &ParamInfo, v: f32, amount: f32) -> f32 {
        let (lo, hi) = (self.lo, self.hi);
        let moved = match self.step {
            Step::Add(d) => v + d * amount,
            Step::Steps(d) => {
                // Growing from below the musical range starts at its low end (a silent FM
                // modulator comes in at an audible level).
                let base = if d * amount > 0.0 && lo > 0.0 && v >= 0.0 && v < lo {
                    lo
                } else {
                    v
                };
                (base + d * amount).round()
            }
            Step::Mul(f) => {
                let k = f.powf(amount);
                let base = if k > 1.0 && lo > 0.0 && v >= 0.0 {
                    v.max(lo)
                } else {
                    v
                };
                base * k
            }
            Step::Set(t) => {
                if amount >= 0.5 {
                    t
                } else {
                    v
                }
            }
            Step::SetIf(from, to) => {
                if amount >= 0.5 && (v - from).abs() < 1e-4 {
                    to
                } else {
                    v
                }
            }
        };
        let musical = if moved > v {
            moved.min(hi.max(v))
        } else {
            moved.max(lo.min(v))
        };
        let mut out = musical.clamp(info.min, info.max);
        if matches!(info.unit, Unit::Choice | Unit::Toggle) {
            out = out.round();
        }
        out
    }
}

/// One parameter that an adjective changes.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Change {
    pub param: &'static str,
    pub name: &'static str,
    pub unit: Unit,
    pub from: f32,
    pub to: f32,
}

/// Where a device's moves came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// The device's own table.
    Table,
    /// The device's table for the opposite adjective, negated.
    Opposite,
    /// Read from its parameters' units, names and groups.
    Generic,
}

/// What an adjective does to one device.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Plan {
    pub kind: &'static str,
    pub adjective: Adjective,
    pub amount: f32,
    pub source: Source,
    /// Only the parameters whose value actually changes.
    pub changes: Vec<Change>,
    /// Another step the same way would change nothing: every move is at the end of its range.
    pub exhausted: bool,
}

impl Plan {
    /// Writes the new values into a sparse parameter map.
    pub fn apply_to(&self, params: &mut BTreeMap<String, f32>) {
        for c in &self.changes {
            params.insert(c.param.to_string(), c.to);
        }
    }

    /// The edit, as one `SetParams` (or `None` when nothing changes).
    pub fn command(&self, device: Id) -> Option<Command> {
        if self.changes.is_empty() {
            return None;
        }
        Some(Command::SetParams {
            device,
            params: self
                .changes
                .iter()
                .map(|c| (c.param.to_string(), c.to))
                .collect(),
        })
    }
}

/// The moves of `adjective` on a device of this kind, and where they came from. Empty when
/// the device has nothing that answers to it (a mono synth asked to be wider).
pub fn moves(
    info: &'static DeviceInfo,
    values: &dyn Fn(&str) -> f32,
    adjective: Adjective,
) -> (Vec<Move>, Source, f32) {
    if let Some(m) = tables::moves(info, values, adjective) {
        return (m, Source::Table, 1.0);
    }
    if let Some(op) = adjective.opposite() {
        if let Some(m) = tables::moves(info, values, op) {
            return (m, Source::Opposite, -1.0);
        }
    }
    if tables::has_table(info.kind) {
        return (Vec::new(), Source::Table, 1.0);
    }
    let (m, sign) = generic::moves(info, adjective);
    (m, Source::Generic, sign)
}

/// What `adjective` at `amount` would change on a device of kind `info` whose current
/// parameter values are `params` (the project's sparse map: missing means default).
pub fn plan(
    info: &'static DeviceInfo,
    params: &BTreeMap<String, f32>,
    adjective: Adjective,
    amount: f32,
) -> Plan {
    let mut p = plan_once(info, params, adjective, amount);
    if !p.changes.is_empty() {
        let mut after = params.clone();
        p.apply_to(&mut after);
        p.exhausted = plan_once(info, &after, adjective, amount)
            .changes
            .is_empty();
    }
    p
}

/// Several adjectives in a row ("brighter and wider"), each from where the one before left
/// the device: the plans in order, and every parameter that moved from its first to its last
/// value (one `SetParams` worth).
pub fn plan_many(
    info: &'static DeviceInfo,
    params: &BTreeMap<String, f32>,
    steps: &[(Adjective, f32)],
) -> (Vec<Plan>, Vec<Change>) {
    let mut cur = params.clone();
    let mut plans = Vec::new();
    let mut merged: BTreeMap<&'static str, Change> = BTreeMap::new();
    for &(adjective, amount) in steps {
        let p = plan(info, &cur, adjective, amount);
        for c in &p.changes {
            merged
                .entry(c.param)
                .and_modify(|m| m.to = c.to)
                .or_insert_with(|| c.clone());
        }
        p.apply_to(&mut cur);
        plans.push(p);
    }
    let changes = merged
        .into_values()
        .filter(|c| (c.to - c.from).abs() > 1e-6)
        .collect();
    (plans, changes)
}

fn plan_once(
    info: &'static DeviceInfo,
    params: &BTreeMap<String, f32>,
    adjective: Adjective,
    amount: f32,
) -> Plan {
    let value = |id: &str| -> f32 {
        params
            .get(id)
            .copied()
            .or_else(|| studio_device::default_of(info, id))
            .unwrap_or(0.0)
    };
    let (moves, source, sign) = moves(info, &value, adjective);
    let amount_eff = amount * sign;
    let mut current: BTreeMap<&'static str, f32> = BTreeMap::new();
    for m in &moves {
        let Some(pi) = info.params.iter().find(|p| p.id == m.param) else {
            continue;
        };
        if let Some((w, wv)) = m.when {
            if (value(w) - wv).abs() > 1e-4 {
                continue;
            }
        }
        let v = current.get(pi.id).copied().unwrap_or_else(|| value(pi.id));
        current.insert(pi.id, m.apply(pi, v, amount_eff));
    }
    let changes = current
        .into_iter()
        .filter_map(|(id, to)| {
            let pi = info.params.iter().find(|p| p.id == id)?;
            let from = value(id);
            ((to - from).abs() > 1e-6).then_some(Change {
                param: pi.id,
                name: pi.name,
                unit: pi.unit,
                from,
                to,
            })
        })
        .collect();
    Plan {
        kind: info.kind,
        adjective,
        amount,
        source,
        changes,
        exhausted: false,
    }
}

/// How many more whole steps of `adjective` would still change something, from `params`, up
/// to `max`: 0 means it is at the end of its range (or the device has nothing for it).
pub fn steps_left(
    info: &'static DeviceInfo,
    params: &BTreeMap<String, f32>,
    adjective: Adjective,
    max: u32,
) -> u32 {
    steps_toward(info, params, adjective, 1.0, max)
}

/// Where a device sits along an adjective's axis, 0 (as little as its mapping goes, e.g. as
/// dark as "brighter" can undo) to 1 (as much): the steps back over all the steps there are.
/// `None` when the device has nothing for it.
pub fn position(
    info: &'static DeviceInfo,
    params: &BTreeMap<String, f32>,
    adjective: Adjective,
) -> Option<f32> {
    let up = steps_toward(info, params, adjective, 1.0, 12);
    let down = steps_toward(info, params, adjective, -1.0, 12);
    (up + down > 0).then(|| down as f32 / (up + down) as f32)
}

/// Moves a device along an adjective's axis to `target` (0..1, as [`position`] measures it),
/// in steps of at most one, as close as its steps allow: the changes from `params` to there.
/// Empty when the device has nothing for the adjective or is already there.
pub fn plan_to(
    info: &'static DeviceInfo,
    params: &BTreeMap<String, f32>,
    adjective: Adjective,
    target: f32,
) -> Vec<Change> {
    let target = target.clamp(0.0, 1.0);
    let mut cur = params.clone();
    let mut merged: BTreeMap<&'static str, Change> = BTreeMap::new();
    for _ in 0..32 {
        let up = steps_toward(info, &cur, adjective, 1.0, 12);
        let down = steps_toward(info, &cur, adjective, -1.0, 12);
        let total = up + down;
        if total == 0 {
            break;
        }
        let pos = down as f32 / total as f32;
        let need = (target - pos) * total as f32;
        if need.abs() < 0.5 {
            break;
        }
        let p = plan_once(info, &cur, adjective, need.clamp(-1.0, 1.0));
        if p.changes.is_empty() {
            break;
        }
        for c in &p.changes {
            merged
                .entry(c.param)
                .and_modify(|m| m.to = c.to)
                .or_insert_with(|| c.clone());
        }
        p.apply_to(&mut cur);
    }
    merged
        .into_values()
        .filter(|c| (c.to - c.from).abs() > 1e-6)
        .collect()
}

/// Words for where a device sits: for each adjective with a position, "bright" near the top
/// of brighter's axis, "dark" near the bottom; nothing in the middle. With the positions.
pub fn describe(
    info: &'static DeviceInfo,
    params: &BTreeMap<String, f32>,
) -> Vec<(&'static str, f32)> {
    let mut out = Vec::new();
    for (adj, high, low) in [
        (Adjective::Brighter, "bright", "dark"),
        (Adjective::Warmer, "warm", "thin"),
        (Adjective::Punchier, "punchy", "soft"),
        (Adjective::Wider, "wide", "narrow"),
        (Adjective::MoreSpace, "spacious", "dry"),
        (Adjective::Dirtier, "dirty", "clean"),
    ] {
        let Some(p) = position(info, params, adj) else {
            continue;
        };
        if p >= 0.7 {
            out.push((high, p));
        } else if p <= 0.3 {
            out.push((low, p));
        }
    }
    out
}

fn steps_toward(
    info: &'static DeviceInfo,
    params: &BTreeMap<String, f32>,
    adjective: Adjective,
    amount: f32,
    max: u32,
) -> u32 {
    let mut cur = params.clone();
    for n in 0..max {
        let p = plan_once(info, &cur, adjective, amount);
        if p.changes.is_empty() {
            return n;
        }
        p.apply_to(&mut cur);
    }
    max
}

/// The adjectives that change something on a device of this kind at its defaults, for a UI
/// that only shows the macros that do something.
pub fn supported(info: &'static DeviceInfo) -> Vec<Adjective> {
    let empty = BTreeMap::new();
    Adjective::ALL
        .into_iter()
        .filter(|&a| {
            !plan(info, &empty, a, 1.0).changes.is_empty()
                || !plan(info, &empty, a, 2.0).changes.is_empty()
        })
        .collect()
}

/// Which built-in device to add when a track has nothing that answers to an adjective.
pub fn suggestion(adjective: Adjective) -> Option<&'static str> {
    match adjective {
        Adjective::MoreSpace => Some("fx.plate"),
        Adjective::Wider => Some("fx.ensemble"),
        Adjective::Dirtier => Some("fx.drive"),
        Adjective::Warmer => Some("fx.tape"),
        Adjective::Punchier => Some("fx.transient"),
        Adjective::Brighter | Adjective::Darker | Adjective::Softer => Some("fx.eq"),
    }
}
