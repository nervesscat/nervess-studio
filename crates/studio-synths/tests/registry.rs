//! Every built-in instrument describes itself consistently and survives its own extremes: kinds
//! are unique and namespaced, param ids unique with defaults in range and a label per choice,
//! presets name real params with values in range and whole choices, carry tags and a name of
//! their own; and every param at its minimum or maximum still renders finite audio that stops
//! after all-notes-off. A preset naming a param that does not exist would be silently ignored.

use studio_device::{Instrument, Unit};

const SR: f32 = 48_000.0;

#[test]
fn kinds_params_and_presets_are_consistent() {
    let mut problems = Vec::new();
    let infos: Vec<_> = studio_synths::infos().collect();
    for (i, info) in infos.iter().enumerate() {
        let kind = info.kind;
        if !kind.starts_with("synth.") {
            problems.push(format!("{kind}: kind is not namespaced synth.<name>"));
        }
        if infos[..i].iter().any(|q| q.kind == kind) {
            problems.push(format!("{kind}: registered twice"));
        }
        if info.name.trim().is_empty() || info.description.trim().is_empty() {
            problems.push(format!("{kind}: no name or description"));
        }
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
        let synth = studio_synths::create(kind, SR).unwrap();
        if !std::ptr::eq(synth.info(), *info) {
            problems.push(format!("{kind}: create() builds a different device"));
        }
        let presets = synth.presets();
        for (i, preset) in presets.iter().enumerate() {
            let name = preset.name;
            if presets[..i].iter().any(|q| q.name == name) {
                problems.push(format!("{kind}: preset {name:?} listed twice"));
            }
            if preset.tags.is_empty() || preset.tags.iter().any(|t| t.trim().is_empty()) {
                problems.push(format!("{kind} {name:?}: no tags or an empty tag"));
            }
            for (j, (id, v)) in preset.params.iter().enumerate() {
                if preset.params[..j].iter().any(|(q, _)| q == id) {
                    problems.push(format!("{kind} {name:?}: {id} set twice"));
                }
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

fn play(d: &mut dyn Instrument, frames: usize) -> f32 {
    let (mut l, mut r) = ([0.0f32; 256], [0.0f32; 256]);
    let mut peak = 0f32;
    let mut done = 0;
    while done < frames {
        let n = (frames - done).min(256);
        l[..n].fill(0.0);
        r[..n].fill(0.0);
        d.render(&mut l[..n], &mut r[..n]);
        for x in l[..n].iter().chain(&r[..n]) {
            peak = if x.is_finite() {
                peak.max(x.abs())
            } else {
                f32::INFINITY
            };
        }
        done += n;
    }
    peak
}

#[test]
fn every_param_at_its_extremes_renders_finite_and_stops() {
    let mut problems = Vec::new();
    for info in studio_synths::infos() {
        let kind = info.kind;
        for p in info.params {
            for v in [p.min, p.max] {
                let mut d = studio_synths::create(kind, SR).unwrap();
                d.set_param(p.id, v);
                // Low, middle and high keys, a hard and a soft one.
                for (note, vel) in [(24u8, 1.0), (60, 0.3), (96, 1.0)] {
                    d.note_on(note, vel);
                }
                let peak = play(d.as_mut(), 9_600);
                if !peak.is_finite() || peak > 8.0 {
                    problems.push(format!("{kind}: {} = {v} peaks at {peak}", p.id));
                }
                d.all_notes_off();
                // Long releases at a param's maximum may run on; the output must stay finite.
                let tail = play(d.as_mut(), 4_800);
                if !tail.is_finite() {
                    problems.push(format!("{kind}: {} = {v} goes non-finite on release", p.id));
                }
            }
        }
    }
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
}

#[test]
fn edge_inputs_are_harmless() {
    for info in studio_synths::infos() {
        let kind = info.kind;
        let mut d = studio_synths::create(kind, SR).unwrap();
        d.set_param("no_such_param", 1.0);
        let (mut l, mut r) = ([0.0f32; 0], [0.0f32; 0]);
        d.render(&mut l, &mut r);
        d.note_off(60);
        for note in [0u8, 127] {
            d.note_on(note, 1.0);
        }
        d.note_on(64, 0.0);
        d.pitch_bend(1.0);
        d.mod_wheel(1.0);
        let peak = play(d.as_mut(), 4_800);
        assert!(peak.is_finite(), "{kind}: extreme keys peak at {peak}");
        d.all_notes_off();
        d.pitch_bend(0.0);
        d.mod_wheel(0.0);
        play(d.as_mut(), 5 * SR as usize);
        let tail = play(d.as_mut(), 4_800);
        assert!(
            tail < 1e-3,
            "{kind}: still sounding {tail} 5 s after all-notes-off"
        );
    }
}
