//! `nervess run --keep-going`: each command on its own, failures reported.

use assert_cmd::Command;

#[test]
fn keep_going_saves_what_worked_and_exits_1() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("p.nervess");
    let out = Command::cargo_bin("nervess")
        .unwrap()
        .arg("run")
        .arg(&project)
        .arg("-")
        .args(["--new", "--keep-going"])
        .write_stdin(
            r#"[{"type":"set_tempo","bpm":90},
                {"type":"set_tempo","bpm":-5},
                {"type":"add_track","name":"Keys","kind":"instrument"}]"#,
        )
        .assert()
        .code(1)
        .get_output()
        .stdout
        .clone();
    let v: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(v["failed"], 1, "{v}");
    assert_eq!(v["results"][1]["ok"], false);
    assert!(v["results"][1]["error"].as_str().unwrap().contains("tempo"));
    let text = std::fs::read_to_string(&project).unwrap();
    assert!(text.contains("\"Keys\"") && text.contains("90"), "{text}");
}
