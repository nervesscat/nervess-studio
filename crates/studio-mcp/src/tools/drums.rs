//! Drum machines: program `synth.drummachine`'s step patterns and their chain, and load kits onto
//! the pads of `synth.drummachine` and `synth.drumsampler`. Every edit is a `SetDeviceData` (or
//! `SetParam`) command, one undo step per call.

use crate::notation::{beats_per_bar, position_arg};
use crate::plan::{reply, Plan};
use crate::{args, resolve, Ctx, Tool};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use studio_core::{ClipContent, Command, Id, NoteSpec, Project};
use studio_synths::drummachine::pattern::{
    self, Hit, Pattern, MAX_STEPS, NAMES, PADS, PATTERNS, RATES,
};
use studio_synths::drummachine::{FIRST_NOTE, SOURCES};
use studio_synths::factory;
use studio_synths::sampler::load_source;

const MACHINE: &str = "synth.drummachine";
const SAMPLER: &str = "synth.drumsampler";

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "program_pattern",
            description: "Program one of synth.drummachine's step patterns (A..H), which its built-in sequencer plays while the transport runs (no MIDI clips needed). `steps` maps pads to steps: pads by number 1..16 (GM: 1 kick 36, 2 rim, 3 snare 38, 4 clap, 6/8 low toms, 7 closed hat 42, 9 pedal hat, 10/12 mid toms, 11 open hat 46, 13/15 high toms, 14 crash, 16 ride) or by name (kick, rim, snare, clap, hat/closed_hat, pedal_hat, open_hat, low_tom, mid_tom, high_tom, crash, ride); steps as a string, one char per step (. rest, x hit, X accent, f flam, F accented flam, r ratchet, R accented ratchet, 1-9 = hit with 10..90 % chance; spaces and | ignored), or an array of 0/1, chars, or objects {accent, flam, prob 0..100}. Pads left out are cleared unless `merge` is true. Settings: `length` 1..64 steps (default the longest pad), `rate` 1/8, 1/8t, 1/16 (default), 1/16t, 1/32, 1/32t, `swing` 50..75 %, `accent` 0..100 %, `flam` ms, `humanize` 0..100 % (timing and velocity drift, fixed per hit). One undo step; returns the stored pattern text and hits per pad.",
            input_schema: || json!({ "type": "object", "properties": {
                "device": { "type": ["integer", "string"], "description": "Device id, or a track name for its instrument" },
                "pattern": { "type": "string", "description": "A..H (or 1..8); default A" },
                "steps": { "type": "object", "description": "pad (1..16 or name) -> steps (string or array)" },
                "text": { "type": "string", "description": "The whole pattern in synth.drummachine's text format instead of `steps`" },
                "length": { "type": "integer", "minimum": 1, "maximum": 64 },
                "rate": { "type": "string", "enum": ["1/8", "1/8t", "1/16", "1/16t", "1/32", "1/32t"] },
                "swing": { "type": "number", "minimum": 50, "maximum": 75 },
                "accent": { "type": "number", "minimum": 0, "maximum": 100 },
                "flam": { "type": "number", "minimum": 1, "maximum": 100 },
                "merge": { "type": "boolean", "description": "Keep the pattern's other pads and settings (default false: a fresh pattern)" },
                "select": { "type": "boolean", "description": "Also make it the playing pattern (the `pattern` param); default true" },
            }, "required": ["device"] }),
            call: program_pattern,
        },
        Tool {
            name: "set_pattern_chain",
            description: "Set synth.drummachine's pattern chain, the patterns it plays in turn and loops while the transport runs: \"A A B C\", \"A*3 B\" or [\"A\", \"B\"]. An empty chain plays the `pattern` param's pattern on its own. One undo step; returns the chain and its length in beats.",
            input_schema: || json!({ "type": "object", "properties": {
                "device": { "type": ["integer", "string"], "description": "Device id, or a track name for its instrument" },
                "chain": { "type": ["string", "array"], "items": { "type": "string" }, "description": "Pattern names A..H in order; \"\" or [] clears it" },
            }, "required": ["device", "chain"] }),
            call: set_pattern_chain,
        },
        Tool {
            name: "load_kit",
            description: "Load drum sounds onto the pads of synth.drummachine or synth.drumsampler. `folder` (absolute, or relative to the data directory) is a folder of WAVs laid out on the pads by leading number (01..16) or name (kick, snare, clap, hat, open hat, tom, crash, ride, ...). `pads` maps pads (1..16 or names as in program_pattern) to a WAV path, \"factory:<name>\" (see list_factory_samples), \"\" to clear the pad's sample, or for synth.drummachine a source name such as \"909 Kick\" or \"808 Open Hat\" (its synth voices and factory sounds). Every file is decoded first; one undo step.",
            input_schema: || json!({ "type": "object", "properties": {
                "device": { "type": ["integer", "string"], "description": "Device id, or a track name for its instrument" },
                "folder": { "type": "string", "description": "A folder of WAVs (\"\" clears the kit)" },
                "pads": { "type": "object", "description": "pad (1..16 or name) -> WAV path, factory:<name>, a source name, or \"\"" },
            }, "required": ["device"] }),
            call: load_kit,
        },
        Tool {
            name: "pattern_to_clip",
            description: "Write one of synth.drummachine's patterns out as a MIDI clip on its track, so it can be edited note by note: pad n on note 35+n (36..51), accents at full velocity and plain hits at 100, a flam as a soft grace note then the hit, swing applied, and chances rolled with the device's `seed` as the sequencer would play them. `repeats` passes (default 1; with chances each pass rolls again), starting at `at` (beats or \"bar.beat\", default 1.1). The sequencer is switched off so the pattern does not play twice, unless `keep_sequencer`. One undo step; returns the clip and its note count.",
            input_schema: || json!({ "type": "object", "properties": {
                "device": { "type": ["integer", "string"], "description": "Device id, or a track name for its instrument" },
                "pattern": { "type": "string", "description": "A..H (or 1..8); default the `pattern` param's" },
                "at": { "type": ["number", "string"], "description": "Clip start, beats or \"bar.beat\"; default the song start" },
                "repeats": { "type": "integer", "minimum": 1, "maximum": 64 },
                "name": { "type": "string" },
                "keep_sequencer": { "type": "boolean" },
            }, "required": ["device"] }),
            call: pattern_to_clip,
        },
        Tool {
            name: "clip_to_pattern",
            description: "Capture a MIDI clip's drum notes (36..51, pad n = note 35+n) into one of synth.drummachine's patterns: each note lands on its nearest step at `rate` (default 1/16) from the clip's start; velocity 0.9 and over is an accent, two notes of a pad in one step a flam. `length` defaults to the clip's length in steps (at most 64). The machine is the clip's track instrument unless `device` names another. One undo step; returns the stored pattern text.",
            input_schema: || json!({ "type": "object", "properties": {
                "clip": { "type": ["integer", "string"], "description": "Clip id or name" },
                "device": { "type": ["integer", "string"], "description": "A synth.drummachine; default the clip's track's instrument" },
                "pattern": { "type": "string", "description": "A..H (or 1..8); default A" },
                "rate": { "type": "string", "enum": ["1/8", "1/8t", "1/16", "1/16t", "1/32", "1/32t"] },
                "length": { "type": "integer", "minimum": 1, "maximum": 64 },
                "select": { "type": "boolean", "description": "Also make it the playing pattern; default true" },
            }, "required": ["clip"] }),
            call: clip_to_pattern,
        },
    ]
}

