//! `nervess log show|sessions|taste` on a log written by `nervess run --log`.

use assert_cmd::Command;
use predicates::prelude::*;

fn nervess() -> Command {
    Command::cargo_bin("nervess").unwrap()
}

#[test]
fn a_log_reads_back_as_entries_sessions_and_taste() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("song.nervess");
    let log = dir.path().join("actions.jsonl");
    nervess()
        .arg("run")
        .arg(&project)
        .arg("-")
        .args(["--new", "--agent", "tester", "--log"])
        .arg(&log)
        .write_stdin(
            r#"[{"type":"add_track","name":"Bass","kind":"instrument"},
                {"type":"set_instrument","track":"$0","kind":"synth.poly"},
                {"type":"set_tempo","bpm":128}]"#,
        )
        .assert()
        .success();
    nervess()
        .args(["log", "show"])
        .arg(&log)
        .assert()
        .success()
        .stdout(
            predicate::str::contains("agent:tester add_track")
                .and(predicate::str::contains("set_tempo")),
        );
    let out = nervess()
        .args(["log", "show"])
        .arg(&log)
        .args(["--type", "set_tempo", "--format", "json"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let v: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(v.as_array().unwrap().len(), 1, "{v}");
    nervess()
        .args(["log", "sessions"])
        .arg(&log)
        .assert()
        .success()
        .stdout(predicate::str::contains("tester"));
    nervess()
        .args(["log", "taste"])
        .arg(&log)
        .assert()
        .success();
    nervess()
        .args(["log", "taste", "--format", "json"])
        .arg(&log)
        .assert()
        .success()
        .stdout(predicate::str::starts_with("{"));
    nervess()
        .args(["log", "show"])
        .arg(dir.path().join("missing.jsonl"))
        .assert()
        .failure();
}
