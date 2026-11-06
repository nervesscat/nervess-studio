//! Semantic sound controls: "brighter", "warmer", "more space"... on a device or a whole track,
//! as one undoable step of `SetParams`, through the per-device tables of `studio-semantic`.

use crate::notation::f32_num;
use crate::plan::{reply, Plan};
use crate::resolve;
use crate::{args, catalog, Ctx, Tool};
use serde_json::{json, Value};
use studio_core::{Command, Device, Id, Project};
use studio_semantic::{Adjective, Source};

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "apply_adjective",
            description: "Change a sound by a word, in one undoable step: brighter, darker, warmer, punchier, wider, more_space, dirtier or softer (synonyms like \"airy\", \"fatter\", \"roomier\", \"gritty\", \"gentler\" work). On a `device` it moves that device's parameters along its own musical mapping (a synth's filter and envelopes, a reverb's mix and decay, an EQ's bands); on a `track` (or \"master\") it moves every enabled device on it (`children: true` on a group also reaches the tracks inside), and more space also turns up its sends to reverb and delay returns (2 dB a step, reported in `sends`). `amount` scales the step: 1 (default) is one clear, tasteful step, 0.5 a nudge, 2 a big move, negative the other way; values never leave a musical range. Several at once in a phrase, with degrees: \"a bit warmer and much wider\", \"less dirty\". `to` (0..1) moves to a position along one word's axis instead of by a step (0.8 for quite bright). `dry_run: true` only reports. `listen: true` also renders the track alone before and after (from its first clip, `seconds` long, default 4) and reports the measured change: level, brightness (high-frequency share), stereo width, tail and each band in dB; it works with `dry_run` too, so you can hear a word before using it. Returns each changed parameter with its old and new value, `at_limit` when another step would change nothing, and what to add when nothing on the track answers to the word.",
            input_schema: || json!({ "type": "object", "properties": {
                "track": { "type": ["integer", "string"], "description": "Track id or name, or \"master\": every enabled device on it" },
                "children": { "type": "boolean", "description": "With a group `track`: also every track inside the group" },
                "device": { "type": ["integer", "string"], "description": "Device id, or a path: \"Bass\" (its instrument), \"Bass/Reverb\", \"master/Limiter\"" },
                "adjective": { "type": "string", "description": "brighter, darker, warmer, punchier, wider, more_space, dirtier or softer; or a phrase: \"a bit brighter and much wider\", \"less wide\", \"drier\", \"narrower\", \"cleaner\", \"thinner\"" },
                "amount": { "type": "number", "minimum": -3, "maximum": 3, "description": "Step size, default 1" },
                "dry_run": { "type": "boolean" },
                "to": { "type": "number", "minimum": 0, "maximum": 1, "description": "Instead of a step: move to this position along the word's axis, 0 (as little as it goes) to 1 (as much); list_adjectives and describe_sound report where it is now" },
                "listen": { "type": "boolean", "description": "Render the track alone before and after (from its first clip) and report what changed audibly" },
                "seconds": { "type": "number", "minimum": 1, "maximum": 16, "description": "How long to listen, default 4" },
            }, "required": ["adjective"] }),
            call: apply_adjective,
        },
        Tool {
            name: "list_adjectives",
            description: "The words apply_adjective understands, each with what it does. With a `device` (id or path) or a device `kind`, also which parameters each one would move on it, from where they are now, and `steps_left`: how many more whole steps would still change something (0 at the end of its range; counted up to 8), and `position`: where the device sits along that word's axis, 0 (as little as it goes) to 1 (as much).",
            input_schema: || json!({ "type": "object", "properties": {
                "device": { "type": ["integer", "string"] },
                "kind": { "type": "string" },
            } }),
            call: list_adjectives,
        },
        Tool {
            name: "describe_sound",
            description: "Where each enabled device of a track (or one `device`) sits along the macro words, as words: \"bright\" or \"dark\", \"warm\" or \"thin\", \"punchy\" or \"soft\", \"wide\" or \"narrow\", \"spacious\" or \"dry\", \"dirty\" or \"clean\" (only the ends it is near), with each position 0..1. A quick read of a sound before changing it with apply_adjective.",
            input_schema: || json!({ "type": "object", "properties": {
                "track": { "type": ["integer", "string"], "description": "Track id or name, or \"master\"" },
                "device": { "type": ["integer", "string"], "description": "Device id or path" },
            } }),
            call: describe_sound,
        },
        Tool {
            name: "macro_taste",
            description: "How the human uses the sound macros, from the action log: per adjective, how often they applied it, how often they kept it (did not undo it next), their usual amount, and the device kinds they used it on. Optional `kind` narrows to one device kind. Use it to pick the words and amounts they like.",
            input_schema: || json!({ "type": "object", "properties": {
                "kind": { "type": "string", "description": "Only macros applied to this device kind" },
            } }),
            call: macro_taste,
        },
    ]
}

