//! `nervess validate --fix` repairs a project through commands.

use assert_cmd::Command;

fn nervess() -> Command {
    Command::cargo_bin("nervess").unwrap()
}

#[test]
fn fix_clamps_a_wild_parameter_and_saves() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("song.nervess");
    nervess()
        .arg("run")
        .arg(&p)
        .arg("-")
        .arg("--new")
        .write_stdin(
            r#"[{"type":"add_track","name":"Lead","kind":"instrument"},
                {"type":"set_instrument","track":"$0","kind":"synth.poly"},
                {"type":"set_param","device":"$1","param":"cutoff","value":99999999}]"#,
        )
        .assert()
        .success();
    let fixed = dir.path().join("fixed.nervess");
    let out = nervess()
        .arg("validate")
        .arg(&p)
        .args(["--fix", "--format", "json", "-o"])
        .arg(&fixed)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let v: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(v["fixed"].as_array().unwrap().len(), 1, "{v}");
    assert_eq!(v["validation"]["warnings"], 0, "{v}");
    let again = nervess()
        .arg("validate")
        .arg(&fixed)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let again: serde_json::Value = serde_json::from_slice(&again).unwrap();
    assert_eq!(again["validation"]["warnings"], 0, "{again}");
    nervess()
        .arg("validate")
        .arg(&p)
        .arg(&fixed)
        .arg("--fix")
        .assert()
        .failure();
}
