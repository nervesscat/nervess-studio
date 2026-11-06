//! `nervess render` to a loudness target, and over a section or the loop region.

use assert_cmd::Command;
use predicates::prelude::*;
use serde_json::Value;
use std::path::{Path, PathBuf};

fn nervess() -> Command {
    Command::cargo_bin("nervess").unwrap()
}

fn json_out(cmd: &mut Command) -> Value {
    let out = cmd.assert().success().get_output().stdout.clone();
    serde_json::from_slice(&out).unwrap()
}

/// Two bars at 240 BPM (2 s), sections "A" at 0 and "B" at 4.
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
          {"type": "add_marker", "beat": 0, "name": "A"},
          {"type": "add_marker", "beat": 4, "name": "B"}
        ]"#,
        )
        .assert()
        .success();
    project
}

#[test]
fn lufs_target_is_reached_and_shared_by_stems() {
    let dir = tempfile::tempdir().unwrap();
    let project = song(dir.path());
    let out = dir.path().join("mix.wav");
    let r = json_out(
        nervess()
            .arg("render")
            .arg(&project)
            .arg("-o")
            .arg(&out)
            .args(["--lufs", "-20", "--stems", "--tail", "0.5"]),
    );
    assert_eq!(r["limited_by_true_peak"], false, "{r}");
    let gain = r["gain_db"].as_f64().unwrap();
    let files = r["files"].as_array().unwrap();
    let mix = files[0]["loudness_lufs"].as_f64().unwrap();
    assert!(
        (mix + 20.0).abs() < 0.3,
        "mix at {mix} LUFS after {gain} dB"
    );
    // One track: its stem is the mix, at the same gain.
    let stem = files[1]["loudness_lufs"].as_f64().unwrap();
    assert!((stem - mix).abs() < 0.3, "{stem} vs {mix}");
}

#[test]
fn the_true_peak_ceiling_stops_the_gain() {
    let dir = tempfile::tempdir().unwrap();
    let project = song(dir.path());
    let out = dir.path().join("loud.wav");
    let r = json_out(
        nervess()
            .arg("render")
            .arg(&project)
            .arg("-o")
            .arg(&out)
            .args(["--lufs", "0", "--ceiling", "-1"]),
    );
    assert_eq!(r["limited_by_true_peak"], true, "{r}");
    let a = json_out(nervess().arg("analyze").arg(&out));
    assert!(a["true_peak_db"].as_f64().unwrap() <= -0.9, "{a}");
}

#[test]
fn sections_and_the_loop_set_the_range() {
    let dir = tempfile::tempdir().unwrap();
    let project = song(dir.path());
    let out = dir.path().join("b.wav");
    let r = json_out(
        nervess()
            .arg("render")
            .arg(&project)
            .arg("-o")
            .arg(&out)
            .args(["--section", "b"]),
    );
    // Beats 4 to 8 at 240 BPM.
    assert_eq!(r["files"][0]["seconds"], 1.0, "{r}");
    nervess()
        .arg("render")
        .arg(&project)
        .args(["--section", "chorus"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("sections: A, B"));
    nervess()
        .arg("render")
        .arg(&project)
        .arg("--loop")
        .assert()
        .failure()
        .stderr(predicate::str::contains("no loop region"));

    nervess()
        .arg("run")
        .arg(&project)
        .arg("-")
        .write_stdin(r#"{"type": "set_loop_region", "region": [0, 2]}"#)
        .assert()
        .success();
    let r = json_out(
        nervess()
            .arg("render")
            .arg(&project)
            .arg("-o")
            .arg(dir.path().join("loop.flac"))
            .arg("--loop"),
    );
    assert_eq!(r["files"][0]["seconds"], 0.5, "{r}");
}