/// The device argument, which must be one of `kinds`.
fn drum_device(p: &Project, a: &Value, kinds: &[&str]) -> Result<(Id, String), String> {
    let device = resolve::device_arg(p, a, "device")?;
    let kind = p
        .device(device)
        .map(|d| d.kind.clone())
        .ok_or_else(|| format!("no device {device}"))?;
    if !kinds.contains(&kind.as_str()) {
        return Err(format!(
            "device {device} is {kind}; this works on {}",
            kinds.join(" or ")
        ));
    }
    Ok((device, kind))
}

/// Pad names, after the General MIDI drum map the pads follow.
const PAD_NAMES: &[(&str, usize)] = &[
    ("kick", 1),
    ("bd", 1),
    ("rim", 2),
    ("rimshot", 2),
    ("snare", 3),
    ("sd", 3),
    ("clap", 4),
    ("snare2", 5),
    ("low_tom", 6),
    ("floor_tom", 6),
    ("hat", 7),
    ("hihat", 7),
    ("closed_hat", 7),
    ("ch", 7),
    ("low_tom2", 8),
    ("pedal_hat", 9),
    ("mid_tom", 10),
    ("open_hat", 11),
    ("oh", 11),
    ("mid_tom2", 12),
    ("high_tom", 13),
    ("crash", 14),
    ("high_tom2", 15),
    ("ride", 16),
];

/// A pad key: 1..16, `p3`, or a name → 0-based index.
fn pad_key(key: &str) -> Result<usize, String> {
    let k = key.trim().to_ascii_lowercase().replace([' ', '-'], "_");
    let n = k
        .strip_prefix('p')
        .filter(|r| r.chars().all(|c| c.is_ascii_digit()) && !r.is_empty())
        .unwrap_or(&k);
    if let Ok(n) = n.parse::<usize>() {
        if (1..=PADS).contains(&n) {
            return Ok(n - 1);
        }
        return Err(format!("pads are 1..{PADS}, got {key:?}"));
    }
    PAD_NAMES
        .iter()
        .find(|(name, _)| *name == k)
        .map(|(_, n)| n - 1)
        .ok_or_else(|| {
            format!("{key:?} is not a pad: use 1..16 or kick, rim, snare, clap, closed_hat, pedal_hat, open_hat, low_tom, mid_tom, high_tom, crash, ride")
        })
}

