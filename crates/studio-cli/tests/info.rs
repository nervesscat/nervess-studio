//! `nervess info` shows the song's sections and totals.

use assert_cmd::Command;
use predicates::prelude::*;

fn nervess() -> Command {
    Command::cargo_bin("nervess").unwrap()
}

#[test]
fn info_lists_sections_and_totals() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("song.nervess");
    nervess()
        .arg("call")
        .arg(&p)
        .arg("create_track")
        .arg(r#"{"instrument": "poly", "notes": "C4:16 E4:16"}"#)
        .arg("--new")
        .assert()
        .success();
    nervess()
        .arg("run")
        .arg(&p)
        .arg("-")
        .write_stdin(
            r#"[{"type":"add_marker","beat":0,"name":"Intro"},{"type":"add_marker","beat":16,"name":"Drop"}]"#,
        )
        .assert()
        .success();
    let out = nervess()
        .arg("info")
        .arg(&p)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let v: serde_json::Value = serde_json::from_slice(&out).unwrap();
    let s = v["sections"].as_array().unwrap();
    assert_eq!(s.len(), 2, "{v}");
    assert_eq!(s[1]["start_bar"], 5);
    assert_eq!(v["totals"]["notes"], 2);
    nervess()
        .arg("info")
        .arg(&p)
        .args(["--format", "md"])
        .assert()
        .success()
        .stdout(predicate::str::contains("| Drop | 5 |"));
}