fn unknown(w: &str) -> String {
    let ids: Vec<_> = Adjective::ALL.iter().map(|a| a.id()).collect();
    format!(
        "unknown adjective {w:?}; one of {} (with \"a bit\", \"much\", \"less\", joined by \"and\")",
        ids.join(", ")
    )
}

/// The adjectives of a phrase ("a bit brighter and much wider"), each with its amount.
fn phrase_arg(a: &Value) -> Result<Vec<(Adjective, f32)>, String> {
    let w = args::str(a, "adjective")?;
    Adjective::parse_phrase(w).ok_or_else(|| unknown(w))
}

/// The devices an adjective acts on: the one named, or every enabled one on a track / master.
fn targets(p: &Project, a: &Value) -> Result<(Vec<Id>, Option<String>), String> {
    match (args::has(a, "device"), args::has(a, "track")) {
        (true, true) => Err("give `device` or `track`, not both".into()),
        (true, false) => Ok((vec![resolve::device_arg(p, a, "device")?], None)),
        (false, true) => {
            let v = &a["track"];
            let master = v.as_str().is_some_and(|s| {
                s.trim().eq_ignore_ascii_case("master")
                    && !p
                        .tracks
                        .iter()
                        .any(|t| t.name.eq_ignore_ascii_case("master"))
            });
            let (chain, name): (Vec<&Device>, String) = if master {
                (p.master.effects.iter().collect(), "master".into())
            } else {
                let t = p.track(resolve::track(p, v)?).unwrap();
                let mut chain: Vec<&Device> =
                    t.instrument.iter().chain(t.bus.effects.iter()).collect();
                if args::bool_or(a, "children", false)? {
                    // A group: also every track inside it, nested groups included.
                    let inside = |mut g: Option<Id>| {
                        while let Some(id) = g {
                            if id == t.id {
                                return true;
                            }
                            g = p.track(id).and_then(|x| x.group);
                        }
                        false
                    };
                    for c in p.tracks.iter().filter(|c| c.id != t.id && inside(c.group)) {
                        chain.extend(c.instrument.iter().chain(c.bus.effects.iter()));
                    }
                }
                (chain, t.name.clone())
            };
            let ids = chain
                .into_iter()
                .filter(|d| !d.bypass)
                .map(|d| d.id)
                .collect();
            Ok((ids, Some(name)))
        }
        (false, false) => {
            Err("missing `device` (id or path) or `track` (id, name or \"master\")".into())
        }
    }
}

fn source_name(s: Source) -> &'static str {
    match s {
        Source::Table => "table",
        Source::Opposite => "table (opposite)",
        Source::Generic => "generic",
    }
}

fn changes_json(changes: &[studio_semantic::Change]) -> Value {
    changes
        .iter()
        .map(|c| {
            json!({
                "param": c.param,
                "name": c.name,
                "unit": c.unit,
                "from": f32_num(c.from),
                "to": f32_num(c.to),
            })
        })
        .collect()
}