fn pattern_arg(a: &Value) -> Result<usize, String> {
    match args::opt_str(a, "pattern")? {
        None => Ok(0),
        Some(n) => pattern::pattern_index(n)
            .ok_or_else(|| format!("`pattern` is A..H (or 1..8), got {n:?}")),
    }
}

/// One step from an array item.
fn step_item(pad: usize, k: usize, v: &Value) -> Result<pattern::Step, String> {
    let at = || format!("pad {} step {}", pad + 1, k + 1);
    let mut s = pattern::Step::default();
    match v {
        Value::Null | Value::Bool(false) => {}
        Value::Bool(true) => s.hit = Hit::Hit,
        Value::Number(n) => match n.as_f64() {
            Some(x) if x == 0.0 => {}
            Some(x) if x == 1.0 => s.hit = Hit::Hit,
            _ => return Err(format!("{}: a number step is 0 or 1, got {n}", at())),
        },
        Value::String(c) => {
            let p = pattern::parse(&format!("1:{c}")).map_err(|e| format!("{}: {e}", at()))?;
            if p.length != 1 && !c.trim().is_empty() {
                return Err(format!("{}: one character per step, got {c:?}", at()));
            }
            s = p.steps[0][0];
        }
        Value::Object(o) => {
            let flag = |key: &str| o.get(key).and_then(Value::as_bool).unwrap_or(false);
            for key in o.keys() {
                if !["accent", "flam", "prob", "probability", "hit"].contains(&key.as_str()) {
                    return Err(format!(
                        "{}: a step object takes accent, flam and prob, not {key:?}",
                        at()
                    ));
                }
            }
            if o.get("hit").and_then(Value::as_bool) == Some(false) {
                return Ok(s);
            }
            s.hit = match (flag("accent"), flag("flam")) {
                (false, false) => Hit::Hit,
                (true, false) => Hit::Accent,
                (false, true) => Hit::Flam,
                (true, true) => Hit::AccentFlam,
            };
            if let Some(p) = o.get("prob").or_else(|| o.get("probability")) {
                let p = p
                    .as_f64()
                    .filter(|p| (0.0..=100.0).contains(p))
                    .ok_or_else(|| format!("{}: prob is 0..100 %, got {p}", at()))?;
                // The text keeps probabilities in tens.
                s.prob = ((p / 10.0).round() * 10.0) as u8;
            }
        }
        Value::Array(_) => return Err(format!("{}: a step is not a list", at())),
    }
    Ok(s)
}

fn set_number(text: &mut String, key: &str, v: Option<f64>) {
    if let Some(v) = v {
        text.push_str(&format!(" {key}={v}"));
    }
}

