//! Sample-based instruments: load a WAV file or a factory sample into a sampler's slot (checked
//! by decoding it first), and list the factory samples.

use crate::notation::pitch_value;
use crate::plan::{reply, Plan};
use crate::{args, resolve, Ctx, Tool};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use studio_core::Command;
use studio_synths::factory::{self, Kind};
use studio_synths::sampler::load_source;

/// The instruments that take samples through their data keys.
const SAMPLE_KINDS: &[&str] = &[
    "synth.sampler",
    "synth.drumsampler",
    "synth.drummachine",
    "synth.slicer",
];

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "load_sample",
            description: "Load a sample into a sample-based instrument (synth.sampler, synth.drumsampler, synth.drummachine, synth.slicer), checked by decoding it first. `path` is a WAV or FLAC file (absolute, or relative to the data directory) or \"factory:<name>\" (see list_factory_samples). `slot`: \"sample\" (default; the sampler's single sample), \"zone.<name>\" (a key/velocity zone: `root` key, `lo`..`hi` keys, optional `vel_lo`..`vel_hi`), \"folder\" (a directory of WAVs named by note, e.g. piano_C4.wav) or \"pad.1\"..\"pad.16\" (drum sampler pads; \"kit\" loads a folder of hits onto them). The slicer takes one loop on \"sample\" and chops it into slices on notes 36 up (set its cuts exactly with set_device_data key \"slices\"). One undoable step; returns the sample's length, rate, channels and the file's root key and loop, if any.",
            input_schema: || json!({ "type": "object", "properties": {
                "device": { "type": ["integer", "string"], "description": "Device id, or a track name for its instrument" },
                "path": { "type": "string", "description": "WAV or FLAC path, a folder (slot \"folder\"), or \"factory:<name>\"" },
                "slot": { "type": "string", "description": "\"sample\", \"zone.<name>\", \"folder\", \"pad.<1-16>\" or \"kit\"" },
                "root": { "type": ["integer", "string"], "description": "Zone root key (MIDI number or name like C4); default the file's, else 60" },
                "lo": { "type": ["integer", "string"], "description": "Zone lowest key; default 0" },
                "hi": { "type": ["integer", "string"], "description": "Zone highest key; default 127" },
                "vel_lo": { "type": "integer", "minimum": 0, "maximum": 127 },
                "vel_hi": { "type": "integer", "minimum": 0, "maximum": 127 },
            }, "required": ["device", "path"] }),
            call: load_sample,
        },
        Tool {
            name: "list_factory_samples",
            description: "The built-in factory samples (synthesised, no files needed): name, label and kind (\"tonal\" for the sampler, \"drum\" for pads). Use one as a path, \"factory:<name>\", in load_sample; synth.sampler's `builtin` param also picks a tonal one.",
            input_schema: || json!({ "type": "object", "properties": {
                "kind": { "type": "string", "enum": ["tonal", "drum"] },
            } }),
            call: list_factory_samples,
        },
    ]
}

fn kind_name(k: Kind) -> &'static str {
    match k {
        Kind::Tonal => "tonal",
        Kind::Drum => "drum",
    }
}

fn list_factory_samples(_: &mut Ctx, a: &Value) -> Result<Value, String> {
    let kind = match args::opt_str(a, "kind")? {
        None => None,
        Some("tonal") => Some(Kind::Tonal),
        Some("drum") => Some(Kind::Drum),
        Some(k) => return Err(format!("`kind` is \"tonal\" or \"drum\", got {k:?}")),
    };
    let list: Vec<Value> = factory::SAMPLES
        .iter()
        .filter(|s| kind.is_none_or(|k| s.kind == k))
        .map(|s| json!({ "name": s.name, "label": s.label, "kind": kind_name(s.kind) }))
        .collect();
    Ok(json!({
        "samples": list,
        "hint": "Load one with load_sample{device, path: \"factory:<name>\"}; synth.sampler's `builtin` param also selects a tonal factory sample when no sample is loaded.",
    }))
}

/// A path argument: absolute as given, else under the data directory.
fn resolve_path(ctx: &Ctx, p: &str) -> Result<PathBuf, String> {
    let p = p.trim();
    if p.is_empty() {
        return Err("an empty path".into());
    }
    let p = Path::new(p);
    Ok(if p.is_absolute() {
        p.to_path_buf()
    } else {
        let data = std::path::absolute(&ctx.data_dir).unwrap_or_else(|_| ctx.data_dir.clone());
        data.join(p)
    })
}

fn key_arg(a: &Value, key: &str, default: u8) -> Result<u8, String> {
    match a.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(v) => pitch_value(v).map_err(|e| format!("`{key}`: {e}")),
    }
}

fn vel_arg(a: &Value, key: &str) -> Result<Option<u8>, String> {
    match args::opt_u64(a, key)? {
        None => Ok(None),
        Some(v) if v <= 127 => Ok(Some(v as u8)),
        Some(v) => Err(format!("`{key}` is 0..127, got {v}")),
    }
}

