//! `mix_pass`: a first balance the way an engineer sets one, in one undo step. Every track is
//! measured alone (loudness of what it plays, K-weighted and gated, so rests do not count), given
//! a role (drums, bass, lead, chords, arp, fx...) and its fader set so it sits at that role's
//! level relative to the anchor (the drums, else the bass, else the loudest part); then every
//! fader moves together so the mix leaves headroom for the master chain.

use super::analysis::{par_map, solo};
use super::render::{range, SAMPLE_RATE};
use crate::plan::{reply, Plan};
use crate::{args, resolve, Ctx, Tool};
use serde_json::{json, Map, Value};
use studio_core::{Command, Id, Project, Source, TrackKind};
use studio_engine::analysis::{analyze, dominant_bands, spectrum_bands};
use studio_engine::loudness::measure;

/// Each role's loudness relative to the drums, in LU: a common starting balance for pop and
/// electronic music (bass just under the kit, the lead on top of the harmony, fx tucked in).
pub const ROLES: &[(&str, f64)] = &[
    ("drums", 0.0),
    ("kick", 0.0),
    ("bass", -2.0),
    ("lead", -3.0),
    ("vocal", -1.0),
    ("chords", -7.0),
    ("pad", -9.0),
    ("arp", -7.0),
    ("perc", -9.0),
    ("fx", -11.0),
    ("other", -6.0),
];

/// Name words for each role, first match wins.
const WORDS: &[(&str, &[&str])] = &[
    ("kick", &["kick", "bd"]),
    (
        "drums",
        &["drum", "beat", "kit", "snare", "hat", "break", "loop"],
    ),
    ("bass", &["bass", "sub", "808", "low"]),
    ("vocal", &["vocal", "vox", "voice", "sing"]),
    (
        "lead",
        &["lead", "melody", "hook", "solo", "riff", "top", "line"],
    ),
    ("arp", &["arp", "pluck", "seq", "bleep"]),
    (
        "pad",
        &["pad", "string", "atmos", "drone", "ambient", "choir"],
    ),
    (
        "chords",
        &[
            "chord", "key", "piano", "organ", "rhodes", "stab", "comp", "guitar", "harmony",
        ],
    ),
    ("perc", &["perc", "shaker", "conga", "tamb", "clap", "rim"]),
    (
        "fx",
        &["fx", "riser", "sweep", "impact", "noise", "crash", "cymbal"],
    ),
];

/// Headroom the mix keeps after the pass (sample peak, dBFS), for the master chain to use.
const DEFAULT_PEAK_DB: f64 = -6.0;
/// Faders that would move less than this stay put.
const TOLERANCE_DB: f64 = 0.5;

pub fn offset(role: &str) -> Option<f64> {
    ROLES.iter().find(|r| r.0 == role).map(|r| r.1)
}

/// A role from the track's name, its instrument and where its energy sits.
pub fn guess_role(name: &str, instrument: Option<&str>, dominant: &[&str]) -> &'static str {
    let n = name.to_ascii_lowercase();
    for (role, words) in WORDS {
        if words.iter().any(|w| n.contains(w)) {
            return role;
        }
    }
    let kind = instrument.unwrap_or("");
    if kind.contains("drum") {
        return "drums";
    }
    match dominant.first().copied() {
        Some("sub") | Some("bass") => "bass",
        Some("air") | Some("high_mid") => "fx",
        Some(_) => "other",
        None => "other",
    }
}

pub fn tools() -> Vec<Tool> {
    vec![Tool {
        name: "mix_pass",
        description: "A first balance in ONE undo step: each instrument/audio track is rendered alone (before the master) and its loudness measured (LUFS, gated, so rests do not count); it gets a role from its name, instrument and bands (drums, kick, bass, lead, vocal, chords, pad, arp, perc, fx, other; override with `roles` {track: role}) and its fader is set so it sits at the role's level relative to the anchor (the drums, else the bass, else the loudest part): bass -2 LU, lead -3, vocal -1, chords -7, arp -7, pad -9, perc -9, fx -11, other -6. Give `levels` {role: LU} to change any of those. Then all faders move together so the mix peaks at `peak_db` (default -6 dBFS), headroom for master_chain. Returns and groups are left alone; muted tracks are skipped. Each change is reported (role, measured LUFS, fader from -> to). `dry_run: true` only reports. Then master_chain and analyze_mix.",
        input_schema: || {
            json!({ "type": "object", "properties": {
                "roles": { "type": "object", "additionalProperties": { "type": "string" }, "description": "Track name or id -> role" },
                "levels": { "type": "object", "additionalProperties": { "type": "number" }, "description": "Role -> LU relative to the anchor" },
                "tracks": { "type": "array", "items": { "type": ["integer", "string"] }, "description": "Only move these (the others still measured)" },
                "peak_db": { "type": "number", "description": "Mix peak after the pass, -30..0, default -6; null keeps the overall level" },
                "from_beats": { "type": "number" },
                "seconds": { "type": "number" },
                "dry_run": { "type": "boolean" }
            },
            "examples": [ {}, { "roles": { "Pluck": "lead" }, "levels": { "bass": -1 } }, { "dry_run": true } ] })
        },
        call: mix_pass,
    }]
}