fn program_pattern(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let (device, _) = drum_device(p, a, &[MACHINE])?;
    let index = pattern_arg(a)?;
    let key = format!("pattern.{}", NAMES[index]);
    let stored = p
        .device(device)
        .and_then(|d| d.data.get(&key))
        .cloned()
        .unwrap_or_default();

    let mut pat = if let Some(text) = args::opt_str(a, "text")? {
        if args::has(a, "steps") {
            return Err("give `steps` or `text`, not both".into());
        }
        pattern::parse(text).map_err(|e| format!("`text`: {e}"))?
    } else if args::bool_or(a, "merge", false)? {
        pattern::parse(&stored).unwrap_or_default()
    } else {
        Pattern::default()
    };

    let mut longest = 0;
    if let Some(steps) = a.get("steps") {
        let steps: &Map<String, Value> = steps
            .as_object()
            .ok_or("`steps` maps pads to steps, e.g. {\"kick\": \"x...x...\"}")?;
        for (pad_name, v) in steps {
            let pad = pad_key(pad_name)?;
            let row: Vec<pattern::Step> = match v {
                Value::String(s) => {
                    let one = pattern::parse(&format!("1:{s}"))
                        .map_err(|e| format!("pad {pad_name:?}: {e}"))?;
                    let n = s
                        .chars()
                        .filter(|c| !c.is_whitespace() && *c != '|')
                        .count();
                    one.steps[0][..n].to_vec()
                }
                Value::Array(items) => {
                    if items.len() > MAX_STEPS {
                        return Err(format!("pad {pad_name:?}: at most {MAX_STEPS} steps"));
                    }
                    items
                        .iter()
                        .enumerate()
                        .map(|(k, v)| step_item(pad, k, v))
                        .collect::<Result<_, _>>()?
                }
                _ => {
                    return Err(format!(
                        "pad {pad_name:?}: steps are a string like \"x..X\" or an array"
                    ))
                }
            };
            pat.steps[pad] = [pattern::Step::default(); MAX_STEPS];
            pat.steps[pad][..row.len()].copy_from_slice(&row);
            longest = longest.max(row.len());
        }
    }
    if let Some(n) = args::opt_u64(a, "length")? {
        if !(1..=MAX_STEPS as u64).contains(&n) {
            return Err(format!("`length` is 1..{MAX_STEPS} steps, got {n}"));
        }
        pat.length = n as usize;
    } else if longest > 0 && !args::has(a, "text") {
        pat.length = if args::bool_or(a, "merge", false)? && !stored.is_empty() {
            pat.length.max(longest)
        } else {
            longest
        };
    }
    // Settings go through the text parser, so the same rules hold as for the stored text.
    let mut settings = String::from("length=1");
    if let Some(r) = args::opt_str(a, "rate")? {
        settings.push_str(&format!(" rate={r}"));
    }
    set_number(&mut settings, "swing", args::opt_f64(a, "swing")?);
    set_number(&mut settings, "accent", args::opt_f64(a, "accent")?);
    set_number(&mut settings, "flam", args::opt_f64(a, "flam")?);
    let s = pattern::parse(&settings)?;
    if args::has(a, "rate") {
        pat.rate = s.rate;
    }
    if args::has(a, "swing") {
        pat.swing = s.swing;
    }
    if args::has(a, "accent") {
        pat.accent = s.accent;
    }
    if args::has(a, "flam") {
        pat.flam_ms = s.flam_ms;
    }

    let text = pattern::format(&pat);
    debug_assert_eq!(pattern::parse(&text).as_ref(), Ok(&pat));
    let mut plan = Plan::new(ctx);
    plan.push(Command::SetDeviceData {
        device,
        key: key.clone(),
        value: text.clone(),
    })?;
    if args::bool_or(a, "select", true)? {
        plan.push(Command::SetParam {
            device,
            param: "pattern".into(),
            value: index as f32,
        })?;
    }
    plan.commit(ctx)?;
    let hits: Map<String, Value> = (0..PADS)
        .filter(|&p| pat.hits(p) > 0)
        .map(|p| ((p + 1).to_string(), json!(pat.hits(p))))
        .collect();
    let out = json!({
        "device": device,
        "pattern": NAMES[index].to_string(),
        "key": key,
        "text": text,
        "length": pat.length,
        "rate": RATES[pat.rate].0,
        "beats": pat.beats(),
        "swing": (pat.swing * 100.0).round(),
        "hits": hits,
    });
    Ok(reply(ctx, out))
}

fn set_pattern_chain(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let (device, _) = drum_device(p, a, &[MACHINE])?;
    let text = match a.get("chain") {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(items)) => items
            .iter()
            .map(|v| {
                v.as_str()
                    .map(str::to_string)
                    .ok_or_else(|| format!("chain entries are pattern names, got {v}"))
            })
            .collect::<Result<Vec<_>, _>>()?
            .join(" "),
        _ => return Err("`chain` is a string like \"A A B C\" or a list of names".into()),
    };
    let chain = pattern::parse_chain(&text)?;
    let names: Vec<String> = chain
        .iter()
        .map(|&i| NAMES[i as usize].to_string())
        .collect();
    let value = names.join(" ");
    let d = p.device(device).unwrap();
    let pattern_of = |i: u8| {
        d.data
            .get(&format!("pattern.{}", NAMES[i as usize]))
            .and_then(|t| pattern::parse(t).ok())
            .unwrap_or_default()
    };
    let beats: f64 = chain.iter().map(|&i| pattern_of(i).beats()).sum();
    let empty: Vec<String> = {
        let mut seen: Vec<u8> = chain.clone();
        seen.sort_unstable();
        seen.dedup();
        seen.into_iter()
            .filter(|&i| !pattern_of(i).has_hits())
            .map(|i| NAMES[i as usize].to_string())
            .collect()
    };
    let mut plan = Plan::new(ctx);
    plan.push(Command::SetDeviceData {
        device,
        key: "chain".into(),
        value: value.clone(),
    })?;
    plan.commit(ctx)?;
    let mut out = json!({ "device": device, "chain": names, "beats": beats });
    if !empty.is_empty() {
        out["hint"] = json!(format!(
            "pattern(s) {} have no hits yet: program them with program_pattern",
            empty.join(", ")
        ));
    }
    if chain.is_empty() {
        out["hint"] = json!("chain cleared: the `pattern` param's pattern loops");
    }
    Ok(reply(ctx, out))
}

/// A path argument: absolute as given, else under the data directory.
fn resolve_path(ctx: &Ctx, p: &str) -> PathBuf {
    let p = Path::new(p.trim());
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        let data = std::path::absolute(&ctx.data_dir).unwrap_or_else(|_| ctx.data_dir.clone());
        data.join(p)
    }
}