fn apply_adjective(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let phrase = phrase_arg(a)?;
    let amount = args::in_range("amount", args::f64_or(a, "amount", 1.0)?, -3.0, 3.0)? as f32;
    let steps: Vec<(Adjective, f32)> = phrase
        .iter()
        .map(|&(adj, k)| (adj, (k * amount).clamp(-3.0, 3.0)))
        .collect();
    let adjective = steps[0].0;
    let to = match args::opt_f64(a, "to")? {
        None => None,
        Some(t) => {
            if steps.len() > 1 {
                return Err("`to` takes one adjective, not a phrase of several".into());
            }
            // "to" means along the word's own axis; a word for the other way flips it.
            let t = args::in_range("to", t, 0.0, 1.0)? as f32;
            Some(if steps[0].1 < 0.0 { 1.0 - t } else { t })
        }
    };
    let dry_run = args::bool_or(a, "dry_run", false)?;
    let p = ctx.session.project();
    let (ids, track) = targets(p, a)?;
    let mut plan = Plan::new(ctx);
    let mut changed = Vec::new();
    let mut untouched = Vec::new();
    for id in ids {
        let d = p.device(id).unwrap();
        let Some(info) = catalog::info(&d.kind) else {
            untouched.push(json!({ "device": id, "name": d.name, "kind": d.kind, "why": "unknown device kind" }));
            continue;
        };
        let (plans, changes) = match to {
            // To a position: one word, as many steps as it takes.
            Some(t) => (
                vec![studio_semantic::plan(info, &d.params, adjective, 1.0)],
                studio_semantic::plan_to(info, &d.params, adjective, t),
            ),
            None => studio_semantic::plan_many(info, &d.params, &steps),
        };
        if changes.is_empty() {
            untouched.push(json!({ "device": id, "name": d.name, "kind": d.kind }));
            continue;
        }
        // Pushed even on a dry run: the scratch project is what `listen` renders after.
        plan.push(Command::SetParams {
            device: id,
            params: changes
                .iter()
                .map(|c| (c.param.to_string(), c.to))
                .collect(),
        })?;
        let mut entry = json!({
            "device": id,
            "name": d.name,
            "kind": d.kind,
            "mapping": source_name(plans[0].source),
            "changes": changes_json(&changes),
        });
        let at_limit: Vec<_> = plans
            .iter()
            .filter(|p| p.exhausted && to.is_none())
            .map(|p| p.adjective.id())
            .collect();
        if !at_limit.is_empty() {
            entry["at_limit"] = json!(at_limit);
        }
        changed.push(entry);
    }
    // More space on a track also turns up its sends to reverb and delay returns.
    let mut sends_moved = Vec::new();
    let space: f32 = if to.is_none() {
        steps
            .iter()
            .filter(|(adj, _)| *adj == Adjective::MoreSpace)
            .map(|(_, k)| *k)
            .sum()
    } else {
        0.0
    };
    if space != 0.0 && args::has(a, "track") {
        if let Some(t) = ids_for_listen(p, a)?.and_then(|id| p.track(id)) {
            for send in &t.sends {
                let Some(ret) = p.track(send.target) else {
                    continue;
                };
                if !ret
                    .bus
                    .effects
                    .iter()
                    .any(|d| !d.bypass && is_space_device(&d.kind))
                {
                    continue;
                }
                let from = send.level_db;
                let moved = from + 2.0 * space;
                // Musical range: -40..0 dB, never pulling a send already outside it back in.
                let to_db = if moved > from {
                    moved.min(0f32.max(from))
                } else {
                    moved.max((-40f32).min(from))
                };
                if (to_db - from).abs() < 1e-3 {
                    continue;
                }
                plan.push(Command::SetSend {
                    track: t.id,
                    target: send.target,
                    level_db: to_db,
                    pre_fader: send.pre_fader,
                })?;
                sends_moved.push(json!({
                    "to": ret.name,
                    "from_db": f32_num(from),
                    "to_db": f32_num(to_db),
                }));
            }
        }
    }
    let heard = if args::bool_or(a, "listen", false)? {
        let seconds = args::in_range("seconds", args::f64_or(a, "seconds", 4.0)?, 1.0, 16.0)?;
        listen(p, plan.project(), &ids_for_listen(p, a)?, seconds)
    } else {
        None
    };
    if !dry_run && !plan.is_empty() {
        plan.commit(ctx)?;
        let actor = ctx.actor.clone();
        let kinds: Vec<&Value> = changed.iter().map(|c| &c["kind"]).collect();
        let detail = json!({
            "adjective": adjective.id(),
            "phrase": args::str(a, "adjective")?,
            "amount": f32_num(steps[0].1),
            "kinds": kinds,
        });
        ctx.session
            .note_event(&actor, studio_core::Source::Mcp, "macro", detail);
    }
    let mut out = if steps.len() == 1 {
        json!({ "adjective": adjective.id(), "amount": f32_num(steps[0].1) })
    } else {
        json!({ "adjectives": steps
            .iter()
            .map(|&(a, k)| json!({ "adjective": a.id(), "amount": f32_num(k) }))
            .collect::<Vec<_>>() })
    };
    out["changed"] = json!(changed);
    if dry_run {
        out["dry_run"] = json!(true);
    }
    if !untouched.is_empty() {
        out["unchanged"] = json!(untouched);
    }
    if let Some(h) = heard {
        out["heard"] = h;
    }
    if !sends_moved.is_empty() {
        out["sends"] = json!(sends_moved);
    }
    if changed.is_empty() && sends_moved.is_empty() {
        let at = track.unwrap_or_else(|| "the track".into());
        out["hint"] = json!(match studio_semantic::suggestion(adjective) {
            Some(kind) => format!(
                "nothing here answers to {:?} (or it is already at the end of its range); add an effect that does, e.g. add_effect {{\"track\": {at:?}, \"effect\": {kind:?}}}, then apply it again",
                adjective.id()
            ),
            None => format!("nothing here answers to {:?}", adjective.id()),
        });
    }
    Ok(if dry_run { out } else { reply(ctx, out) })
}

