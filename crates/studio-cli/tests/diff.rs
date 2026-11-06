//! `nervess diff` between a project and its edited copy.

use assert_cmd::Command;
use predicates::prelude::*;

fn nervess() -> Command {
    Command::cargo_bin("nervess").unwrap()
}

#[test]
fn diff_lists_changes_and_exits_by_whether_they_differ() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.nervess");
    let b = dir.path().join("b.nervess");
    nervess()
        .arg("run")
        .arg(&a)
        .arg("-")
        .arg("--new")
        .write_stdin(
            r#"[{"type":"add_track","name":"Lead","kind":"instrument"},
                        {"type":"set_instrument","track":"$0","kind":"synth.poly"}]"#,
        )
        .assert()
        .success();
    nervess()
        .arg("diff")
        .arg(&a)
        .arg(&a)
        .assert()
        .code(0)
        .stdout("No changes.\n");

    nervess()
        .arg("run")
        .arg(&a)
        .arg("-")
        .arg("-o")
        .arg(&b)
        .write_stdin(
            r#"[{"type":"set_tempo","bpm":100},
                        {"type":"add_track","name":"Pad","kind":"instrument"}]"#,
        )
        .assert()
        .success();
    nervess()
        .arg("diff")
        .arg(&a)
        .arg(&b)
        .assert()
        .code(1)
        .stdout(
            predicate::str::contains("~ project: tempo_bpm: 120.0 -> 100.0")
                .and(predicate::str::contains("+ track").and(predicate::str::contains("(Pad)"))),
        );
    let out = nervess()
        .arg("diff")
        .arg(&a)
        .arg(&b)
        .args(["--format", "json"])
        .assert()
        .code(1)
        .get_output()
        .stdout
        .clone();
    let v: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(v.as_array().unwrap().len(), 2, "{v}");
}