fn load_kit(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let (device, kind) = drum_device(p, a, &[MACHINE, SAMPLER])?;
    let machine = kind == MACHINE;
    if !args::has(a, "folder") && !args::has(a, "pads") {
        return Err("give a `folder` of WAVs, `pads`, or both".into());
    }
    let mut commands = Vec::new();
    let mut loaded = Map::new();
    if let Some(folder) = args::opt_str(a, "folder")? {
        let value = if folder.trim().is_empty() {
            String::new()
        } else {
            let dir = resolve_path(ctx, folder);
            if !dir.is_dir() {
                return Err(format!("{} is not a directory", dir.display()));
            }
            let mut names: Vec<(String, PathBuf)> = std::fs::read_dir(&dir)
                .map_err(|e| e.to_string())?
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("wav")))
                .map(|p| {
                    let stem = p
                        .file_stem()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    (stem, p)
                })
                .collect();
            names.sort_by(|a, b| a.1.cmp(&b.1));
            if names.is_empty() {
                return Err(format!("{} holds no .wav files", dir.display()));
            }
            let stems: Vec<String> = names.iter().map(|n| n.0.clone()).collect();
            for (pad, file) in studio_synths::drumsampler::kit_layout(&stems)
                .into_iter()
                .enumerate()
            {
                if let Some(f) = file {
                    load_source(&names[f].1.to_string_lossy())
                        .map_err(|e| format!("cannot load {}: {e}", names[f].1.display()))?;
                    loaded.insert((pad + 1).to_string(), json!(names[f].0));
                }
            }
            dir.to_string_lossy().into_owned()
        };
        commands.push(Command::SetDeviceData {
            device,
            key: "kit".into(),
            value,
        });
    }
    if let Some(pads) = a.get("pads") {
        let pads = pads
            .as_object()
            .ok_or("`pads` maps pads to samples, e.g. {\"kick\": \"factory:boom\"}")?;
        for (name, v) in pads {
            let pad = pad_key(name)?;
            let raw = v
                .as_str()
                .ok_or_else(|| format!("pad {name:?}: a path, factory:<name> or a source name"))?
                .trim();
            let key = format!("pad.{}", pad + 1);
            let source = (machine && factory::parse(raw).is_none())
                .then(|| SOURCES.iter().position(|s| s.eq_ignore_ascii_case(raw)))
                .flatten();
            if let Some(s) = source {
                // A source of the machine's own: its param, and no sample over it.
                commands.push(Command::SetDeviceData {
                    device,
                    key,
                    value: String::new(),
                });
                commands.push(Command::SetParam {
                    device,
                    param: format!("p{}_source", pad + 1),
                    value: s as f32,
                });
                loaded.insert((pad + 1).to_string(), json!(SOURCES[s]));
                continue;
            }
            let value = if raw.is_empty() {
                String::new()
            } else {
                let value = match factory::parse(raw) {
                    Some(n) => format!("factory:{n}"),
                    None => resolve_path(ctx, raw).to_string_lossy().into_owned(),
                };
                let buf = load_source(&value).map_err(|e| {
                    let hint = if machine {
                        " (or a source name such as \"909 Kick\")"
                    } else {
                        ""
                    };
                    format!("pad {name:?}: cannot load {raw}{hint}: {e}")
                })?;
                loaded.insert(
                    (pad + 1).to_string(),
                    json!({ "source": value, "seconds": buf.len() as f64 / buf.rate.max(1.0) as f64 }),
                );
                value
            };
            if raw.is_empty() {
                loaded.insert((pad + 1).to_string(), json!(null));
            }
            commands.push(Command::SetDeviceData { device, key, value });
        }
    }
    let mut plan = Plan::new(ctx);
    for c in commands {
        plan.push(c)?;
    }
    plan.commit(ctx)?;
    Ok(reply(
        ctx,
        json!({ "device": device, "kind": kind, "pads": loaded }),
    ))
}

/// A machine's stored pattern by index (an empty one when unset or unreadable).
fn stored_pattern(p: &Project, device: Id, index: usize) -> Pattern {
    p.device(device)
        .and_then(|d| d.data.get(&format!("pattern.{}", NAMES[index])))
        .and_then(|t| pattern::parse(t).ok())
        .unwrap_or_default()
}

/// A device parameter's value, or its default.
fn param_of(p: &Project, device: Id, id: &str) -> f32 {
    let d = p.device(device);
    d.and_then(|d| d.params.get(id).copied())
        .or_else(|| studio_device::default_of(&studio_synths::drummachine::INFO, id))
        .unwrap_or(0.0)
}