struct Measured {
    id: Id,
    name: String,
    role: &'static str,
    lufs: Option<f64>,
    volume: f64,
}

fn role_of(s: &str) -> Result<&'static str, String> {
    let s = s.trim().to_ascii_lowercase();
    ROLES.iter().find(|r| r.0 == s).map(|r| r.0).ok_or_else(|| {
        format!(
            "unknown role {s:?}; roles: {}",
            ROLES.iter().map(|r| r.0).collect::<Vec<_>>().join(", ")
        )
    })
}

fn mix_pass(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let (from, seconds) = range(a)?;
    let dry = args::bool_or(a, "dry_run", false)?;
    let p = ctx.session.project().clone();
    let mut forced: Vec<(Id, &'static str)> = Vec::new();
    if let Some(m) = a.get("roles").filter(|v| !v.is_null()) {
        let m = m.as_object().ok_or("`roles`: {track: role}")?;
        for (t, r) in m {
            let id = resolve::track(&p, &json!(t))?;
            forced.push((id, role_of(r.as_str().unwrap_or(""))?));
        }
    }
    let mut levels: Map<String, Value> = Map::new();
    if let Some(m) = a.get("levels").filter(|v| !v.is_null()) {
        let m = m.as_object().ok_or("`levels`: {role: LU}")?;
        for (r, v) in m {
            role_of(r)?;
            let lu = v.as_f64().ok_or(format!("`levels.{r}` is a number"))?;
            levels.insert(
                r.to_ascii_lowercase(),
                json!(args::in_range(r, lu, -40.0, 12.0)?),
            );
        }
    }
    let level = |role: &str| {
        levels
            .get(role)
            .and_then(Value::as_f64)
            .or_else(|| offset(role))
            .unwrap_or(-6.0)
    };
    let only: Option<Vec<Id>> = match a.get("tracks").filter(|v| !v.is_null()) {
        None => None,
        Some(v) => Some(
            v.as_array()
                .ok_or("`tracks`: a list of track names or ids")?
                .iter()
                .map(|t| resolve::track(&p, t))
                .collect::<Result<_, _>>()?,
        ),
    };
    let peak_target = match a.get("peak_db") {
        Some(Value::Null) => None,
        _ => Some(args::in_range(
            "peak_db",
            args::f64_or(a, "peak_db", DEFAULT_PEAK_DB)?,
            -30.0,
            0.0,
        )?),
    };

    let sources: Vec<&studio_core::Track> = p
        .tracks
        .iter()
        .filter(|t| matches!(t.kind, TrackKind::Instrument | TrackKind::Audio) && !t.mute)
        .collect();
    if sources.is_empty() {
        return Err("no unmuted instrument or audio tracks to balance".into());
    }
    // Each alone at unity, without the master chain: what the track itself plays.
    let alone: Vec<Project> = sources
        .iter()
        .map(|t| {
            let mut q = solo(&p, t.id);
            q.master.effects.clear();
            q.master.volume_db = 0.0;
            if let Some(t) = q.tracks.iter_mut().find(|x| x.id == t.id) {
                t.bus.volume_db = 0.0;
            }
            q
        })
        .collect();
    let measured = par_map(&alone, |q| {
        let audio = studio_engine::render(q, SAMPLE_RATE, from, seconds);
        let lufs = measure(&audio).integrated.map(|l| l as f64);
        (lufs, dominant_bands(&spectrum_bands(&audio), 6.0))
    });
    let parts: Vec<Measured> = sources
        .iter()
        .zip(measured)
        .map(|(t, (lufs, dominant))| {
            let role = forced
                .iter()
                .find(|f| f.0 == t.id)
                .map(|f| f.1)
                .unwrap_or_else(|| {
                    guess_role(
                        &t.name,
                        t.instrument.as_ref().map(|d| d.kind.as_str()),
                        &dominant,
                    )
                });
            Measured {
                id: t.id,
                name: t.name.clone(),
                role,
                lufs,
                volume: t.bus.volume_db as f64,
            }
        })
        .collect();
    let heard: Vec<&Measured> = parts.iter().filter(|m| m.lufs.is_some()).collect();
    if heard.is_empty() {
        return Err("every track is silent in this range: nothing to balance".into());
    }
    // The anchor stays where it is; the rest are set around it.
    let anchor = ["drums", "kick", "bass"]
        .iter()
        .find_map(|r| {
            heard
                .iter()
                .filter(|m| m.role == *r)
                .max_by(|x, y| x.lufs.partial_cmp(&y.lufs).unwrap())
        })
        .or_else(|| {
            heard.iter().max_by(|x, y| {
                (x.lufs.unwrap() + x.volume).total_cmp(&(y.lufs.unwrap() + y.volume))
            })
        })
        .copied()
        .expect("something is heard");
    let anchor_at = anchor.lufs.unwrap() + anchor.volume - level(anchor.role);
    let mut moves: Vec<(Id, f64)> = Vec::new();
    let mut report = Vec::new();
    for m in &parts {
        let movable = only.as_ref().is_none_or(|o| o.contains(&m.id));
        let target = m
            .lufs
            .map(|l| (anchor_at + level(m.role) - l).clamp(-60.0, 12.0));
        let mut r = json!({
            "track": m.name,
            "role": m.role,
            "lufs": m.lufs.map(|l| (l * 10.0).round() / 10.0),
            "from_db": (m.volume * 10.0).round() / 10.0,
        });
        match target {
            None => r["note"] = json!("silent: left alone"),
            Some(_) if !movable => r["note"] = json!("not in `tracks`: left alone"),
            Some(v) => moves.push((m.id, v)),
        }
        if m.id == anchor.id {
            r["anchor"] = json!(true);
        }
        report.push(r);
    }
    // Headroom: render the balanced mix (master chain off) and move every fader together.
    let mut shift = 0.0;
    if let Some(target) = peak_target {
        let mut q = p.clone();
        for (id, v) in &moves {
            if let Some(t) = q.tracks.iter_mut().find(|t| t.id == *id) {
                t.bus.volume_db = *v as f32;
            }
        }
        q.master.effects.clear();
        q.master.volume_db = 0.0;
        let audio = studio_engine::render(&q, SAMPLE_RATE, from, seconds);
        let peak = analyze(&audio).peak_db as f64;
        if peak.is_finite() && peak > -120.0 {
            shift = target - peak;
            // A move that only whole-mix level would cover: the moved tracks carry it, and the
            // ones left alone stay; so shift what moves.
            for m in moves.iter_mut() {
                m.1 = (m.1 + shift).clamp(-60.0, 12.0);
            }
        }
    }
    let mut plan = Plan::new(ctx);
    let mut changed = 0;
    for (r, m) in report.iter_mut().zip(&parts) {
        if let Some((_, v)) = moves.iter().find(|x| x.0 == m.id) {
            r["to_db"] = json!((v * 10.0).round() / 10.0);
            if (v - m.volume).abs() >= TOLERANCE_DB {
                changed += 1;
                plan.push(Command::SetTrackVolume {
                    track: m.id,
                    volume_db: *v as f32,
                })?;
            }
        }
    }
    let out = json!({
        "anchor": anchor.name,
        "tracks": report,
        "moved": changed,
        "headroom_shift_db": (shift * 10.0).round() / 10.0,
        "dry_run": dry,
        "next": "master_chain, then analyze_mix",
    });
    if dry {
        return Ok(out);
    }
    plan.commit(ctx)?;
    let actor = ctx.actor.clone();
    ctx.session.note_event(
        &actor,
        Source::Mcp,
        "render",
        json!({ "from_beats": from, "tool": "mix_pass" }),
    );
    Ok(reply(ctx, out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Studio;

    fn level_alone(s: &Studio, name: &str) -> f64 {
        let p = s.session.project();
        let id = p.tracks.iter().find(|t| t.name == name).unwrap().id;
        let mut q = solo(p, id);
        q.master.effects.clear();
        for t in &mut q.tracks {
            t.bus.volume_db = 0.0;
        }
        let audio = studio_engine::render(&q, SAMPLE_RATE, 0.0, Some(4.0));
        measure(&audio).integrated.unwrap() as f64
    }

    #[test]
    fn roles_come_from_names_instruments_and_bands() {
        assert_eq!(guess_role("Kick", None, &[]), "kick");
        assert_eq!(guess_role("808", None, &[]), "bass");
        assert_eq!(guess_role("Track 3", Some("synth.drums"), &[]), "drums");
        assert_eq!(guess_role("Lush", Some("synth.poly"), &["sub"]), "bass");
        assert_eq!(guess_role("Lead Synth", None, &["sub"]), "lead");
        assert_eq!(guess_role("Thing", Some("synth.poly"), &["mid"]), "other");
    }

    #[test]
    fn the_balance_follows_the_roles() {
        let mut s = Studio::new();
        s.call("write_drums", json!({ "genre": "house", "bars": 2 }))
            .unwrap();
        for (t, inst, notes) in [
            ("Bass", "synth.mono", "A2:1 A2:1 A2:1 A2:1"),
            ("Chords", "synth.poly", "[A3 C4 E4]:4"),
            ("Lead", "synth.mono", "E5:1 D5:1 C5:2"),
        ] {
            s.call("create_track", json!({ "name": t, "instrument": inst }))
                .unwrap();
            s.call(
                "add_clip",
                json!({ "track": t, "start": "1.1", "notes": notes, "repeat": 2 }),
            )
            .unwrap();
        }
        // A buried lead and a hot pad.
        s.call(
            "mix",
            json!({ "tracks": [
            { "track": "Lead", "volume_db": -30 }, { "track": "Chords", "volume_db": 6 }
        ] }),
        )
        .unwrap();
        let dry = s.call("mix_pass", json!({ "dry_run": true })).unwrap();
        assert_eq!(dry["anchor"], "Drums");
        assert_eq!(
            s.session
                .project()
                .tracks
                .iter()
                .find(|t| t.name == "Lead")
                .unwrap()
                .bus
                .volume_db,
            -30.0
        );
        let v = s.call("mix_pass", json!({ "seconds": 4 })).unwrap();
        assert!(v["moved"].as_u64().unwrap() >= 2, "{v}");
        let at = |n: &str| {
            let t = s
                .session
                .project()
                .tracks
                .iter()
                .find(|t| t.name == n)
                .unwrap();
            level_alone(&s, n) + t.bus.volume_db as f64
        };
        let (drums, bass, chords, lead) = (at("Drums"), at("Bass"), at("Chords"), at("Lead"));
        assert!(
            (drums - bass - 2.0).abs() < 1.0,
            "bass 2 LU under: {drums} {bass}"
        );
        assert!((drums - lead - 3.0).abs() < 1.0, "lead 3 under: {lead}");
        assert!(
            (drums - chords - 7.0).abs() < 1.0,
            "chords 7 under: {chords}"
        );
        // Headroom: the mix peaks near -6 dBFS without the master chain.
        let audio = studio_engine::render(s.session.project(), SAMPLE_RATE, 0.0, Some(4.0));
        let peak = analyze(&audio).peak_db;
        assert!((-7.5..=-5.0).contains(&peak), "{peak}");
        // One undo step.
        s.call("undo", json!({})).unwrap();
        assert_eq!(
            s.session
                .project()
                .tracks
                .iter()
                .find(|t| t.name == "Lead")
                .unwrap()
                .bus
                .volume_db,
            -30.0
        );
    }

    #[test]
    fn roles_and_levels_can_be_given() {
        let mut s = Studio::new();
        let err = s.call("mix_pass", json!({})).unwrap_err();
        assert!(err.contains("no unmuted"), "{err}");
        s.call(
            "create_track",
            json!({ "name": "Pluck", "instrument": "synth.poly" }),
        )
        .unwrap();
        s.call(
            "add_clip",
            json!({ "track": "Pluck", "start": "1.1", "notes": "C5:1 E5:1" }),
        )
        .unwrap();
        let err = s
            .call("mix_pass", json!({ "roles": { "Pluck": "singer" } }))
            .unwrap_err();
        assert!(err.contains("roles: drums"), "{err}");
        let v = s
            .call(
                "mix_pass",
                json!({ "roles": { "Pluck": "lead" }, "levels": { "lead": -1 }, "dry_run": true }),
            )
            .unwrap();
        assert_eq!(v["tracks"][0]["role"], "lead");
    }
}
