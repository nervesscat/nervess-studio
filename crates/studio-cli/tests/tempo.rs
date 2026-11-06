//! `nervess tempo` hears the tempo of a render.

use assert_cmd::Command;
use predicates::prelude::*;

fn nervess() -> Command {
    Command::cargo_bin("nervess").unwrap()
}

#[test]
fn a_rendered_beat_reads_at_the_projects_tempo() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("beat.nervess");
    nervess()
        .arg("run")
        .arg(&project)
        .arg("-")
        .arg("--new")
        .write_stdin(r#"[{"type": "set_tempo", "bpm": 100}]"#)
        .assert()
        .success();
    nervess()
        .arg("call")
        .arg(&project)
        .arg("create_track")
        .arg(r#"{"instrument": "drums", "grid": {"kick": "x...x...x...x...x...x...x...x..."}}"#)
        .assert()
        .success();
    let wav = dir.path().join("beat.wav");
    nervess()
        .arg("render")
        .arg(&project)
        .arg("-o")
        .arg(&wav)
        .assert()
        .success();
    let out = nervess()
        .arg("tempo")
        .arg(&wav)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let v: serde_json::Value = serde_json::from_slice(&out).unwrap();
    let bpm = v["bpm"].as_f64().unwrap();
    let alts: Vec<f64> = v["alternatives"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|b| b.as_f64())
        .collect();
    let near = |b: f64| (b - 100.0).abs() < 2.0;
    assert!(near(bpm) || alts.iter().copied().any(near), "{v}");
    nervess()
        .arg("tempo")
        .arg(&wav)
        .arg(&project)
        .args(["--format", "md"])
        .assert()
        .success()
        .stdout(predicate::str::contains("| File | BPM |"));
    nervess()
        .arg("tempo")
        .arg(&wav)
        .args(["--min", "200", "--max", "100"])
        .assert()
        .failure();
}
