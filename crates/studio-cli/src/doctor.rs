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
        "realtime",
        "the audio thread can run realtime (rtprio limit, rtkit, groups), and does",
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
    let hosts = studio_engine::output::hosts();
    let mut v = match studio_engine::AudioEngine::start() {
        Ok(e) => {
            // Each render worker records its own promotion a moment after the engine starts:
            // wait for the reports (at most two seconds, as they are short).
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
            while studio_engine::rt::worker_statuses()
                .iter()
                .any(|w| w.via == "unknown")
                && std::time::Instant::now() < deadline
            {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            let mut realtime = e.info().realtime.clone();
            realtime.workers = studio_engine::rt::worker_statuses();
            json!({ "ok": true, "host": e.info().host, "device": e.info().device,
            "sample_rate": e.info().sample_rate, "channels": e.info().channels, "outputs": outputs,
            "realtime": realtime })
        }
        Err(e) => json!({ "ok": false, "error": e.to_string(), "outputs": outputs }),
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

    let rt = studio_engine::rt::system_check();
    if let Some(advice) = &rt.advice {
        found.push((
            "realtime",
            format!(
                "the audio thread cannot get realtime priority, so other programs can make it \
                 drop out: {advice}"
            ),
        ));
    }
    let audio_thread = audio.get("realtime").cloned();
    if let Some(t) = &audio_thread {
        if t["realtime"] == false && t["via"] == "none" && rt.advice.is_none() {
            found.push((
                "realtime",
                format!(
                    "the audio thread runs at normal priority ({})",
                    t["error"].as_str().unwrap_or("?")
                ),
            ));
        }
        let slow = t["workers"].as_array().map_or(0, |ws| {
            ws.iter()
                .filter(|w| w["realtime"] == false && w["via"] != "unknown")
                .count()
        });
        if slow > 0 {
            found.push((
                "realtime",
                format!(
                    "{slow} render worker(s) run at normal priority: a busy callback waits on \
                     them, so other programs can make it drop out"
                ),
            ));
        }
    }
    let realtime = json!({ "system": rt, "audio_thread": audio_thread });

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
        "realtime": realtime,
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
    let _ = writeln!(s, "- Realtime: {}", realtime_line(&r["realtime"]));
    let outputs: Vec<&str> = a["outputs"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    if !outputs.is_empty() {
        let _ = writeln!(s, "- Audio outputs: {}", outputs.join(", "));
    }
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

fn realtime_line(rt: &Value) -> String {
    let sys = &rt["system"];
    let limit = match sys["rtprio_limit"].as_u64() {
        Some(l) => format!("rtprio limit {l}"),
        None => "rtprio unlimited".into(),
    };
    let rtkit = match (sys["rtkit"] == true, sys["root"] == true) {
        (true, false) => "rtkit installed",
        (false, false) => "no rtkit",
        (true, true) => "rtkit installed, running as root",
        (false, true) => "no rtkit, running as root",
    };
    let groups: Vec<&str> = sys["groups"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|g| g.as_str())
        .collect();
    let groups = if groups.is_empty() {
        String::new()
    } else {
        format!(", groups {}", groups.join(", "))
    };
    let thread = match rt["audio_thread"].as_object() {
        Some(t) if t.get("realtime") == Some(&Value::Bool(true)) => format!(
            "audio thread {} {} (via {})",
            t["policy"].as_str().unwrap_or("?"),
            t["priority"],
            t["via"].as_str().unwrap_or("?")
        ),
        Some(t) => format!(
            "audio thread at normal priority ({})",
            t.get("via").and_then(|v| v.as_str()).unwrap_or("?")
        ),
        None => "audio thread not checked".into(),
    };
    format!(
        "{thread}; {}{limit}, {rtkit}{groups}",
        if sys["possible"] == true {
            ""
        } else {
            "NOT possible: "
        }
    )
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

    #[test]
    fn audio_apis_read_as_one_line() {
        let hosts = json!([
            { "id": "alsa", "available": true, "default": true },
            { "id": "jack", "available": false, "default": false },
        ]);
        assert_eq!(hosts_line(&hosts), "alsa (default), jack (not running)");
    }
}
