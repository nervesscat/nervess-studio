//! `nervess doctor`: what this install sees: version, data folder and action log, audio
//! output, plugin folders, the built UI and the device catalogue, with anything that needs
//! attention listed as a problem.

use serde_json::{json, Value};
use std::fmt::Write;
use std::path::Path;

fn file_size(p: &Path) -> Option<u64> {
    std::fs::metadata(p).ok().map(|m| m.len())
}

#[cfg(feature = "audio")]
fn audio() -> Value {
    let hosts = studio_engine::output::hosts();
    let mut v = match studio_engine::AudioEngine::start() {
        Ok(e) => {
            json!({ "ok": true, "host": e.info().host, "device": e.info().device,
            "sample_rate": e.info().sample_rate, "channels": e.info().channels })
        }
        Err(e) => json!({ "ok": false, "error": e.to_string() }),
    };
    v["hosts"] = json!(hosts);
    v
}

/// One line for the audio APIs: "alsa (default), jack (not running)".
fn hosts_line(hosts: &Value) -> String {
    hosts
        .as_array()
        .into_iter()
        .flatten()
        .map(|h| {
            let id = h["id"].as_str().unwrap_or("?");
            match (h["default"] == true, h["available"] == true) {
                (true, _) => format!("{id} (default)"),
                (false, true) => id.to_string(),
                (false, false) => format!("{id} (not running)"),
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(not(feature = "audio"))]
fn audio() -> Value {
    json!({ "ok": false, "error": "built without the audio feature" })
}

pub fn report(data: &Path, check_audio: bool) -> Value {
    let mut problems: Vec<String> = Vec::new();
    let log = data.join("actions.jsonl");
    let data_ok = std::fs::create_dir_all(data).is_ok() && {
        let probe = data.join(".nervess-doctor");
        let ok = std::fs::write(&probe, b"").is_ok();
        let _ = std::fs::remove_file(&probe);
        ok
    };
    if !data_ok {
        problems.push(format!(
            "the data folder {} is not writable",
            data.display()
        ));
    }
    let paused = studio_log::privacy::is_paused(&log);
    if paused {
        problems.push("action logging is paused (agents learn nothing from this session)".into());
    }

    let audio = if check_audio {
        let a = audio();
        if a["ok"] != true {
            problems.push(format!(
                "no audio output ({}): play and the studio use a silent clock",
                a["error"].as_str().unwrap_or("?")
            ));
        }
        a
    } else {
        json!({ "checked": false })
    };

    let plugins: Vec<Value> = studio_host::Format::ALL
        .iter()
        .map(|&f| {
            let dirs = studio_host::scan::search_paths(f);
            let found = studio_host::scan::find_plugin_files(f, &dirs);
            json!({
                "format": format!("{f:?}").to_ascii_lowercase(),
                "folders": dirs.iter().map(|d| json!({ "path": d, "exists": d.is_dir() })).collect::<Vec<_>>(),
                "files": found.len(),
            })
        })
        .collect();

    let ui = studio_server::routes::ui::find_ui_dir(None);
    let embedded = studio_server::routes::ui::embedded();
    if ui.is_none() && !embedded {
        problems
            .push("the UI is not built (cd ui && pnpm build), so the server serves no UI".into());
    }

    let infos = studio_engine::device_infos();
    let instruments = infos
        .iter()
        .filter(|i| i.role == studio_device::DeviceRole::Instrument)
        .count();
    let presets: usize = infos
        .iter()
        .map(|i| studio_mcp::catalog::presets(i.kind).len())
        .sum();

    json!({
        "version": env!("CARGO_PKG_VERSION"),
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "data": {
            "path": data,
            "writable": data_ok,
            "action_log_bytes": file_size(&log),
            "logging_paused": paused,
            "recent_projects": studio_files::project::recent(data).len(),
            "autosaves": studio_files::project::autosaves(data).len(),
        },
        "audio": audio,
        "plugins": plugins,
        "ui": { "dir": ui, "embedded": embedded },
        "devices": {
            "instruments": instruments,
            "effects": infos.len() - instruments,
            "presets": presets,
        },
        "mcp_tools": studio_mcp::tools::all().len(),
        "problems": problems,
    })
}

pub fn markdown(r: &Value) -> String {
    let mut s = String::new();
    let _ = writeln!(
        s,
        "nervess {} on {}/{}\n",
        r["version"].as_str().unwrap_or("?"),
        r["os"].as_str().unwrap_or("?"),
        r["arch"].as_str().unwrap_or("?")
    );
    let d = &r["data"];
    let _ = writeln!(
        s,
        "- Data: {} ({}), action log {} bytes{}, {} recent projects, {} autosaves",
        d["path"].as_str().unwrap_or("?"),
        if d["writable"] == true {
            "writable"
        } else {
            "NOT writable"
        },
        d["action_log_bytes"].as_u64().unwrap_or(0),
        if d["logging_paused"] == true {
            " (paused)"
        } else {
            ""
        },
        d["recent_projects"],
        d["autosaves"]
    );
    let a = &r["audio"];
    let audio = if a["checked"] == false {
        "not checked".to_string()
    } else if a["ok"] == true {
        format!(
            "{} at {} Hz via {}",
            a["device"].as_str().unwrap_or("?"),
            a["sample_rate"],
            a["host"].as_str().unwrap_or("?")
        )
    } else {
        format!("none ({})", a["error"].as_str().unwrap_or("?"))
    };
    let _ = writeln!(s, "- Audio: {audio}");
    if a["hosts"].is_array() {
        let _ = writeln!(s, "- Audio APIs: {}", hosts_line(&a["hosts"]));
    }
    for p in r["plugins"].as_array().into_iter().flatten() {
        let folders: Vec<String> = p["folders"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|f| f["exists"] == true)
            .filter_map(|f| f["path"].as_str().map(String::from))
            .collect();
        let _ = writeln!(
            s,
            "- {} plugins: {} files in {}",
            p["format"].as_str().unwrap_or("?").to_ascii_uppercase(),
            p["files"],
            if folders.is_empty() {
                "no folders found".into()
            } else {
                folders.join(", ")
            }
        );
    }
    let ui = &r["ui"];
    let _ = writeln!(
        s,
        "- UI: {}",
        match ui["dir"].as_str() {
            Some(d) => d.to_string(),
            None if ui["embedded"] == true => "embedded".into(),
            None => "not built".into(),
        }
    );
    let dv = &r["devices"];
    let _ = writeln!(
        s,
        "- Devices: {} instruments, {} effects, {} presets; {} MCP tools",
        dv["instruments"], dv["effects"], dv["presets"], r["mcp_tools"]
    );
    let problems = r["problems"].as_array().cloned().unwrap_or_default();
    if problems.is_empty() {
        s.push_str("\nNo problems found.\n");
    } else {
        s.push_str("\nProblems:\n");
        for p in problems {
            let _ = writeln!(s, "- {}", p.as_str().unwrap_or("?"));
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_apis_read_as_one_line() {
        let hosts = json!([
            { "id": "alsa", "available": true, "default": true },
            { "id": "jack", "available": false, "default": false },
        ]);
        assert_eq!(hosts_line(&hosts), "alsa (default), jack (not running)");
    }
}
