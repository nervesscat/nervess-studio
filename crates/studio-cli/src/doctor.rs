//! `nervess doctor`: what this install sees: version, data folder and action log, audio
//! output, plugin folders, the built UI and the device catalogue, with anything that needs
//! attention listed as a problem.
//!
//! Each check has a stable id ([`CHECKS`]); `docs/manual/troubleshooting.md` has a section for
//! each, anchored `doctor-<id>`, and every problem points there (a test keeps the two in step).

use serde_json::{json, Value};
use std::fmt::Write;
use std::path::Path;

/// The page that explains every check and how to fix what it finds.
pub const TROUBLESHOOTING: &str = "docs/manual/troubleshooting.md";

/// Every check `nervess doctor` makes: its stable id and what it looks at.
pub const CHECKS: &[(&str, &str)] = &[
    ("data-folder", "the data folder exists and is writable"),
    ("action-logging", "the action log is not paused"),
    (
        "audio-output",
        "the default audio output opens, and which outputs there are",
    ),
    (
        "plugin-folders",
        "the CLAP and VST3 folders and the plugin files in them",
    ),
    ("ui", "a built UI the studio can serve"),
    (
        "devices",
        "the built-in instruments, effects, presets and MCP tools",
    ),
];

/// Where the troubleshooting page explains a check.
pub fn see(id: &str) -> String {
    debug_assert!(CHECKS.iter().any(|(c, _)| *c == id), "unknown check {id}");
    format!("{TROUBLESHOOTING}#doctor-{id}")
}

fn file_size(p: &Path) -> Option<u64> {
    std::fs::metadata(p).ok().map(|m| m.len())
}

#[cfg(feature = "audio")]
fn audio() -> Value {
    // The names `[audio] device` / `--audio-device` take.
    let outputs = studio_engine::output::output_device_names();
    match studio_engine::AudioEngine::start() {
        Ok(e) => {
            // Let it run a moment (silent: no project plays) so the device reports its latency
            // and any dropouts show.
            std::thread::sleep(std::time::Duration::from_millis(500));
            let m = e.monitor();
            let t = m.transport();
            json!({ "ok": true, "device": e.info().device, "sample_rate": e.info().sample_rate,
            "channels": e.info().channels, "outputs": outputs,
            "output_latency_ms": m.output_latency_ms(e.info().sample_rate),
            "dsp_load": t.cpu_load, "xruns": t.xruns })
        }
        Err(e) => json!({ "ok": false, "error": e.to_string(), "outputs": outputs }),
    }
}

#[cfg(not(feature = "audio"))]
fn audio() -> Value {
    json!({ "ok": false, "error": "built without the audio feature" })
}

