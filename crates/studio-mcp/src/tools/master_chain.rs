//! Mastering chains: one call puts a whole, ordered master chain in place for a style (EQ,
//! glue compression, width, true-peak limiting), each device on a fitting preset, as a single
//! undoable step. Agents then measure the result and nudge the limiter's input towards a
//! loudness target.

use crate::plan::{reply, Plan};
use crate::{args, catalog, Ctx, Tool};
use serde_json::{json, Value};
use studio_core::Command;

/// One slot of a chain: the first kind in `kinds` that is installed is used, with the preset of
/// the same index when the device has it (else its defaults).
struct Step {
    role: &'static str,
    kinds: &'static [(&'static str, &'static str)],
}

const MONO_LOWS: Step = Step {
    role: "mid/side eq: mono low end",
    kinds: &[("fx.ms_eq", "Mono Lows 120 Hz"), ("fx.pro_eq", "Mono Bass")],
};
const LIMIT_STREAMING: Step = Step {
    role: "true-peak limiter",
    kinds: &[
        ("fx.master_limiter", "Streaming -1 dBTP"),
        ("fx.limiter", "Streaming -1 dB"),
    ],
};

struct Style {
    name: &'static str,
    about: &'static str,
    steps: &'static [Step],
}

const STYLES: &[Style] = &[
    Style {
        name: "streaming",
        about: "balanced and open, limited to -1 dBTP for streaming platforms (aim for about -14 LUFS)",
        steps: &[
            MONO_LOWS,
            Step { role: "tonal eq", kinds: &[("fx.eq", "Master Polish")] },
            Step { role: "glue compressor", kinds: &[("fx.glue", "Mix Bus 2:1"), ("fx.compressor", "Master Bus Gentle")] },
            Step { role: "stereo width", kinds: &[("fx.imager", "Wide Master"), ("fx.widener", "Master Imager")] },
            LIMIT_STREAMING,
        ],
    },
    Style {
        name: "transparent",
        about: "as little colour as possible: gentle EQ, gentle glue, transparent limiting",
        steps: &[
            Step { role: "tonal eq", kinds: &[("fx.eq", "Master Polish")] },
            Step { role: "glue compressor", kinds: &[("fx.compressor", "Master Bus Gentle")] },
            Step { role: "true-peak limiter", kinds: &[("fx.master_limiter", "Transparent"), ("fx.limiter", "Transparent Master")] },
        ],
    },
    Style {
        name: "loud",
        about: "dense modern master: multiband glue, a touch of excitement, wide, pushed into the limiter",
        steps: &[
            MONO_LOWS,
            Step { role: "multiband glue", kinds: &[("fx.multiband", "Master Glue")] },
            Step { role: "harmonic polish", kinds: &[("fx.exciter", "Master Polish")] },
            Step { role: "stereo width", kinds: &[("fx.imager", "Wide Master"), ("fx.widener", "Master Imager")] },
            Step { role: "true-peak limiter", kinds: &[("fx.master_limiter", "Loud Modern"), ("fx.limiter", "Loud Master")] },
        ],
    },
    Style {
        name: "club",
        about: "for club systems: mono bass, tight multiband control, loud with a -0.3 dBTP ceiling",
        steps: &[
            MONO_LOWS,
            Step { role: "multiband glue", kinds: &[("fx.multiband", "Master Glue")] },
            Step { role: "stereo width", kinds: &[("fx.imager", "Mono Bass"), ("fx.widener", "Club Bass Mono")] },
            Step { role: "true-peak limiter", kinds: &[("fx.master_limiter", "Club -0.3 dBTP"), ("fx.limiter", "Club Smash")] },
        ],
    },
    Style {
        name: "warm",
        about: "analog warmth: a warm EQ tilt and tape glue before gentle limiting",
        steps: &[
            Step { role: "tonal eq", kinds: &[("fx.eq", "Warm Up")] },
            Step { role: "tape glue", kinds: &[("fx.tape", "Master Glue")] },
            Step { role: "glue compressor", kinds: &[("fx.compressor", "Master Bus Gentle")] },
            LIMIT_STREAMING,
        ],
    },
    Style {
        name: "acoustic",
        about: "keeps dynamics for acoustic, jazz and classical: light EQ and slow, gentle limiting",
        steps: &[
            Step { role: "tonal eq", kinds: &[("fx.eq", "Master Polish")] },
            Step { role: "true-peak limiter", kinds: &[("fx.master_limiter", "Acoustic Gentle"), ("fx.limiter", "Brickwall Safety")] },
        ],
    },
    Style {
        name: "broadcast",
        about: "even and safe for broadcast (EBU R128 -23 LUFS, -2 dBTP ceiling)",
        steps: &[
            Step { role: "tonal eq", kinds: &[("fx.eq", "Master Polish")] },
            Step { role: "multiband control", kinds: &[("fx.multiband", "Broadcast Loud")] },
            Step { role: "true-peak limiter", kinds: &[("fx.master_limiter", "Broadcast Safe"), ("fx.limiter", "Brickwall Safety")] },
        ],
    },
];

