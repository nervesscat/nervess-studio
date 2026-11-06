//! DX7 SysEx: list the voices in a cartridge or single-voice dump and load one into a
//! `synth.dx` as one undoable parameter change.

use crate::plan::{reply, Plan};
use crate::{args, resolve, Ctx, Tool};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use studio_core::{Command, Source};
use studio_synths::dx::{self, sysex};

pub fn tools() -> Vec<Tool> {
    vec![Tool {
        name: "load_dx_sysex",
        description: "Read a Yamaha DX7 SysEx file (.syx: a 32-voice cartridge bank or a single voice). Without `device`, lists the voice names. With `device` (a synth.dx; \"Track\" means its instrument), loads `voice` (1-based number or name, default 1) into it as one undoable step: every parameter reset to its default, then the voice's values.",
        input_schema: || json!({ "type": "object", "properties": {
            "path": { "type": "string", "description": "Path of the .syx file" },
            "device": { "type": ["integer", "string"], "description": "A synth.dx device id or path (\"Keys\")" },
            "voice": { "type": ["integer", "string"], "description": "1-based voice number or (part of) its name" },
        }, "required": ["path"] }),
        call: load_dx_sysex,
    }]
}

fn load_dx_sysex(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let path = args::str(a, "path")?;
    let bytes = std::fs::read(path).map_err(|e| format!("cannot read {path}: {e}"))?;
    let voices = sysex::parse(&bytes).map_err(|e| format!("{path}: {e}"))?;
    let names: Vec<&str> = voices.iter().map(|v| v.name.as_str()).collect();
    if !args::has(a, "device") {
        return Ok(json!({ "path": path, "voices": names }));
    }
    let p = ctx.session.project();
    let id = resolve::device_arg(p, a, "device")?;
    let kind = &p.device(id).unwrap().kind;
    if kind != dx::INFO.kind {
        return Err(format!(
            "device {id} is {kind}; DX7 voices load into {}",
            dx::INFO.kind
        ));
    }
    let index = pick_voice(&names, a.get("voice"))?;
    let voice = &voices[index];
    let mut params: BTreeMap<String, f32> = dx::INFO
        .params
        .iter()
        .map(|p| (p.id.to_string(), p.default))
        .collect();
    for &(k, v) in &voice.params {
        params.insert(k.to_string(), v);
    }
    let mut plan = Plan::new(ctx);
    plan.push(Command::SetParams { device: id, params })?;
    plan.commit(ctx)?;
    let actor = ctx.actor.clone();
    ctx.session.note_event(
        &actor,
        Source::Mcp,
        "preset_load",
        json!({ "device": id, "kind": dx::INFO.kind, "preset": voice.name, "sysex": path }),
    );
    Ok(reply(
        ctx,
        json!({ "device": id, "voice": index + 1, "name": voice.name, "voices": names.len() }),
    ))
}

/// 0-based index of the voice `v` names: a 1-based number, an exact name or a unique part of one.
fn pick_voice(names: &[&str], v: Option<&Value>) -> Result<usize, String> {
    let list = || names.join(", ");
    match v {
        None | Some(Value::Null) => Ok(0),
        Some(Value::Number(n)) => match n.as_u64() {
            Some(k) if k >= 1 && (k as usize) <= names.len() => Ok(k as usize - 1),
            _ => Err(format!("`voice` is 1..{}, got {n}", names.len())),
        },
        Some(Value::String(s)) => {
            let q = s.trim().to_ascii_lowercase();
            if let Some(i) = names.iter().position(|n| n.to_ascii_lowercase() == q) {
                return Ok(i);
            }
            let hits: Vec<usize> = (0..names.len())
                .filter(|&i| names[i].to_ascii_lowercase().contains(&q))
                .collect();
            match hits[..] {
                [i] => Ok(i),
                [] => Err(format!("no voice matches {s:?}; voices: {}", list())),
                _ => Err(format!(
                    "{s:?} matches {}; be more specific",
                    hits.iter()
                        .map(|&i| names[i])
                        .collect::<Vec<_>>()
                        .join(", ")
                )),
            }
        }
        Some(other) => Err(format!("`voice` must be a number or a name, got {other}")),
    }
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    /// A 32-voice bank: voice i is named "VOICE i" with algorithm i and OP1 at level 90.
    fn bank() -> Vec<u8> {
        let mut syx = vec![0xF0, 0x43, 0x00, 0x09, 0x20, 0x00];
        for i in 0..32u8 {
            let mut v = [0u8; 128];
            let op1 = &mut v[5 * 17..6 * 17];
            op1[..4].copy_from_slice(&[99, 50, 40, 60]);
            op1[4..8].copy_from_slice(&[99, 80, 70, 0]);
            op1[12] = 7 << 3;
            op1[14] = 90;
            op1[15] = 1 << 1;
            v[110] = i;
            v[117] = 24;
            let name = format!("VOICE {i:<4}");
            v[118..128].copy_from_slice(name.as_bytes());
            syx.extend_from_slice(&v);
        }
        syx.extend_from_slice(&[0x00, 0xF7]);
        syx
    }

    #[test]
    fn lists_and_loads_a_bank_voice_in_one_undo_step() {
        let mut s = Studio::new();
        std::fs::create_dir_all(&s.data_dir).unwrap();
        let path = s.data_dir.join("bank.syx");
        std::fs::write(&path, bank()).unwrap();
        let path = path.to_str().unwrap();

        let v = s.ok("load_dx_sysex", json!({ "path": path }));
        assert_eq!(v["voices"].as_array().unwrap().len(), 32);
        assert_eq!(v["voices"][7], "VOICE 7");

        s.ok(
            "create_track",
            json!({ "name": "Keys", "instrument": "synth.dx" }),
        );
        s.ok(
            "set_params",
            json!({ "device": "Keys", "params": { "gain": -6 } }),
        );
        let v = s.ok(
            "load_dx_sysex",
            json!({ "path": path, "device": "Keys", "voice": "voice 12" }),
        );
        assert_eq!(v["voice"], 13);
        let dev = || s.project().tracks[0].instrument.clone().unwrap();
        let d = dev();
        assert_eq!(d.params["algorithm"], 12.0);
        assert_eq!(d.params["op1_level"], 90.0);
        assert_eq!(d.params["gain"], 0.0, "parameters outside the voice reset");
        s.ok("undo", json!({}));
        assert_eq!(
            s.project().tracks[0].instrument.as_ref().unwrap().params["gain"],
            -6.0
        );

        let v = s.ok(
            "load_dx_sysex",
            json!({ "path": path, "device": "Keys", "voice": 3 }),
        );
        assert_eq!(v["name"], "VOICE 2");
        assert!(s
            .call(
                "load_dx_sysex",
                json!({ "path": path, "device": "Keys", "voice": 33 })
            )
            .is_err());
        assert!(
            s.call(
                "load_dx_sysex",
                json!({ "path": path, "device": "Keys", "voice": "VOICE 1" })
            )
            .is_ok(),
            "an exact name wins over partial matches"
        );

        s.ok(
            "create_track",
            json!({ "name": "Bass", "instrument": "synth.mono" }),
        );
        let e = s
            .call("load_dx_sysex", json!({ "path": path, "device": "Bass" }))
            .unwrap_err();
        assert!(e.contains("synth.dx"), "{e}");
        let _ = std::fs::remove_dir_all(&s.data_dir);
    }
}