fn pattern_to_clip(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let (device, _) = drum_device(p, a, &[MACHINE])?;
    let track = p
        .tracks
        .iter()
        .find(|t| t.instrument.as_ref().is_some_and(|d| d.id == device))
        .map(|t| t.id)
        .ok_or("the drum machine must be a track's instrument to get a clip")?;
    let index = match args::opt_str(a, "pattern")? {
        Some(_) => pattern_arg(a)?,
        None => (param_of(p, device, "pattern").round().max(0.0) as usize).min(PATTERNS - 1),
    };
    let pat = stored_pattern(p, device, index);
    if !pat.has_hits() {
        return Err(format!(
            "pattern {} has no hits: program it with program_pattern first",
            NAMES[index]
        ));
    }
    let at = position_arg(a, "at", beats_per_bar(p.time_signature))?.unwrap_or(0.0);
    if !(at.is_finite() && at >= 0.0) {
        return Err(format!(
            "`at` is a position at or after the song start, got {at}"
        ));
    }
    let repeats = args::opt_u64(a, "repeats")?.unwrap_or(1);
    if !(1..=64).contains(&repeats) {
        return Err(format!("`repeats` is 1..64, got {repeats}"));
    }
    let seed = param_of(p, device, "seed").round().clamp(0.0, 999.0) as u32;
    let bpm = p.tempo_at(at);
    let mut patterns: [Pattern; PATTERNS] = Default::default();
    patterns[index] = pat.clone();
    let len = pat.beats() * repeats as f64;
    let gate = 0.5 * pat.step_beats();
    let mut notes = Vec::new();
    // The sequencer's own timeline: the same hits, flams and dice as it would play.
    pattern::triggers(&patterns, &[index as u8], index, seed, bpm, 0.0, len, |t| {
        let velocity = if t.gain > 1.0 { 1.0 } else { t.velocity };
        notes.push(NoteSpec {
            pitch: FIRST_NOTE + t.pad,
            start: t.at,
            length: gate,
            velocity,
        });
    });
    notes.sort_by(|x, y| x.start.total_cmp(&y.start).then(x.pitch.cmp(&y.pitch)));
    let count = notes.len();
    let name = args::opt_str(a, "name")?
        .map(str::to_string)
        .unwrap_or_else(|| format!("Pattern {}", NAMES[index]));
    let mut plan = Plan::new(ctx);
    let clip = plan.create(Command::AddMidiClip {
        track,
        start: at,
        length: len,
        name: Some(name.clone()),
    })?;
    plan.push(Command::AddNotes { clip, notes })?;
    let keep = args::bool_or(a, "keep_sequencer", false)?;
    if !keep {
        plan.push(Command::SetParam {
            device,
            param: "seq".into(),
            value: 0.0,
        })?;
    }
    plan.commit(ctx)?;
    let out = json!({
        "clip": clip,
        "name": name,
        "track": track,
        "pattern": NAMES[index].to_string(),
        "start": at,
        "length": len,
        "notes": count,
        "sequencer": if keep { "on" } else { "off (the clip plays the pattern now)" },
    });
    Ok(reply(ctx, out))
}

