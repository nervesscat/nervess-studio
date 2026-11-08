//! `nervess log brief|explain`: the taste as agents read it, with the human's corrections next
//! to the log applied.

use assert_cmd::Command;
use predicates::prelude::*;

fn nervess() -> Command {
    Command::cargo_bin("nervess").unwrap()
}

#[test]
fn the_brief_and_why_a_fact_holds() {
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
        .args(["log", "brief"])
        .arg(&log)
        .assert()
        .success()
        .stdout(
            predicate::str::contains("tempo = 128 bpm")
                .and(predicate::str::contains("device:synth.poly")),
        );

    // The human pinned a tempo and forgot the synth (as the Profile panel writes it).
    let corrections = serde_json::json!({
        "pins": [{ "key": "tempo", "value": 100, "note": "slower", "at_ms": 1 }],
        "forgotten": [{ "key": "device:synth.poly", "at_ms": 1 }],
        "genres": {}
    });
    std::fs::write(
        dir.path().join("taste_corrections.json"),
        corrections.to_string(),
    )
    .unwrap();
    nervess()
        .args(["log", "brief"])
        .arg(&log)
        .assert()
        .success()
        .stdout(
            predicate::str::contains("tempo = 100 (pinned: \"slower\")")
                .and(predicate::str::contains("device:synth.poly").not()),
        );
    nervess()
        .args(["log", "explain"])
        .arg(&log)
        .arg("tempo")
        .assert()
        .success()
        .stdout(
            predicate::str::contains("- learnt: 128 bpm")
                .and(predicate::str::contains("pinned by the human")),
        );
    let out = nervess()
        .args(["log", "explain", "--format", "json"])
        .arg(&log)
        .arg("device:synth.poly")
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let v: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(v["forgotten"], true, "{v}");
    nervess()
        .args(["log", "taste", "--format", "json"])
        .arg(&log)
        .assert()
        .success()
        .stdout(predicate::str::contains("synth.poly").not());
}
