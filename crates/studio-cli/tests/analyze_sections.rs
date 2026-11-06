//! `nervess analyze song.nervess --sections --envelope`.

use assert_cmd::Command;
use predicates::prelude::*;
use serde_json::Value;

fn nervess() -> Command {
    Command::cargo_bin("nervess").unwrap()
}

#[test]
fn sections_measure_against_the_song() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("song.nervess");
    nervess()
        .arg("run")
        .arg(&project)
        .arg("-")
        .arg("--new")
        .write_stdin(
            r#"[
          {"type": "set_tempo", "bpm": 120},
          {"type": "add_track", "name": "Lead", "kind": "instrument"},
          {"type": "set_instrument", "track": "$1", "kind": "synth.poly"},
          {"type": "add_midi_clip", "track": "$1", "start": 0, "length": 16},
          {"type": "add_notes", "clip": "$3", "notes": [
            {"pitch": 60, "start": 0, "length": 8, "velocity": 0.15},
            {"pitch": 60, "start": 8, "length": 8, "velocity": 1.0},
            {"pitch": 67, "start": 8, "length": 8, "velocity": 1.0}
          ]},
          {"type": "add_marker", "beat": 0, "name": "Intro"},
          {"type": "add_marker", "beat": 8, "name": "Drop"}
        ]"#,
        )
        .assert()
        .success();
    let out = nervess()
        .arg("analyze")
        .arg(&project)
        .args(["--sections", "--envelope"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let v: Value = serde_json::from_slice(&out).unwrap();
    let s = v["sections"].as_array().unwrap();
    assert_eq!(s.len(), 2, "{v}");
    let (intro, drop) = (
        s[0]["relative_lu"].as_f64().unwrap(),
        s[1]["relative_lu"].as_f64().unwrap(),
    );
    assert!(drop > intro + 3.0, "the drop is louder: {intro} vs {drop}");
    assert!(
        v["short_term_envelope_lufs"].as_array().unwrap().len() >= 5,
        "{v}"
    );
    nervess()
        .arg("analyze")
        .arg(&project)
        .args(["--sections", "--format", "md"])
        .assert()
        .success()
        .stdout(predicate::str::contains("## Sections").and(predicate::str::contains("| Drop |")));
}
