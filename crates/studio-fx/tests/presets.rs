//! Every effect describes itself consistently: parameter ids are unique with defaults in range,
//! and every preset names real parameters, with values in range, tags to search by and a name of
//! its own. A preset naming a parameter that does not exist would be silently ignored.

use studio_device::Unit;

/// The time, modulation and space effects each ship a full bank of presets.
const BANKED: &[&str] = &[
    "fx.chorus",
    "fx.ensemble",
    "fx.flanger",
    "fx.phaser",
    "fx.tremolo",
    "fx.vibrato",
    "fx.rotary",
    "fx.delay",
    "fx.tape_echo",
    "fx.spring",
    "fx.plate",
    "fx.hall",
    "fx.shimmer",
    "fx.dimension",
    "fx.freqshift",
    "fx.ringmod",
    "fx.comb_filter",
    "fx.filter_seq",
    "fx.pitch",
    "fx.freeze",
    "fx.gated_verb",
    "fx.formant",
];

#[test]
fn params_and_presets_are_consistent() {
    let mut problems = Vec::new();
    for info in studio_fx::infos() {
        let kind = info.kind;
        for (i, p) in info.params.iter().enumerate() {
            if info.params[..i].iter().any(|q| q.id == p.id) {
                problems.push(format!("{kind}: param {} listed twice", p.id));
            }
            if !(p.min <= p.default && p.default <= p.max) {
                problems.push(format!(
                    "{kind}: {} default {} outside range",
                    p.id, p.default
                ));
            }
            if p.unit == Unit::Choice && p.choices.len() != (p.max - p.min) as usize + 1 {
                problems.push(format!("{kind}: {} has {} labels", p.id, p.choices.len()));
            }
        }
        let presets = studio_fx::create(kind, 48_000.0).unwrap().presets();
        if BANKED.contains(&kind) && !(6..=12).contains(&presets.len()) {
            problems.push(format!(
                "{kind}: {} presets, expected 6 to 12",
                presets.len()
            ));
        }
        for (i, preset) in presets.iter().enumerate() {
            let name = preset.name;
            if presets[..i].iter().any(|q| q.name == name) {
                problems.push(format!("{kind}: preset {name:?} listed twice"));
            }
            if preset.tags.is_empty() || preset.tags.iter().any(|t| t.trim().is_empty()) {
                problems.push(format!("{kind} {name:?}: no tags or an empty tag"));
            }
            for (id, v) in preset.params {
                let Some(p) = info.params.iter().find(|p| p.id == *id) else {
                    problems.push(format!("{kind} {name:?}: unknown param {id}"));
                    continue;
                };
                if !(p.min <= *v && *v <= p.max) {
                    problems.push(format!(
                        "{kind} {name:?}: {id} = {v} outside {}..{}",
                        p.min, p.max
                    ));
                }
                if matches!(p.unit, Unit::Choice | Unit::Toggle) && v.fract() != 0.0 {
                    problems.push(format!("{kind} {name:?}: {id} = {v} is not a whole choice"));
                }
            }
        }
    }
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
}
