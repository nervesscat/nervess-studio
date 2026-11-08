//! The `nervess` binary end to end: make a project with commands, validate, render (WAV, FLAC,
//! stems), analyse, MIDI both ways, the catalogue, and MCP over stdio.

use assert_cmd::Command;
use predicates::prelude::*;
use serde_json::Value;
use std::path::Path;

fn nervess() -> Command {
    Command::cargo_bin("nervess").unwrap()
}

fn json_out(cmd: &mut Command) -> Value {
    let out = cmd.assert().success().get_output().stdout.clone();
    serde_json::from_slice(&out).unwrap()
}

const SONG: &str = r#"[
  {"type": "set_tempo", "bpm": 240},
  {"type": "add_track", "name": "Lead", "kind": "instrument"},
  {"type": "set_instrument", "track": "$1", "kind": "synth.poly"},
  {"type": "add_midi_clip", "track": "$1", "start": 0, "length": 4},
  {"type": "add_notes", "clip": "$3", "notes": [
    {"pitch": 60, "start": 0, "length": 1},
    {"pitch": 64, "start": 1, "length": 1, "velocity": 0.6},
    {"pitch": 67, "start": 2, "length": 2}
  ]},
  {"type": "add_track", "name": "Bass", "kind": "instrument"},
  {"type": "set_instrument", "track": "$5", "kind": "synth.poly"},
  {"type": "add_midi_clip", "track": "$5", "start": 0, "length": 4},
  {"type": "add_notes", "clip": "$7", "notes": [{"pitch": 36, "start": 0, "length": 4}]}
]"#;

/// A project with two tracks, made through `nervess new` and `nervess run`.
fn song(dir: &Path) -> std::path::PathBuf {
    let project = dir.join("song.nervess");
    nervess().arg("new").arg(&project).assert().success();
    let cmds = dir.join("cmds.json");
    std::fs::write(&cmds, SONG).unwrap();
    let r = json_out(
        nervess()
            .args(["run"])
            .arg(&project)
            .arg(&cmds)
            .args(["--agent", "test"]),
    );
    assert_eq!(r["commands"], 9);
    assert_eq!(r["errors"], 0, "{r}");
    project
}

#[test]
fn run_builds_a_project_that_validates_and_reads_back() {
    let dir = tempfile::tempdir().unwrap();
    let project = song(dir.path());
    let v = json_out(nervess().arg("validate").arg(&project));
    assert_eq!(v["validation"]["ok"], true, "{v}");
    assert_eq!(v["validation"]["tracks"], 2);
    assert_eq!(v["validation"]["notes"], 4);

    let info = json_out(nervess().arg("info").arg(&project));
    assert_eq!(info["name"], "song");
    assert_eq!(info["tempo_bpm"], 240.0);
    assert_eq!(info["tracks"][0]["instrument"]["kind"], "synth.poly");
    nervess()
        .arg("info")
        .arg(&project)
        .args(["--format", "md"])
        .assert()
        .success()
        .stdout(predicate::str::contains("| Lead |"));
}

#[test]
fn run_is_atomic_and_dry_run_saves_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let project = song(dir.path());
    let before = std::fs::read_to_string(&project).unwrap();
    // The second command fails: nothing of the first is kept.
    nervess()
        .arg("run")
        .arg(&project)
        .arg("-")
        .write_stdin(
            r#"[{"type":"rename_track","track":1,"name":"X"},{"type":"remove_track","track":999}]"#,
        )
        .assert()
        .failure()
        .stderr(predicate::str::contains("command 1"));
    assert_eq!(std::fs::read_to_string(&project).unwrap(), before);

    let r = json_out(
        nervess()
            .arg("run")
            .arg(&project)
            .arg("-")
            .arg("--dry-run")
            .write_stdin(r#"{"type":"set_project_name","name":"Other"}"#),
    );
    assert_eq!(r["saved"], Value::Null);
    assert_eq!(std::fs::read_to_string(&project).unwrap(), before);
}

