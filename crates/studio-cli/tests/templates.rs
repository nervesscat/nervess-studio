//! `nervess templates` and `nervess new --template`.

use assert_cmd::Command;
use predicates::prelude::*;

fn nervess() -> Command {
    Command::cargo_bin("nervess").unwrap()
}

#[test]
fn a_new_project_starts_from_a_genre_template() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    nervess()
        .arg("templates")
        .arg("--data")
        .arg(&data)
        .assert()
        .success()
        .stdout(predicate::str::contains("| House |"));
    let song = dir.path().join("club.nervess");
    nervess()
        .arg("new")
        .arg(&song)
        .args(["--template", "House", "--data"])
        .arg(&data)
        .assert()
        .success();
    let out = nervess()
        .arg("info")
        .arg(&song)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let v: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(v["name"], "club", "named after the file: {v}");
    assert_eq!(v["tempo_bpm"], 124.0);
    assert!(v["tracks"].as_array().unwrap().len() >= 4, "{v}");
    let ok = nervess()
        .arg("validate")
        .arg(&song)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let ok: serde_json::Value = serde_json::from_slice(&ok).unwrap();
    assert_eq!(ok["validation"]["ok"], true, "{ok}");
    nervess()
        .arg("new")
        .arg(dir.path().join("x.nervess"))
        .args(["--template", "Polka Fusion", "--data"])
        .arg(&data)
        .assert()
        .failure();
}
