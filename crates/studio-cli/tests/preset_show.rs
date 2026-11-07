//! `nervess preset <kind> <name>` shows a preset in full.

use assert_cmd::Command;
use predicates::prelude::*;

fn nervess() -> Command {
    Command::cargo_bin("nervess").unwrap()
}

#[test]
fn a_preset_shows_its_values_and_what_it_moves() {
    let list = nervess()
        .args(["presets", "synth.poly"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let list: serde_json::Value = serde_json::from_slice(&list).unwrap();
    let name = list[0]["name"].as_str().unwrap().to_string();
    let out = nervess()
        .args(["preset", "poly", &name, "--format", "json"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let v: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(v["kind"], "synth.poly");
    let params = v["params"].as_array().unwrap();
    assert!(!params.is_empty());
    assert!(
        params.iter().any(|p| p["changed"] == true),
        "a preset moves something: {v}"
    );
    nervess()
        .args(["preset", "synth.poly", &name])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "| Group | Param | Value | Default |",
        ));
    nervess()
        .args(["preset", "synth.poly", "no such preset at all"])
        .assert()
        .failure();
}