pub fn tools() -> Vec<Tool> {
    vec![Tool {
        name: "master_chain",
        description: "Put a complete mastering chain on the master bus in one undoable step: `style` streaming (default), transparent, loud, club, warm, acoustic or broadcast. Devices go in mastering order (mid/side EQ, tonal EQ, glue or multiband compression, width, true-peak limiter last), each on a fitting preset. If the master already has effects, pass `replace: true` to swap them out or `append: true` to add after them. Returns the chain. Measure it with analyze_mix, then raise or lower the limiter's `input` to reach your loudness target.",
        input_schema: || {
            let styles: Vec<&str> = STYLES.iter().map(|s| s.name).collect();
            json!({ "type": "object", "properties": {
                "style": { "type": "string", "enum": styles },
                "replace": { "type": "boolean", "description": "Remove the master's current effects first" },
                "append": { "type": "boolean", "description": "Keep the master's current effects and add the chain after them" },
            } })
        },
        call: master_chain,
    }]
}

fn master_chain(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let name = args::opt_str(a, "style")?.unwrap_or("streaming");
    let style = STYLES
        .iter()
        .find(|s| s.name.eq_ignore_ascii_case(name))
        .ok_or_else(|| {
            let names: Vec<&str> = STYLES.iter().map(|s| s.name).collect();
            format!("unknown style {name:?}; one of {}", names.join(", "))
        })?;
    let replace = args::opt_bool(a, "replace")?.unwrap_or(false);
    let append = args::opt_bool(a, "append")?.unwrap_or(false);
    if replace && append {
        return Err("pass `replace` or `append`, not both".into());
    }
    let existing: Vec<_> = ctx
        .session
        .project()
        .master
        .effects
        .iter()
        .map(|d| (d.id, d.name.clone()))
        .collect();
    if !existing.is_empty() && !replace && !append {
        let names: Vec<&str> = existing.iter().map(|(_, n)| n.as_str()).collect();
        return Err(format!(
            "the master already has {} effect(s) ({}); pass `replace: true` to swap them for the chain or `append: true` to add after them",
            existing.len(),
            names.join(", ")
        ));
    }
    let mut plan = Plan::new(ctx);
    let mut removed = Vec::new();
    if replace {
        for (device, name) in &existing {
            plan.push(Command::RemoveDevice { device: *device })?;
            removed.push(name.clone());
        }
    }
    let mut chain = Vec::new();
    let mut skipped = Vec::new();
    for step in style.steps {
        let Some((info, preset)) = step
            .kinds
            .iter()
            .find_map(|(kind, preset)| catalog::info(kind).map(|i| (i, *preset)))
        else {
            skipped.push(step.role);
            continue;
        };
        let device = plan.create(Command::AddEffect {
            track: None,
            kind: info.kind.into(),
            name: Some(info.name.into()),
            index: None,
        })?;
        let preset = catalog::preset(info.kind, preset).ok();
        if let Some(p) = preset {
            plan.push(Command::SetParams {
                device,
                params: catalog::preset_params(info, p),
            })?;
        }
        chain.push(json!({
            "device": device,
            "kind": info.kind,
            "name": info.name,
            "role": step.role,
            "preset": preset.map(|p| p.name),
        }));
    }
    plan.commit(ctx)?;
    let mut out = json!({ "style": style.name, "about": style.about, "chain": chain });
    if !removed.is_empty() {
        out["removed"] = json!(removed);
    }
    if !skipped.is_empty() {
        out["skipped"] = json!(skipped);
    }
    Ok(reply(ctx, out))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    fn studio() -> Studio {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Keys", "instrument": "basic", "notes": "C4:1 E4:1 G4:1 C5:1" }),
        );
        s
    }

    #[test]
    fn every_style_builds_a_chain_that_ends_in_a_limiter_and_undoes_in_one_step() {
        for style in super::STYLES {
            let mut s = studio();
            let v = s.ok("master_chain", json!({ "style": style.name }));
            let chain = v["chain"].as_array().unwrap();
            assert!(chain.len() >= 2, "{}: {v}", style.name);
            let last = chain.last().unwrap();
            assert!(
                ["fx.master_limiter", "fx.limiter"].contains(&last["kind"].as_str().unwrap()),
                "{}: {last}",
                style.name
            );
            assert!(last["preset"].is_string(), "{}: {last}", style.name);
            let master = &s.project().master.effects;
            assert_eq!(master.len(), chain.len());
            // Presets were applied, not just the devices.
            assert!(
                master.iter().any(|d| !d.params.is_empty()),
                "{}",
                style.name
            );
            s.ok("undo", json!({}));
            assert!(s.project().master.effects.is_empty(), "{}", style.name);
        }
    }

    #[test]
    fn an_existing_master_chain_needs_replace_or_append() {
        let mut s = studio();
        s.ok("master_chain", json!({ "style": "transparent" }));
        let n = s.project().master.effects.len();
        let e = s.call("master_chain", json!({})).unwrap_err();
        assert!(e.contains("replace"), "{e}");
        let v = s.ok(
            "master_chain",
            json!({ "style": "acoustic", "replace": true }),
        );
        assert_eq!(v["removed"].as_array().unwrap().len(), n);
        let acoustic = s.project().master.effects.len();
        s.ok(
            "master_chain",
            json!({ "style": "acoustic", "append": true }),
        );
        assert_eq!(s.project().master.effects.len(), 2 * acoustic);
        assert!(s.call("master_chain", json!({ "style": "nope" })).is_err());
    }

    #[test]
    fn a_mastered_song_renders_under_its_ceiling() {
        let mut s = studio();
        s.ok("master_chain", json!({ "style": "loud" }));
        let v = s.ok("analyze_mix", json!({ "seconds": 2.0, "tracks": false }));
        let peak = v["master"]["peak_db"].as_f64().unwrap();
        assert!(peak <= -0.2, "{peak}");
        assert!(peak > -40.0, "{peak}");
    }
}

#[cfg(test)]
mod preset_names {
    /// Every preset a chain names exists on its device when the device is installed, so a
    /// renamed preset fails here instead of silently falling back to the device's defaults.
    #[test]
    fn named_presets_exist() {
        for style in super::STYLES {
            for step in style.steps {
                for (kind, preset) in step.kinds {
                    if crate::catalog::info(kind).is_some() {
                        assert!(
                            crate::catalog::preset(kind, preset).is_ok(),
                            "{}: {kind} has no preset {preset:?}",
                            style.name
                        );
                    }
                }
            }
        }
    }
}