fn list_adjectives(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let empty = Default::default();
    let (info, params) = if args::has(a, "device") {
        let id = resolve::device_arg(p, a, "device")?;
        let d = p.device(id).unwrap();
        let info = catalog::info(&d.kind)
            .ok_or_else(|| format!("device {id} has an unknown kind {}", d.kind))?;
        (Some(info), &d.params)
    } else if let Some(kind) = args::opt_str(a, "kind")? {
        let info = catalog::info(kind).ok_or_else(|| format!("unknown device kind {kind:?}"))?;
        (Some(info), &empty)
    } else {
        (None, &empty)
    };
    let list: Vec<Value> = Adjective::ALL
        .iter()
        .map(|&adj| {
            let mut v = json!({
                "adjective": adj.id(),
                "label": adj.label(),
                "description": adj.description(),
            });
            if let Some(info) = info {
                let pl = studio_semantic::plan(info, params, adj, 1.0);
                v["mapping"] = json!(source_name(pl.source));
                v["changes"] = changes_json(&pl.changes);
                v["steps_left"] = json!(studio_semantic::steps_left(info, params, adj, 8));
                if let Some(pos) = studio_semantic::position(info, params, adj) {
                    v["position"] = json!((pos * 100.0).round() / 100.0);
                }
            }
            v
        })
        .collect();
    Ok(json!(list))
}

/// A reverb or delay: what "more space" on a send's return means.
fn is_space_device(kind: &str) -> bool {
    catalog::info(kind).is_some_and(|i| {
        let c = i.category.to_ascii_lowercase();
        c.contains("reverb") || c.contains("delay")
    })
}

/// The track to listen to: the one named, or the one holding the device (`None`: the master).
fn ids_for_listen(p: &Project, a: &Value) -> Result<Option<Id>, String> {
    if args::has(a, "device") {
        let id = resolve::device_arg(p, a, "device")?;
        return Ok(resolve::locate(p, id).and_then(|l| l.track.map(|t| t.id)));
    }
    let v = &a["track"];
    if v.as_str()
        .is_some_and(|s| s.trim().eq_ignore_ascii_case("master"))
        && !p
            .tracks
            .iter()
            .any(|t| t.name.eq_ignore_ascii_case("master"))
    {
        return Ok(None);
    }
    resolve::track(p, v).map(Some)
}

/// `p` with only `track` (and the groups it sits in) audible; the whole mix for the master.
fn alone(p: &Project, track: Option<Id>) -> Project {
    let Some(track) = track else {
        return p.clone();
    };
    let mut keep = vec![track];
    let mut at = p.track(track).and_then(|t| t.group);
    while let Some(g) = at {
        if keep.contains(&g) {
            break;
        }
        keep.push(g);
        at = p.track(g).and_then(|t| t.group);
    }
    let mut p = p.clone();
    for t in &mut p.tracks {
        t.solo = false;
        t.mute = !keep.contains(&t.id);
    }
    p
}

/// High-frequency share in dB: energy of the first difference over energy.
fn brightness_db(a: &studio_engine::Stereo) -> f64 {
    let (mut e, mut d) = (0f64, 0f64);
    for ch in [&a.left, &a.right] {
        for w in ch.windows(2) {
            e += (w[1] as f64).powi(2);
            d += ((w[1] - w[0]) as f64).powi(2);
        }
    }
    if e < 1e-12 {
        f64::NEG_INFINITY
    } else {
        10.0 * (d / e).log10()
    }
}

/// Side over mid energy in dB (higher is wider).
fn width_db(a: &studio_engine::Stereo) -> f64 {
    let (mut m, mut s) = (0f64, 0f64);
    for (&l, &r) in a.left.iter().zip(&a.right) {
        m += ((l + r) as f64).powi(2);
        s += ((l - r) as f64).powi(2);
    }
    if m < 1e-12 {
        f64::NEG_INFINITY
    } else {
        10.0 * (s.max(1e-12) / m).log10()
    }
}