#[test]
fn run_logs_actions_when_asked() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("p.nervess");
    let log = dir.path().join("actions.jsonl");
    nervess()
        .arg("run")
        .arg(&project)
        .arg("-")
        .arg("--new")
        .arg("--log")
        .arg(&log)
        .write_stdin(r#"{"type":"set_tempo","bpm":100}"#)
        .assert()
        .success();
    let text = std::fs::read_to_string(&log).unwrap();
    assert!(text.contains("set_tempo"), "{text}");
    assert!(text.contains("script"), "{text}");
}

#[test]
fn render_writes_wav_flac_and_stems_that_analyse() {
    let dir = tempfile::tempdir().unwrap();
    let project = song(dir.path());

    let wav = dir.path().join("mix.wav");
    let r = json_out(
        nervess()
            .arg("render")
            .arg(&project)
            .arg("-o")
            .arg(&wav)
            .args(["--bits", "24", "--tail", "0.5"]),
    );
    let files = r["files"].as_array().unwrap();
    assert_eq!(files.len(), 1);
    assert!(files[0]["peak_db"].as_f64().unwrap() > -40.0, "{r}");
    assert!(wav.exists());

    let flac = dir.path().join("mix.flac");
    let r = json_out(
        nervess()
            .arg("render")
            .arg(&project)
            .arg("-o")
            .arg(&flac)
            .args(["--stems", "--tail", "0.5", "--rate", "44100"]),
    );
    let files = r["files"].as_array().unwrap();
    assert_eq!(files.len(), 3, "mix and two stems: {r}");
    let stems = dir.path().join("mix stems");
    assert!(stems.join("01 Lead.flac").exists());
    assert!(stems.join("02 Bass.flac").exists());

    // The FLAC decodes and measures like the WAV.
    let a = json_out(nervess().arg("analyze").arg(&flac));
    let b = json_out(nervess().arg("analyze").arg(&wav));
    assert_eq!(a["sample_rate"], 44_100);
    let (la, lb) = (
        a["loudness_lufs"].as_f64().unwrap(),
        b["loudness_lufs"].as_f64().unwrap(),
    );
    assert!((la - lb).abs() < 1.0, "{la} vs {lb}");
    assert!(a["true_peak_db"].as_f64().unwrap() >= a["peak_db"].as_f64().unwrap());
    assert_eq!(a["spectrum"].as_array().unwrap().len(), 6);
    nervess()
        .arg("analyse")
        .arg(&wav)
        .args(["--format", "md"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Integrated loudness"));

    // A project analyses by rendering it.
    let p = json_out(nervess().arg("analyze").arg(&project));
    assert!(p["loudness_lufs"].is_number(), "{p}");
}

#[test]
fn render_refuses_float_flac_and_empty_projects() {
    let dir = tempfile::tempdir().unwrap();
    let project = song(dir.path());
    nervess()
        .arg("render")
        .arg(&project)
        .args(["-o", "x.flac", "--bits", "32f"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("16 or 24"));
    let empty = dir.path().join("empty.nervess");
    nervess().arg("new").arg(&empty).assert().success();
    nervess()
        .arg("render")
        .arg(&empty)
        .assert()
        .failure()
        .stderr(predicate::str::contains("nothing to render"));
}

#[test]
fn midi_exports_and_converts_back_to_a_project() {
    let dir = tempfile::tempdir().unwrap();
    let project = song(dir.path());
    let mid = dir.path().join("song.mid");
    nervess()
        .arg("export-midi")
        .arg(&project)
        .arg("-o")
        .arg(&mid)
        .assert()
        .success();
    let out = dir.path().join("from-midi.nervess");
    let r = json_out(nervess().arg("midi").arg(&mid).arg("-o").arg(&out));
    assert_eq!(r["notes"], 4, "{r}");
    assert_eq!(r["tracks"], 2, "{r}");
    let v = json_out(nervess().arg("validate").arg(&out));
    assert_eq!(v["validation"]["ok"], true, "{v}");
    // It does not overwrite without --force.
    nervess()
        .arg("midi")
        .arg(&mid)
        .arg("-o")
        .arg(&out)
        .assert()
        .failure();
}

#[test]
fn convert_reads_a_musicxml_score_back_as_a_project() {
    let dir = tempfile::tempdir().unwrap();
    let project = song(dir.path());
    let score = dir.path().join("score.musicxml");
    nervess()
        .arg("convert")
        .arg(&project)
        .arg(&score)
        .assert()
        .success();
    let out = dir.path().join("from-score.nervess");
    nervess()
        .arg("convert")
        .arg(&score)
        .arg(&out)
        .assert()
        .success();
    let v = json_out(nervess().arg("validate").arg(&out));
    assert_eq!(v["validation"]["ok"], true, "{v}");
}

#[test]
fn validate_fails_on_broken_projects() {
    let dir = tempfile::tempdir().unwrap();
    let project = song(dir.path());
    let text = std::fs::read_to_string(&project)
        .unwrap()
        .replace("synth.poly", "synth.nonexistent");
    let bad = dir.path().join("bad.nervess");
    std::fs::write(&bad, text).unwrap();
    nervess()
        .arg("validate")
        .arg(&bad)
        .args(["--format", "md"])
        .assert()
        .code(1)
        .stdout(predicate::str::contains("unknown device kind"));
    let junk = dir.path().join("junk.nervess");
    std::fs::write(&junk, "{\"hello\": 1}").unwrap();
    nervess().arg("validate").arg(&junk).assert().code(1);
}

#[test]
fn devices_and_presets_list_as_json_and_markdown() {
    let all = json_out(nervess().arg("devices"));
    let kinds: Vec<&str> = all
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["kind"].as_str().unwrap())
        .collect();
    assert!(kinds.contains(&"synth.poly"));
    assert!(kinds.iter().any(|k| k.starts_with("fx.")));

    let fx = json_out(nervess().args(["devices", "--role", "effect"]));
    assert!(fx.as_array().unwrap().iter().all(|d| d["role"] == "effect"));

    let one = json_out(nervess().args(["devices", "synth.poly", "--params"]));
    assert!(!one[0]["params"].as_array().unwrap().is_empty());

    nervess()
        .args(["devices", "--format", "md"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("## Instruments").and(predicate::str::contains("## Effects")),
        );

    let presets = json_out(nervess().args(["presets", "synth.poly"]));
    let p = presets.as_array().unwrap();
    assert!(!p.is_empty());
    assert!(p
        .iter()
        .all(|x| x["kind"] == "synth.poly" && x["params"].is_object()));
    nervess()
        .args(["presets", "--format", "md"])
        .assert()
        .success()
        .stdout(predicate::str::contains("| Preset | Tags |"));
}

#[test]
fn mcp_serves_over_stdio() {
    let dir = tempfile::tempdir().unwrap();
    let init = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"test","version":"0"}}}"#;
    let list = r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#;
    nervess()
        .arg("mcp")
        .arg("--no-audio")
        .arg("--data")
        .arg(dir.path())
        .write_stdin(format!("{init}\n{list}\n"))
        .timeout(std::time::Duration::from_secs(60))
        .assert()
        .success()
        .stdout(predicate::str::contains("\"id\":1").and(predicate::str::contains("\"tools\"")));
}

#[test]
fn a_closed_pipe_ends_quietly() {
    // `nervess devices --params | head -c 1`: the reader goes away after one byte.
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_nervess"))
        .args(["devices", "--params"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let mut first = [0u8; 1];
    std::io::Read::read_exact(&mut stdout, &mut first).unwrap();
    drop(stdout);
    let out = child.wait_with_output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{:?} {stderr}", out.status);
    assert!(!stderr.contains("panicked"), "{stderr}");
}