pub fn report(data: &Path, check_audio: bool) -> Value {
    // Each problem with the check that found it.
    let mut found: Vec<(&str, String)> = Vec::new();
    let log = data.join("actions.jsonl");
    let data_ok = std::fs::create_dir_all(data).is_ok() && {
        let probe = data.join(".nervess-doctor");
        let ok = std::fs::write(&probe, b"").is_ok();
        let _ = std::fs::remove_file(&probe);
        ok
    };
    if !data_ok {
        found.push((
            "data-folder",
            format!("the data folder {} is not writable", data.display()),
        ));
    }
    let paused = studio_log::privacy::is_paused(&log);
    if paused {
        found.push((
            "action-logging",
            "action logging is paused (agents learn nothing from this session)".into(),
        ));
    }

    let audio = if check_audio {
        let a = audio();
        found.extend(audio_problems(&a).into_iter().map(|m| ("audio-output", m)));
        if a["ok"] != true {
            found.push((
                "audio-output",
                format!(
                    "no audio output ({}): play and the studio use a silent clock",
                    a["error"].as_str().unwrap_or("?")
                ),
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
        found.push((
            "ui",
            "the UI is not built (cd ui && pnpm build), so the server serves no UI".into(),
        ));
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

    let problems: Vec<&str> = found.iter().map(|(_, m)| m.as_str()).collect();
    let findings: Vec<Value> = found
        .iter()
        .map(|(id, m)| json!({ "check": id, "message": m, "see": see(id) }))
        .collect();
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
        "findings": findings,
        "troubleshooting": TROUBLESHOOTING,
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
        let latency = a["output_latency_ms"]
            .as_f64()
            .map(|ms| format!(", {ms:.1} ms output latency"))
            .unwrap_or_default();
        let xruns = match a["xruns"].as_u64() {
            Some(n) if n > 0 => format!(", {n} dropouts while idle"),
            _ => String::new(),
        };
        format!(
            "{} at {} Hz{latency}{xruns}",
            a["device"].as_str().unwrap_or("?"),
            a["sample_rate"]
        )
    } else {
        format!("none ({})", a["error"].as_str().unwrap_or("?"))
    };
    let _ = writeln!(s, "- Audio: {audio}");
    let outputs: Vec<&str> = a["outputs"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    if !outputs.is_empty() {
        let _ = writeln!(s, "- Audio outputs: {}", outputs.join(", "));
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
    let findings = r["findings"].as_array().cloned().unwrap_or_default();
    if findings.is_empty() {
        s.push_str("\nNo problems found.\n");
    } else {
        s.push_str("\nProblems:\n");
        for f in findings {
            let _ = writeln!(
                s,
                "- {} (see {})",
                f["message"].as_str().unwrap_or("?"),
                f["see"].as_str().unwrap_or(TROUBLESHOOTING)
            );
        }
    }
    let _ = writeln!(
        s,
        "\nWhat each line means and how to fix it: {TROUBLESHOOTING}"
    );
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page() -> String {
        let p = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../docs/manual/troubleshooting.md"
        );
        std::fs::read_to_string(p).expect("docs/manual/troubleshooting.md")
    }

    #[test]
    fn every_check_has_a_section_on_the_troubleshooting_page() {
        let page = page();
        for (id, _) in CHECKS {
            assert!(
                page.contains(&format!("<a id=\"doctor-{id}\"></a>")),
                "{TROUBLESHOOTING} has no <a id=\"doctor-{id}\"></a> section"
            );
        }
        // And the page names no check that is gone.
        for part in page.split("id=\"doctor-").skip(1) {
            let id = part.split('"').next().unwrap_or("");
            assert!(
                CHECKS.iter().any(|(c, _)| *c == id),
                "{TROUBLESHOOTING} has a section for doctor-{id}, which nervess doctor does not check"
            );
        }
        assert!(
            page.contains("nervess doctor"),
            "the page says to run doctor first"
        );
    }

    #[test]
    fn a_problem_names_its_check_and_points_at_the_page() {
        let dir = std::env::temp_dir().join(format!("nervess-doctor-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        studio_log::privacy::pause(&dir.join("actions.jsonl")).unwrap();
        let r = report(&dir, false);
        let f = r["findings"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["check"] == "action-logging")
            .cloned()
            .unwrap_or_else(|| panic!("{r}"));
        assert_eq!(f["see"], see("action-logging"));
        assert_eq!(
            r["problems"].as_array().unwrap().len(),
            r["findings"].as_array().unwrap().len()
        );
        assert!(markdown(&r).contains("(see docs/manual/troubleshooting.md#doctor-action-logging)"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// What a short run of the output says needs attention: dropouts while idle, a long latency.
fn audio_problems(a: &Value) -> Vec<String> {
    let mut out = Vec::new();
    if a["xruns"].as_u64().is_some_and(|n| n > 0) {
        out.push(format!(
            "the audio output dropped out {} times in half a second of silence: try a larger \
             buffer (--buffer-size) or check that the audio thread runs realtime",
            a["xruns"]
        ));
    }
    if a["output_latency_ms"].as_f64().is_some_and(|ms| ms > 50.0) {
        out.push(format!(
            "the output latency is {:.0} ms, too much to play live: a smaller buffer, or \
             PipeWire's JACK (`[audio] host = \"jack\"`), plays sooner",
            a["output_latency_ms"].as_f64().unwrap_or(0.0)
        ));
    }
    out
}

#[cfg(test)]
mod live_tests {
    use super::*;

    #[test]
    fn idle_dropouts_and_long_latency_are_problems() {
        assert!(
            audio_problems(&json!({ "ok": true, "xruns": 0, "output_latency_ms": 10.0 }))
                .is_empty()
        );
        assert!(audio_problems(&json!({ "ok": false })).is_empty());
        let p = audio_problems(&json!({ "ok": true, "xruns": 3, "output_latency_ms": 85.0 }));
        assert_eq!(p.len(), 2, "{p:?}");
        assert!(p[0].contains("3 times") && p[1].contains("85 ms"), "{p:?}");
    }
}