/// Renders before and after and says what changed.
fn listen(before: &Project, after: &Project, track: &Option<Id>, seconds: f64) -> Option<Value> {
    use studio_engine::analysis::{analyze, spectrum_bands, to_db};
    let sr = super::render::SAMPLE_RATE;
    let from = track
        .and_then(|t| {
            before
                .clips
                .iter()
                .filter(|c| c.track == t)
                .map(|c| c.start)
                .min_by(|a, b| a.total_cmp(b))
        })
        .unwrap_or(0.0);
    let b = studio_engine::render(&alone(before, *track), sr, from, Some(seconds));
    let a = studio_engine::render(&alone(after, *track), sr, from, Some(seconds));
    let (ab, aa) = (analyze(&b), analyze(&a));
    if ab.rms_db < -90.0 && aa.rms_db < -90.0 {
        return Some(
            json!({ "silent": true, "note": "the track is silent here: add notes or clips to hear it" }),
        );
    }
    let r = |x: f64| (x * 10.0).round() / 10.0;
    let tail = |s: &studio_engine::Stereo| {
        let n = s.left.len();
        let from = n * 3 / 4;
        let e: f32 = s.left[from..]
            .iter()
            .chain(&s.right[from..])
            .map(|v| v * v)
            .sum();
        to_db((e / ((n - from).max(1) * 2) as f32).sqrt()) as f64
    };
    let bands: Vec<Value> = spectrum_bands(&b)
        .iter()
        .zip(spectrum_bands(&a).iter())
        .map(|(x, y)| json!({ "band": x.name, "change_db": r((y.rms_db - x.rms_db) as f64) }))
        .collect();
    let finite = |x: f64| {
        if x.is_finite() {
            json!(r(x))
        } else {
            Value::Null
        }
    };
    Some(json!({
        "from_beats": from,
        "seconds": seconds,
        "level_change_db": r((aa.rms_db - ab.rms_db) as f64),
        "brightness_change_db": finite(brightness_db(&a) - brightness_db(&b)),
        "width_change_db": finite(width_db(&a) - width_db(&b)),
        "tail_change_db": finite(tail(&a) - tail(&b)),
        "bands": bands,
    }))
}

fn describe_sound(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let (ids, _) = targets(p, a)?;
    let list: Vec<Value> = ids
        .into_iter()
        .filter_map(|id| {
            let d = p.device(id)?;
            let info = catalog::info(&d.kind)?;
            let words: Vec<Value> = studio_semantic::describe(info, &d.params)
                .into_iter()
                .map(|(w, pos)| json!({ "word": w, "position": (pos * 100.0).round() / 100.0 }))
                .collect();
            Some(json!({ "device": id, "name": d.name, "kind": d.kind, "words": words }))
        })
        .collect();
    Ok(json!({ "devices": list }))
}

/// The sound words of a track's enabled devices ("bright", "dry"...), each once, in chain
/// order, for describe_project.
pub(crate) fn track_words(t: &studio_core::Track) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    for d in t.instrument.iter().chain(t.bus.effects.iter()) {
        if d.bypass {
            continue;
        }
        let Some(info) = catalog::info(&d.kind) else {
            continue;
        };
        for (w, _) in studio_semantic::describe(info, &d.params) {
            if !out.contains(&w) {
                out.push(w);
            }
        }
    }
    out
}

#[derive(Default)]
struct MacroUse {
    applied: u32,
    undone: u32,
    amounts: Vec<f64>,
    kinds: std::collections::BTreeMap<String, u32>,
}

