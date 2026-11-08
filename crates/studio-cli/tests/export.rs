//! `nervess export`: presets, formats, loudness targets, stems and marker sections.

use assert_cmd::Command;
use serde_json::Value;
use std::path::{Path, PathBuf};

fn nervess() -> Command {
    Command::cargo_bin("nervess").unwrap()
}

fn json_out(cmd: &mut Command) -> Value {
    let out = cmd.assert().success().get_output().stdout.clone();
    serde_json::from_slice(&out).unwrap()
}

/// Two bars at 240 BPM (2 s) on two tracks, sections "A" at 0 and "B" at 4.
fn song(dir: &Path) -> PathBuf {
    let project = dir.join("song.nervess");
    nervess()
        .arg("run")
        .arg(&project)
        .arg("-")
        .arg("--new")
        .write_stdin(
            r#"[
          {"type": "set_tempo", "bpm": 240},
          {"type": "add_track", "name": "Lead", "kind": "instrument"},
          {"type": "set_instrument", "track": "$1", "kind": "synth.poly"},
          {"type": "add_midi_clip", "track": "$1", "start": 0, "length": 8},
          {"type": "add_notes", "clip": "$3", "notes": [
            {"pitch": 60, "start": 0, "length": 4, "velocity": 0.5},
            {"pitch": 67, "start": 4, "length": 4, "velocity": 0.5}
          ]},
          {"type": "add_track", "name": "Bass", "kind": "instrument"},
          {"type": "set_instrument", "track": "$5", "kind": "synth.basic"},
          {"type": "add_midi_clip", "track": "$5", "start": 0, "length": 8},
          {"type": "add_notes", "clip": "$7", "notes": [
            {"pitch": 36, "start": 0, "length": 8, "velocity": 0.7}
          ]},
          {"type": "add_marker", "beat": 0, "name": "A"},
          {"type": "add_marker", "beat": 4, "name": "B"}
        ]"#,
        )
        .assert()
        .success();
    project
}

fn tmp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("nervess-export-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn a_preset_with_overrides_writes_a_tagged_file_at_its_target() {
    let d = tmp("preset");
    let p = song(&d);
    let presets = json_out(nervess().args(["export", "x", "--list-presets"]));
    assert!(presets.as_array().unwrap().iter().any(|p| p["id"] == "cd"));
    let v = json_out(
        nervess()
            .arg("export")
            .arg(&p)
            .args([
                "--preset",
                "streaming",
                "--tail",
                "0.5",
                "--artist",
                "Nervess",
            ])
            .arg("-o")
            .arg(d.join("master.flac")),
    );
    let f = &v["files"][0];
    assert_eq!(f["format"], "flac", "the extension picks the format");
    assert_eq!(f["sample_rate"], 44_100);
    let l = f["loudness"]["integrated_lufs"].as_f64().unwrap();
    assert!((l + 14.0).abs() < 0.5, "{l}");
    let r = claxon::FlacReader::open(d.join("master.flac")).unwrap();
    assert_eq!(r.get_tag("ARTIST").next(), Some("Nervess"));
    // The title defaults to the project's name.
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
    assert_eq!(r.get_tag("TITLE").next(), saved["project"]["name"].as_str());
    nervess()
        .arg("export")
        .arg(&p)
        .args(["--preset", "nope"])
        .assert()
        .failure();
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn stems_sections_and_mp3() {
    let d = tmp("stems");
    let p = song(&d);
    let v = json_out(
        nervess()
            .arg("export")
            .arg(&p)
            .args(["--stems", "--tracks", "Bass", "--tail", "0", "--bits", "16"]),
    );
    let files = v["files"].as_array().unwrap();
    assert_eq!(files.len(), 1);
    assert!(files[0]["path"]
        .as_str()
        .unwrap()
        .ends_with("song stems/01 Bass.wav"));
    let v = json_out(nervess().arg("export").arg(&p).args([
        "--sections",
        "--tail",
        "0",
        "--format",
        "mp3",
        "--rate",
        "44100",
    ]));
    let files = v["files"].as_array().unwrap();
    assert_eq!(files.len(), 2);
    assert!(files[1]["path"].as_str().unwrap().ends_with("02 B.mp3"));
    assert_eq!(files[1]["bitrate_kbps"], 320);
    assert!((files[1]["seconds"].as_f64().unwrap() - 1.0).abs() < 1e-3);
    let _ = std::fs::remove_dir_all(&d);
}
