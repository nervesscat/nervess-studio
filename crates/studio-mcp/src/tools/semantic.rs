//! Semantic sound controls: "brighter", "warmer", "more space"... on a device or a whole track,
//! as one undoable step of `SetParams`, through the per-device tables of `studio-semantic`.

use crate::notation::f32_num;
use crate::plan::{reply, Plan};
use crate::resolve;
use crate::{args, catalog, Ctx, Tool};
use serde_json::{json, Value};
use studio_core::{Device, Id, Project};
use studio_semantic::{Adjective, Source};

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "apply_adjective",
            description: "Change a sound by a word, in one undoable step: brighter, darker, warmer, punchier, wider, more_space, dirtier or softer (synonyms like \"airy\", \"fatter\", \"roomier\", \"gritty\", \"gentler\" work). On a `device` it moves that device's parameters along its own musical mapping (a synth's filter and envelopes, a reverb's mix and decay, an EQ's bands); on a `track` (or \"master\") it moves every enabled device on it. `amount` scales the step: 1 (default) is one clear, tasteful step, 0.5 a nudge, 2 a big move, negative the other way; values never leave a musical range. `dry_run: true` only reports. Returns each changed parameter with its old and new value, and what to add when nothing on the track answers to the word.",
            input_schema: || json!({ "type": "object", "properties": {
                "track": { "type": ["integer", "string"], "description": "Track id or name, or \"master\": every enabled device on it" },
                "device": { "type": ["integer", "string"], "description": "Device id, or a path: \"Bass\" (its instrument), \"Bass/Reverb\", \"master/Limiter\"" },
                "adjective": { "type": "string", "enum": ["brighter", "darker", "warmer", "punchier", "wider", "more_space", "dirtier", "softer"] },
                "amount": { "type": "number", "minimum": -3, "maximum": 3, "description": "Step size, default 1" },
                "dry_run": { "type": "boolean" },
            }, "required": ["adjective"] }),
            call: apply_adjective,
        },
        Tool {
            name: "list_adjectives",
            description: "The words apply_adjective understands, each with what it does. With a `device` (id or path) or a device `kind`, also which parameters each one would move on it, from where they are now.",
            input_schema: || json!({ "type": "object", "properties": {
                "device": { "type": ["integer", "string"] },
                "kind": { "type": "string" },
            } }),
            call: list_adjectives,
        },
    ]
}

fn adjective_arg(a: &Value) -> Result<Adjective, String> {
    let w = args::str(a, "adjective")?;
    Adjective::parse(w).ok_or_else(|| {
        let ids: Vec<_> = Adjective::ALL.iter().map(|a| a.id()).collect();
        format!("unknown adjective {w:?}; one of {}", ids.join(", "))
    })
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
                (
                    t.instrument.iter().chain(t.bus.effects.iter()).collect(),
                    t.name.clone(),
                )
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

fn changes_json(pl: &studio_semantic::Plan) -> Value {
    pl.changes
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
    let adjective = adjective_arg(a)?;
    let amount = args::in_range("amount", args::f64_or(a, "amount", 1.0)?, -3.0, 3.0)? as f32;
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
        let pl = studio_semantic::plan(info, &d.params, adjective, amount);
        match pl.command(id) {
            Some(cmd) => {
                if !dry_run {
                    plan.push(cmd)?;
                }
                changed.push(json!({
                    "device": id,
                    "name": d.name,
                    "kind": d.kind,
                    "mapping": source_name(pl.source),
                    "changes": changes_json(&pl),
                }));
            }
            None => untouched.push(json!({ "device": id, "name": d.name, "kind": d.kind })),
        }
    }
    if !dry_run {
        plan.commit(ctx)?;
    }
    let mut out = json!({
        "adjective": adjective.id(),
        "amount": f32_num(amount),
        "changed": changed,
    });
    if dry_run {
        out["dry_run"] = json!(true);
    }
    if !untouched.is_empty() {
        out["unchanged"] = json!(untouched);
    }
    if changed.is_empty() {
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
                v["changes"] = changes_json(&pl);
            }
            v
        })
        .collect();
    Ok(json!(list))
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
    }
}