fn clip_to_pattern(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let clip_id = resolve::clip_arg(p, a, "clip")?;
    let clip = p.clip(clip_id).ok_or("no such clip")?;
    let ClipContent::Midi { notes } = &clip.content else {
        return Err(format!(
            "clip {clip_id} is audio; capture takes a MIDI clip"
        ));
    };
    let (device, _) = if args::has(a, "device") {
        drum_device(p, a, &[MACHINE])?
    } else {
        let d = p
            .track(clip.track)
            .and_then(|t| t.instrument.as_ref())
            .ok_or("the clip's track has no instrument: name a synth.drummachine as `device`")?;
        if d.kind != MACHINE {
            return Err(format!(
                "the clip's track plays {}; name a synth.drummachine as `device`",
                d.kind
            ));
        }
        (d.id, d.kind.clone())
    };
    let index = pattern_arg(a)?;
    let mut pat = Pattern::default();
    if let Some(r) = args::opt_str(a, "rate")? {
        pat.rate = RATES
            .iter()
            .position(|(n, _)| n.eq_ignore_ascii_case(r))
            .ok_or_else(|| format!("`rate` is one of 1/8 1/8t 1/16 1/16t 1/32 1/32t, got {r:?}"))?;
    }
    let step = pat.step_beats();
    pat.length = match args::opt_u64(a, "length")? {
        Some(n) if (1..=MAX_STEPS as u64).contains(&n) => n as usize,
        Some(n) => return Err(format!("`length` is 1..{MAX_STEPS} steps, got {n}")),
        None => ((clip.length / step).round() as usize).clamp(1, MAX_STEPS),
    };
    let (mut taken, mut outside) = (0, 0);
    for n in notes {
        let Some(pad) = n
            .pitch
            .checked_sub(FIRST_NOTE)
            .map(usize::from)
            .filter(|&p| p < PADS)
        else {
            outside += 1;
            continue;
        };
        let k = (n.start / step).round();
        if k < 0.0 || k as usize >= pat.length {
            outside += 1;
            continue;
        }
        let s = &mut pat.steps[pad][k as usize];
        let accent = n.velocity >= 0.9 || s.hit.accent();
        s.hit = match (s.hit, accent) {
            (Hit::Off, false) => Hit::Hit,
            (Hit::Off, true) => Hit::Accent,
            (_, false) => Hit::Flam,
            (_, true) => Hit::AccentFlam,
        };
        taken += 1;
    }
    if taken == 0 {
        return Err(format!(
            "clip {clip_id} has no drum notes (36..51) inside the pattern's {} steps",
            pat.length
        ));
    }
    let text = pattern::format(&pat);
    let key = format!("pattern.{}", NAMES[index]);
    let mut plan = Plan::new(ctx);
    plan.push(Command::SetDeviceData {
        device,
        key: key.clone(),
        value: text.clone(),
    })?;
    if args::bool_or(a, "select", true)? {
        plan.push(Command::SetParam {
            device,
            param: "pattern".into(),
            value: index as f32,
        })?;
    }
    plan.commit(ctx)?;
    let mut out = json!({
        "device": device,
        "pattern": NAMES[index].to_string(),
        "key": key,
        "text": text,
        "notes_taken": taken,
    });
    if outside > 0 {
        out["skipped"] = json!(outside);
        out["hint"] = json!("notes outside 36..51 or past the pattern's length were left out");
    }
    Ok(reply(ctx, out))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    fn machine() -> Studio {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Beat", "instrument": "synth.drummachine" }),
        );
        s
    }

    fn data(s: &Studio, key: &str) -> Option<String> {
        s.project().tracks[0]
            .instrument
            .as_ref()
            .unwrap()
            .data
            .get(key)
            .cloned()
    }

    #[test]
    fn programs_a_pattern_by_pad_names_and_arrays_and_undoes() {
        let mut s = machine();
        let v = s.ok(
            "program_pattern",
            json!({ "device": "Beat", "pattern": "B", "swing": 56, "steps": {
                "kick": "x...x...x...x...",
                "snare": [0, 0, 0, 0, { "accent": true }, 0, 0, 0],
                "closed_hat": "x.x.x.x.x.x.x.x5",
                "16": [{ "flam": true, "prob": 50 }],
            } }),
        );
        assert_eq!(v["pattern"], "B");
        assert_eq!(v["length"], 16);
        assert_eq!(v["hits"]["1"], 4);
        assert_eq!(v["hits"]["3"], 1);
        let text = data(&s, "pattern.B").unwrap();
        assert!(text.contains("swing=56"), "{text}");
        assert!(text.contains("\n1:x...x...x...x..."), "{text}");
        assert!(text.contains("\n3:....X..........."), "{text}");
        assert!(text.contains("\n16:f..............."), "{text}");
        assert!(text.contains("\n16%:5..............."), "{text}");
        let instrument = s.project().tracks[0].instrument.clone().unwrap();
        assert_eq!(instrument.params.get("pattern"), Some(&1.0));
        // Merge keeps the other pads; a fresh pattern drops them.
        s.ok(
            "program_pattern",
            json!({ "device": "Beat", "pattern": "B", "merge": true, "steps": { "clap": "....x..." } }),
        );
        let text = data(&s, "pattern.B").unwrap();
        assert!(
            text.contains("\n1:x...") && text.contains("\n4:....x..."),
            "{text}"
        );
        s.ok("undo", json!({}));
        s.ok("undo", json!({}));
        assert_eq!(data(&s, "pattern.B"), None);
    }

    #[test]
    fn bad_patterns_are_refused_and_change_nothing() {
        let mut s = machine();
        s.ok(
            "create_track",
            json!({ "name": "Keys", "instrument": "synth.basic" }),
        );
        let before = s.project().clone();
        for bad in [
            json!({ "device": "Keys", "steps": { "kick": "x..." } }),
            json!({ "device": "Beat", "pattern": "Z", "steps": { "kick": "x" } }),
            json!({ "device": "Beat", "steps": { "cowbell2": "x" } }),
            json!({ "device": "Beat", "steps": { "17": "x" } }),
            json!({ "device": "Beat", "steps": { "kick": "xyz" } }),
            json!({ "device": "Beat", "steps": { "kick": [2] } }),
            json!({ "device": "Beat", "steps": { "kick": [{ "prob": 150 }] } }),
            json!({ "device": "Beat", "steps": { "kick": "x" }, "swing": 90 }),
            json!({ "device": "Beat", "steps": { "kick": "x" }, "rate": "1/4" }),
            json!({ "device": "Beat", "length": 65 }),
            json!({ "device": "Beat", "text": "1:x; tempo=3" }),
        ] {
            assert!(s.call("program_pattern", bad.clone()).is_err(), "{bad}");
        }
        assert!(s
            .call(
                "set_pattern_chain",
                json!({ "device": "Beat", "chain": "A Q" })
            )
            .is_err());
        assert!(s
            .call(
                "load_kit",
                json!({ "device": "Beat", "pads": { "kick": "nope.wav" } })
            )
            .is_err());
        assert!(s
            .call("load_kit", json!({ "device": "Keys", "folder": "x" }))
            .is_err());
        assert_eq!(s.project(), &before);
    }

    #[test]
    fn a_chain_is_stored_and_measured() {
        let mut s = machine();
        s.ok(
            "program_pattern",
            json!({ "device": "Beat", "pattern": "A", "steps": { "kick": "x..." } }),
        );
        s.ok(
            "program_pattern",
            json!({ "device": "Beat", "pattern": "B", "length": 16, "steps": { "kick": "x.x." } }),
        );
        let v = s.ok(
            "set_pattern_chain",
            json!({ "device": "Beat", "chain": ["A", "a", "B", "C"] }),
        );
        assert_eq!(data(&s, "chain").as_deref(), Some("A A B C"));
        // A: 4 steps (1 beat) twice, B: 16 steps, C: empty (16 steps).
        assert_eq!(v["beats"], 10.0);
        assert!(v["hint"].as_str().unwrap().contains('C'));
        s.ok(
            "set_pattern_chain",
            json!({ "device": "Beat", "chain": "" }),
        );
        assert_eq!(data(&s, "chain"), None);
    }

    #[test]
    fn a_kit_loads_samples_and_sources_onto_pads_in_one_step() {
        let mut s = machine();
        let v = s.ok(
            "load_kit",
            json!({ "device": "Beat", "pads": {
                "kick": "factory:boom", "snare": "909 Snare", "ride": "",
            } }),
        );
        assert_eq!(v["pads"]["3"], "909 Snare");
        assert_eq!(data(&s, "pad.1").as_deref(), Some("factory:boom"));
        let params = s.project().tracks[0].instrument.clone().unwrap().params;
        assert_eq!(params.get("p3_source"), Some(&28.0));
        s.ok("undo", json!({}));
        assert_eq!(data(&s, "pad.1"), None);

        // The drum sampler takes samples on its pads too, but has no synth sources.
        s.ok(
            "create_track",
            json!({ "name": "Kit", "instrument": "synth.drumsampler" }),
        );
        s.ok(
            "load_kit",
            json!({ "device": "Kit", "pads": { "clap": "factory:clap" } }),
        );
        assert!(s
            .call(
                "load_kit",
                json!({ "device": "Kit", "pads": { "clap": "909 Clap" } })
            )
            .is_err());
    }

    #[test]
    fn a_pattern_becomes_a_clip_and_a_clip_becomes_a_pattern() {
        let mut s = machine();
        s.ok(
            "program_pattern",
            json!({ "device": "Beat", "swing": 60, "steps": {
                "kick": "x...x...x...x...", "snare": "....X.......f...",
                "closed_hat": [{ "prob": 0 }, 0, { "prob": 0 }],
            } }),
        );
        let v = s.ok(
            "pattern_to_clip",
            json!({ "device": "Beat", "repeats": 2, "at": "2.1" }),
        );
        // Per pass: 4 kicks, an accent, a flam (two notes); the 0 % hats never play.
        assert_eq!(v["notes"], 14);
        assert_eq!(v["start"], 4.0);
        assert_eq!(v["length"], 8.0);
        let p = s.project();
        let clip = p.clips.iter().find(|c| c.track == p.tracks[0].id).unwrap();
        let studio_core::ClipContent::Midi { notes } = &clip.content else {
            panic!()
        };
        let snare: Vec<(f64, f32)> = notes
            .iter()
            .filter(|n| n.pitch == 38)
            .map(|n| (n.start, n.velocity))
            .collect();
        assert_eq!(snare[0], (1.0, 1.0), "the accent at full velocity");
        // The flam on step 13 (even, so not swung): a soft grace note then the hit.
        assert_eq!(snare[1].0, 3.0);
        assert!(snare[2].0 > 3.0 && snare[2].1 > snare[1].1, "{snare:?}");
        let instrument = s.project().tracks[0].instrument.clone().unwrap();
        assert_eq!(
            instrument.params.get("seq"),
            Some(&0.0),
            "the clip plays it now"
        );

        // Back into pattern C: the same steps (the swing is not a step, it is undone).
        let c = clip.id;
        let v = s.ok(
            "clip_to_pattern",
            json!({ "clip": c, "pattern": "C", "length": 16 }),
        );
        let text = v["text"].as_str().unwrap();
        assert!(text.contains("\n1:x...x...x...x..."), "{text}");
        assert!(text.contains("\n3:....X.......f..."), "{text}");
        s.ok("undo", json!({}));
        s.ok("undo", json!({}));
        assert!(s.project().clips.is_empty());
        assert!(
            s.call(
                "pattern_to_clip",
                json!({ "device": "Beat", "pattern": "D" })
            )
            .is_err(),
            "an empty pattern"
        );
    }
}
