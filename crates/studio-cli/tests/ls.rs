//! `nervess ls` finds projects in a folder tree and filters them by device.

use assert_cmd::Command;
use predicates::prelude::*;

fn nervess() -> Command {
    Command::cargo_bin("nervess").unwrap()
}

#[test]
fn ls_finds_and_filters_projects() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("ep/demos")).unwrap();
    let a = dir.path().join("a.nervess");
    let b = dir.path().join("ep/demos/b.nervess");
    for (p, inst) in [(&a, "poly"), (&b, "fm4")] {
        nervess()
            .arg("call")
            .arg(p)
            .arg("create_track")
            .arg(format!(r#"{{"instrument": "{inst}", "notes": "C4:1"}}"#))
            .arg("--new")
            .assert()
            .success();
    }
    std::fs::write(dir.path().join("broken.nervess"), "nope").unwrap();
    let out = nervess()
        .arg("ls")
        .arg(dir.path())
        .args(["--format", "json"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let v: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(v["projects"].as_array().unwrap().len(), 2, "{v}");
    assert_eq!(v["unreadable"].as_array().unwrap().len(), 1);
    nervess()
        .arg("ls")
        .arg(dir.path())
        .args(["--uses", "synth.fm4"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("b.nervess").and(predicate::str::contains("a.nervess").not()),
        );
    nervess()
        .arg("ls")
        .arg(dir.path())
        .args(["--depth", "0", "--format", "json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("b.nervess").not());
}