fn macro_taste(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    use studio_core::{Action, ActorKind};
    let only = args::opt_str(a, "kind")?;
    let entries = crate::tools::taste::log_entries(ctx);
    let mut by: std::collections::BTreeMap<&'static str, MacroUse> = Default::default();
    for (i, e) in entries.iter().enumerate() {
        if e.actor.kind != ActorKind::Human {
            continue;
        }
        let Action::Event { what, detail } = &e.action else {
            continue;
        };
        if what != "macro" {
            continue;
        }
        let Some(adj) = detail["adjective"].as_str().and_then(Adjective::parse) else {
            continue;
        };
        let kind = detail["kind"].as_str().map(str::to_string);
        if only.is_some_and(|k| kind.as_deref() != Some(k)) {
            continue;
        }
        let u = by.entry(adj.id()).or_default();
        u.applied += 1;
        u.amounts.push(detail["amount"].as_f64().unwrap_or(1.0));
        if let Some(k) = kind {
            *u.kinds.entry(k).or_default() += 1;
        }
        // Undone when the human's next action is an undo.
        let next = entries[i + 1..]
            .iter()
            .find(|n| n.actor.kind == ActorKind::Human);
        if next.is_some_and(|n| matches!(n.action, Action::Undo)) {
            u.undone += 1;
        }
    }
    let list: Vec<Value> = by
        .into_iter()
        .map(|(adj, mut u)| {
            u.amounts.sort_by(|x, y| x.total_cmp(y));
            let median = u.amounts.get(u.amounts.len() / 2).copied().unwrap_or(1.0);
            let mut kinds: Vec<_> = u.kinds.into_iter().collect();
            kinds.sort_by_key(|k| std::cmp::Reverse(k.1));
            json!({
                "adjective": adj,
                "applied": u.applied,
                "kept": u.applied - u.undone,
                "undone": u.undone,
                "usual_amount": median,
                "kinds": kinds.into_iter().take(5).map(|(k, n)| json!({ "kind": k, "times": n })).collect::<Vec<_>>(),
            })
        })
        .collect();
    Ok(json!({ "macros": list }))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    fn param(s: &Studio, track: &str, id: &str) -> f32 {
        let t = s.project().tracks.iter().find(|t| t.name == track).unwrap();
        let d = t.instrument.as_ref().unwrap();
        d.params.get(id).copied().unwrap_or_else(|| {
            studio_device::default_of(crate::catalog::info(&d.kind).unwrap(), id).unwrap()
        })
    }

    #[test]
    fn brighter_on_a_track_moves_its_devices_in_one_undo_step() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Bass", "instrument": "synth.basic" }),
        );
        s.ok(
            "add_effect",
            json!({ "track": "Bass", "effect": "fx.delay" }),
        );
        let before = param(&s, "Bass", "cutoff");
        let rev = s.project().clone();
        let v = s.ok(
            "apply_adjective",
            json!({ "track": "Bass", "adjective": "brighter" }),
        );
        let changed = v["changed"].as_array().unwrap();
        assert_eq!(changed.len(), 2, "{v}");
        assert_eq!(changed[0]["mapping"], "table");
        let cut = changed[0]["changes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["param"] == "cutoff")
            .unwrap();
        assert_eq!(cut["from"], json!(2000.0));
        assert!(param(&s, "Bass", "cutoff") > before * 1.4);
        // One undo puts both devices back.
        s.ok("undo", json!({}));
        assert_eq!(s.project().tracks, rev.tracks);
    }

    #[test]
    fn device_amount_dry_run_and_synonyms() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Pad", "instrument": "synth.poly" }),
        );
        let fx = s.ok(
            "add_effect",
            json!({ "track": "Pad", "effect": "fx.plate" }),
        );
        let id = fx["device"].clone();
        let dry = s.ok(
            "apply_adjective",
            json!({ "device": "Pad/fx.plate", "adjective": "roomier", "dry_run": true }),
        );
        assert_eq!(dry["adjective"], "more_space");
        assert_eq!(dry["dry_run"], true);
        let d = s.project().device(id.as_u64().unwrap()).unwrap().clone();
        assert!(d.params.is_empty(), "a dry run changes nothing");
        let v = s.ok(
            "apply_adjective",
            json!({ "device": id, "adjective": "more space", "amount": 2 }),
        );
        let mix = v["changed"][0]["changes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["param"] == "mix")
            .unwrap()
            .clone();
        assert_eq!(mix["to"], json!(0.41));
        assert!(s
            .call(
                "apply_adjective",
                json!({ "device": id, "adjective": "purple" })
            )
            .unwrap_err()
            .contains("brighter"));
        assert!(s
            .call(
                "apply_adjective",
                json!({ "device": id, "adjective": "wider", "amount": 9 })
            )
            .is_err());
    }

    #[test]
    fn a_phrase_moves_several_adjectives_in_one_step() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Pad", "instrument": "synth.poly" }),
        );
        let before = s.project().clone();
        let v = s.ok(
            "apply_adjective",
            json!({ "track": "Pad", "adjective": "a bit darker and much wider" }),
        );
        assert_eq!(v["adjectives"][0]["adjective"], "darker");
        assert_eq!(v["adjectives"][0]["amount"], json!(0.5));
        assert_eq!(v["adjectives"][1]["amount"], json!(2.0));
        let params: Vec<_> = v["changed"][0]["changes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["param"].as_str().unwrap().to_string())
            .collect();
        assert!(params.contains(&"cutoff".to_string()) && params.contains(&"unison".to_string()));
        s.ok("undo", json!({}));
        assert_eq!(s.project().tracks, before.tracks);
        // Pushed to the end of its range, it says so.
        s.ok(
            "apply_adjective",
            json!({ "track": "Pad", "adjective": "wider", "amount": 3 }),
        );
        let v = s.ok(
            "apply_adjective",
            json!({ "track": "Pad", "adjective": "wider", "amount": 3 }),
        );
        assert_eq!(v["changed"][0]["at_limit"], json!(["wider"]), "{v}");
    }

    #[test]
    fn macro_taste_counts_what_the_human_keeps() {
        use studio_core::{Actor, Session, Source};
        let dir =
            std::env::temp_dir().join(format!("studio-mcp-macro-taste-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let log = studio_log::ActionLog::open(dir.join("actions.jsonl")).unwrap();
        let mut session = Session::new(studio_core::Project::default()).with_sink(Box::new(log));
        let h = Actor::human();
        let ev = |adj: &str, amount: f64| json!({ "device": 1, "kind": "synth.poly", "adjective": adj, "amount": amount });
        session.note_event(&h, Source::Ui, "macro", ev("warmer", 0.5));
        session.note_event(&h, Source::Ui, "macro", ev("warmer", 0.5));
        session
            .execute(
                &h,
                Source::Ui,
                studio_core::Command::SetTempo { bpm: 100.0 },
            )
            .unwrap();
        session.note_event(&h, Source::Ui, "macro", ev("brighter", 1.0));
        assert!(session.undo(&h, Source::Ui));
        session.note_event(&Actor::agent("x"), Source::Mcp, "macro", ev("dirtier", 1.0));
        let mut ctx = crate::Ctx::new(&mut session, Actor::agent("test"), dir.clone());
        let v = super::macro_taste(&mut ctx, &json!({})).unwrap();
        let m = v["macros"].as_array().unwrap();
        assert_eq!(m.len(), 2, "agents' macros are not the human's taste: {v}");
        let warm = m.iter().find(|x| x["adjective"] == "warmer").unwrap();
        assert_eq!(warm["applied"], 2);
        assert_eq!(warm["kept"], 2);
        assert_eq!(warm["usual_amount"], json!(0.5));
        assert_eq!(warm["kinds"][0]["kind"], "synth.poly");
        let bright = m.iter().find(|x| x["adjective"] == "brighter").unwrap();
        assert_eq!(bright["undone"], 1);
        let none = super::macro_taste(&mut ctx, &json!({ "kind": "fx.delay" })).unwrap();
        assert!(none["macros"].as_array().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn listen_reports_what_changed_audibly() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Lead", "instrument": "synth.basic" }),
        );
        s.ok(
            "add_clip",
            json!({ "track": "Lead", "start": 0, "length": 4, "notes": "A3:2 C4:2" }),
        );
        let v = s.ok(
            "apply_adjective",
            json!({ "track": "Lead", "adjective": "much brighter", "dry_run": true, "listen": true, "seconds": 2 }),
        );
        let heard = &v["heard"];
        assert!(heard["brightness_change_db"].as_f64().unwrap() > 1.0, "{v}");
        let d = s.ok(
            "apply_adjective",
            json!({ "track": "Lead", "adjective": "darker", "listen": true, "seconds": 2 }),
        );
        assert!(
            d["heard"]["brightness_change_db"].as_f64().unwrap() < -0.5,
            "{d}"
        );
        // Nothing playing: it says so.
        s.ok(
            "create_track",
            json!({ "name": "Empty", "instrument": "synth.basic" }),
        );
        let e = s.ok(
            "apply_adjective",
            json!({ "track": "Empty", "adjective": "brighter", "dry_run": true, "listen": true, "seconds": 1 }),
        );
        assert_eq!(e["heard"]["silent"], true, "{e}");
    }

    #[test]
    fn describe_sound_reads_a_track_in_words() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Pad", "instrument": "synth.poly" }),
        );
        s.ok(
            "add_effect",
            json!({ "track": "Pad", "effect": "fx.plate" }),
        );
        for _ in 0..3 {
            s.ok(
                "apply_adjective",
                json!({ "track": "Pad", "adjective": "much more space" }),
            );
        }
        let v = s.ok("describe_sound", json!({ "track": "Pad" }));
        let plate = &v["devices"][1];
        assert_eq!(plate["kind"], "fx.plate");
        assert!(plate["words"].to_string().contains("spacious"), "{v}");
    }

    #[test]
    fn to_moves_to_a_position() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Pad", "instrument": "synth.poly" }),
        );
        s.ok("add_effect", json!({ "track": "Pad", "effect": "fx.hall" }));
        s.ok(
            "apply_adjective",
            json!({ "device": "Pad/fx.hall", "adjective": "more space", "to": 0.9 }),
        );
        let l = s.ok("list_adjectives", json!({ "device": "Pad/fx.hall" }));
        let pos = l
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["adjective"] == "more_space")
            .unwrap()["position"]
            .as_f64()
            .unwrap();
        assert!(pos >= 0.75, "{pos}");
        assert!(s
            .call(
                "apply_adjective",
                json!({ "track": "Pad", "adjective": "warmer and wider", "to": 0.5 })
            )
            .unwrap_err()
            .contains("one adjective"));
    }

    #[test]
    fn children_reaches_the_tracks_inside_a_group() {
        use studio_core::{Actor, Command, Source, TrackKind};
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Kick", "instrument": "synth.drums" }),
        );
        let g = s
            .session
            .execute(
                &Actor::human(),
                Source::Ui,
                Command::AddTrack {
                    name: "Drums".into(),
                    kind: TrackKind::Group,
                    color: None,
                    index: None,
                },
            )
            .unwrap()
            .created[0];
        let kick = s.project().tracks[0].id;
        s.session
            .execute(
                &Actor::human(),
                Source::Ui,
                Command::SetTrackGroup {
                    track: kick,
                    group: Some(g),
                },
            )
            .unwrap();
        s.ok(
            "add_effect",
            json!({ "track": "Drums", "effect": "fx.compressor" }),
        );
        let alone = s.ok(
            "apply_adjective",
            json!({ "track": "Drums", "adjective": "punchier", "dry_run": true }),
        );
        assert_eq!(alone["changed"].as_array().unwrap().len(), 1, "{alone}");
        let all = s.ok(
            "apply_adjective",
            json!({ "track": "Drums", "adjective": "punchier", "children": true, "dry_run": true }),
        );
        let kinds: Vec<_> = all["changed"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["kind"].as_str().unwrap().to_string())
            .collect();
        assert!(kinds.contains(&"synth.drums".to_string()), "{all}");
    }

    #[test]
    fn describe_project_says_how_a_track_sounds() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Pad", "instrument": "synth.poly" }),
        );
        s.ok(
            "add_effect",
            json!({ "track": "Pad", "effect": "fx.plate" }),
        );
        s.ok(
            "apply_adjective",
            json!({ "track": "Pad", "adjective": "more space", "to": 1.0 }),
        );
        let v = s.ok("describe_project", json!({}));
        let text = v.to_string();
        assert!(
            text.contains("sound: ") && text.contains("spacious"),
            "{text}"
        );
    }

    #[test]
    fn more_space_turns_up_sends_to_a_reverb_return() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Lead", "instrument": "synth.mono" }),
        );
        s.ok("create_track", json!({ "name": "Hall", "kind": "return" }));
        s.ok(
            "add_effect",
            json!({ "track": "Hall", "effect": "fx.hall" }),
        );
        s.ok(
            "mix",
            json!({ "tracks": [{ "track": "Lead", "sends": [{ "to": "Hall", "level_db": -12 }] }] }),
        );
        let before = s.project().clone();
        let v = s.ok(
            "apply_adjective",
            json!({ "track": "Lead", "adjective": "more space" }),
        );
        assert_eq!(v["sends"][0]["to"], "Hall", "{v}");
        assert_eq!(v["sends"][0]["to_db"], json!(-10.0));
        assert!(v.get("hint").is_none(), "the send answered: {v}");
        let lead = s
            .project()
            .tracks
            .iter()
            .find(|t| t.name == "Lead")
            .unwrap();
        assert_eq!(lead.sends[0].level_db, -10.0);
        // Drier turns it down; one undo puts everything back.
        s.ok("undo", json!({}));
        assert_eq!(s.project().tracks, before.tracks);
        let d = s.ok(
            "apply_adjective",
            json!({ "track": "Lead", "adjective": "drier" }),
        );
        assert_eq!(d["sends"][0]["to_db"], json!(-14.0));
    }

    #[test]
    fn nothing_to_move_says_what_to_add() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Lead", "instrument": "synth.mono" }),
        );
        let v = s.ok(
            "apply_adjective",
            json!({ "track": "Lead", "adjective": "wider" }),
        );
        assert!(v["changed"].as_array().unwrap().is_empty());
        assert!(v["hint"].as_str().unwrap().contains("fx.ensemble"), "{v}");
    }

    #[test]
    fn list_adjectives_shows_a_devices_moves() {
        let mut s = Studio::new();
        let all = s.ok("list_adjectives", json!({}));
        assert_eq!(all.as_array().unwrap().len(), 8);
        let v = s.ok("list_adjectives", json!({ "kind": "fx.hall" }));
        let space = v
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["adjective"] == "more_space")
            .unwrap();
        assert!(!space["changes"].as_array().unwrap().is_empty());
        assert!(space["steps_left"].as_u64().unwrap() >= 2);
        let pos = space["position"].as_f64().unwrap();
        assert!(pos > 0.0 && pos < 1.0, "{space}");
    }
}