fn load_sample(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let p = ctx.session.project();
    let device = resolve::device_arg(p, a, "device")?;
    let kind = p.device(device).unwrap().kind.clone();
    if !SAMPLE_KINDS.contains(&kind.as_str()) {
        return Err(format!(
            "device {device} is {kind}, which takes no samples (sample-based: {})",
            SAMPLE_KINDS.join(", ")
        ));
    }
    let slot = args::opt_str(a, "slot")?.unwrap_or("sample").trim();
    let drums = kind == "synth.drumsampler" || kind == "synth.drummachine";
    if kind == "synth.slicer" && slot != "sample" {
        return Err(format!(
            "{kind} takes one loop, on slot \"sample\"; got {slot:?}"
        ));
    }
    let pad = slot
        .strip_prefix("pad.")
        .map(|n| n.parse::<u8>().ok().filter(|n| (1..=16).contains(n)));
    match (slot, pad) {
        (_, Some(None)) => return Err(format!("pads are pad.1..pad.16, got {slot:?}")),
        (_, Some(Some(_))) if !drums => {
            return Err(format!(
                "{kind} has no pads; use slot \"sample\" or \"zone.<name>\""
            ))
        }
        (_, Some(Some(_))) => {}
        ("kit", _) if drums => {}
        _ if drums => {
            return Err(format!(
                "{kind} takes samples on pad.1..pad.16, or a folder as \"kit\""
            ))
        }
        ("sample" | "folder", _) => {}
        (z, _) if z.strip_prefix("zone.").is_some_and(|n| !n.is_empty()) => {}
        _ => {
            return Err(format!(
                "`slot` is \"sample\", \"zone.<name>\", \"folder\" or \"pad.<1-16>\", got {slot:?}"
            ))
        }
    }

    // The source as stored: factory names as given, files as absolute paths.
    let raw = args::str(a, "path")?;
    let source = match factory::parse(raw) {
        Some(name) => format!("factory:{name}"),
        None => resolve_path(ctx, raw)?.to_string_lossy().into_owned(),
    };

    let (value, info) = if slot == "folder" || slot == "kit" {
        if factory::parse(raw).is_some() {
            return Err("a folder slot takes a directory, not a factory sample".into());
        }
        let dir = Path::new(&source);
        if !dir.is_dir() {
            return Err(format!("{} is not a directory", dir.display()));
        }
        let wavs = std::fs::read_dir(dir)
            .map_err(|e| e.to_string())?
            .filter_map(|e| e.ok())
            .filter(|e| studio_synths::sampler::is_audio_file(&e.path()))
            .count();
        if wavs == 0 {
            return Err(format!("{} holds no .wav or .flac files", dir.display()));
        }
        (source.clone(), json!({ "wav_files": wavs }))
    } else {
        let buf = load_source(&source).map_err(|e| format!("cannot load {raw}: {e}"))?;
        let frames = buf.len();
        let info = json!({
            "frames": frames,
            "seconds": frames as f64 / buf.rate.max(1.0) as f64,
            "sample_rate": buf.rate,
            "channels": if buf.right.is_empty() { 1 } else { 2 },
            "root": buf.file_root,
            "loop": buf.file_loop.map(|(s, e)| json!([s, e])),
        });
        let value = if slot.starts_with("zone.") {
            let root = key_arg(a, "root", buf.file_root.unwrap_or(60))?;
            let lo = key_arg(a, "lo", 0)?;
            let hi = key_arg(a, "hi", 127)?;
            if lo > hi {
                return Err(format!("zone keys run lo..hi, got {lo}..{hi}"));
            }
            match (vel_arg(a, "vel_lo")?, vel_arg(a, "vel_hi")?) {
                (None, None) => format!("{root} {lo} {hi} {source}"),
                (vl, vh) => {
                    let (vl, vh) = (vl.unwrap_or(0), vh.unwrap_or(127));
                    if vl > vh {
                        return Err(format!(
                            "zone velocities run vel_lo..vel_hi, got {vl}..{vh}"
                        ));
                    }
                    format!("{root} {lo} {hi} {vl} {vh} {source}")
                }
            }
        } else {
            source.clone()
        };
        (value, info)
    };

    let key = slot.to_string();
    let mut plan = Plan::new(ctx);
    plan.push(Command::SetDeviceData {
        device,
        key: key.clone(),
        value: value.clone(),
    })?;
    plan.commit(ctx)?;
    let mut out = json!({ "device": device, "key": key, "value": value });
    if let (Some(o), Some(i)) = (out.as_object_mut(), info.as_object()) {
        o.extend(i.clone());
    }
    Ok(reply(ctx, out))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;
    use std::path::Path;

    /// A 16-bit mono 48 kHz WAV of `frames` frames of a ramp.
    fn write_wav(path: &Path, frames: u32) {
        let data_len = frames * 2;
        let mut b = Vec::new();
        b.extend_from_slice(b"RIFF");
        b.extend_from_slice(&(36 + data_len).to_le_bytes());
        b.extend_from_slice(b"WAVEfmt ");
        b.extend_from_slice(&16u32.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes()); // PCM
        b.extend_from_slice(&1u16.to_le_bytes()); // mono
        b.extend_from_slice(&48_000u32.to_le_bytes());
        b.extend_from_slice(&96_000u32.to_le_bytes());
        b.extend_from_slice(&2u16.to_le_bytes());
        b.extend_from_slice(&16u16.to_le_bytes());
        b.extend_from_slice(b"data");
        b.extend_from_slice(&data_len.to_le_bytes());
        for i in 0..frames {
            b.extend_from_slice(&((i % 1000) as i16 * 20).to_le_bytes());
        }
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b).unwrap();
    }

    fn sampler() -> Studio {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Keys", "instrument": "synth.sampler" }),
        );
        s
    }

    fn data(s: &Studio) -> std::collections::BTreeMap<String, String> {
        s.project().tracks[0]
            .instrument
            .as_ref()
            .unwrap()
            .data
            .clone()
    }

    #[test]
    fn loads_a_wav_relative_to_the_data_dir_and_undoes() {
        let mut s = sampler();
        write_wav(&s.data_dir.join("samples/ramp.wav"), 4_800);
        let v = s.ok(
            "load_sample",
            json!({ "device": "Keys", "path": "samples/ramp.wav" }),
        );
        assert_eq!(v["key"], "sample");
        assert_eq!(v["frames"], 4_800);
        assert_eq!(v["channels"], 1);
        assert!((v["seconds"].as_f64().unwrap() - 0.1).abs() < 1e-6);
        let stored = &data(&s)["sample"];
        assert!(Path::new(stored).is_absolute() && stored.ends_with("ramp.wav"));

        let z = s.ok(
            "load_sample",
            json!({ "device": "Keys", "path": "samples/ramp.wav", "slot": "zone.low",
                    "root": "C3", "lo": 0, "hi": 59, "vel_lo": 0, "vel_hi": 100 }),
        );
        let zone = z["value"].as_str().unwrap();
        let file = zone.strip_prefix("48 0 59 0 100 ").unwrap();
        assert!(Path::new(file).is_absolute(), "{zone}");
        s.ok("undo", json!({}));
        s.ok("undo", json!({}));
        assert!(data(&s).is_empty());
    }

    #[test]
    fn bad_sources_are_refused_and_change_nothing() {
        let mut s = sampler();
        let before = s.project().clone();
        let rev = s.session.revision();
        for (path, slot) in [
            ("nope.wav", "sample"),
            ("factory:no-such-sample", "sample"),
            ("factory:tone", "pad.3"),
            ("factory:tone", "zone."),
            ("missing-dir", "folder"),
        ] {
            assert!(s
                .call(
                    "load_sample",
                    json!({ "device": "Keys", "path": path, "slot": slot })
                )
                .is_err());
        }
        std::fs::create_dir_all(&s.data_dir).unwrap();
        std::fs::write(s.data_dir.join("junk.wav"), b"not a wav").unwrap();
        assert!(s
            .call(
                "load_sample",
                json!({ "device": "Keys", "path": "junk.wav" })
            )
            .is_err());
        assert_eq!(s.project(), &before);
        assert_eq!(s.session.revision(), rev);
    }

    #[test]
    fn the_slicer_takes_a_loop_on_sample_only() {
        let mut s = Studio::new();
        s.ok(
            "create_track",
            json!({ "name": "Chops", "instrument": "synth.slicer" }),
        );
        write_wav(&s.data_dir.join("loop.wav"), 9_600);
        let v = s.ok(
            "load_sample",
            json!({ "device": "Chops", "path": "loop.wav" }),
        );
        assert_eq!(v["key"], "sample");
        assert_eq!(v["frames"], 9_600);
        assert!(s
            .call(
                "load_sample",
                json!({ "device": "Chops", "path": "loop.wav", "slot": "zone.a" })
            )
            .is_err());
    }

    #[test]
    fn factory_samples_list_and_load() {
        let mut s = sampler();
        let list = s.ok("list_factory_samples", json!({ "kind": "tonal" }));
        let samples = list["samples"].as_array().unwrap();
        assert!(!samples.is_empty() && samples.iter().all(|x| x["kind"] == "tonal"));
        let name = samples[0]["name"].as_str().unwrap();
        let v = s.ok(
            "load_sample",
            json!({ "device": "Keys", "path": format!("factory:{name}") }),
        );
        assert!(v["frames"].as_u64().unwrap() > 0);
        assert_eq!(data(&s)["sample"], format!("factory:{name}"));

        let drums = s.ok("list_factory_samples", json!({ "kind": "drum" }));
        let hit = drums["samples"][0]["name"].as_str().unwrap().to_string();
        s.ok(
            "create_track",
            json!({ "name": "Kit", "instrument": "synth.drumsampler" }),
        );
        let path = format!("factory:{hit}");
        let v = s.ok(
            "load_sample",
            json!({ "device": "Kit", "path": &path, "slot": "pad.2" }),
        );
        assert_eq!(v["key"], "pad.2");
        assert!(s
            .call("load_sample", json!({ "device": "Kit", "path": &path }))
            .is_err());
        assert!(s
            .call(
                "load_sample",
                json!({ "device": "Keys", "path": "x", "slot": "kit" })
            )
            .is_err());
    }
}
