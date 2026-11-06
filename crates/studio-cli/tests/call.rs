//! `nervess call` runs MCP tools on a project file; `nervess tools` lists them.

use assert_cmd::Command;
use predicates::prelude::*;
use serde_json::Value;

fn nervess() -> Command {
    Command::cargo_bin("nervess").unwrap()
}

fn json_out(cmd: &mut Command) -> Value {
    let out = cmd.assert().success().get_output().stdout.clone();
    serde_json::from_slice(&out).unwrap()
}

#[test]
fn a_tool_call_edits_and_saves_the_project() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("song.nervess");
    let r = json_out(
        nervess()
            .arg("call")
            .arg(&project)
            .arg("create_track")
            .arg(r#"{"instrument": "poly", "name": "Keys", "notes": "C4:1 E4:1 G4:2"}"#)
            .arg("--new"),
    );
    assert_eq!(r["changed"], true, "{r}");
    assert!(project.exists());
    let info = json_out(nervess().arg("info").arg(&project));
    assert_eq!(info["tracks"][0]["name"], "Keys");
    assert_eq!(info["tracks"][0]["notes"], 3);

    // A read-only tool saves nothing.
    let before = std::fs::read_to_string(&project).unwrap();
    let r = json_out(nervess().arg("call").arg(&project).arg("list_tracks"));
    assert_eq!(r["changed"], false);
    assert_eq!(r["saved"], Value::Null);
    assert_eq!(std::fs::read_to_string(&project).unwrap(), before);
}

#[test]
fn a_batch_runs_in_order_and_bad_calls_fail() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("song.nervess");
    let r = json_out(
        nervess()
            .arg("call")
            .arg(&project)
            .args(["--new", "--batch", "-"])
            .write_stdin(
                r#"[{"tool": "create_track", "arguments": {"instrument": "poly", "name": "A"}},
                    {"tool": "create_track", "arguments": {"instrument": "poly", "name": "B"}}]"#,
            ),
    );
    assert_eq!(r["result"].as_array().unwrap().len(), 2, "{r}");
    let info = json_out(nervess().arg("info").arg(&project));
    assert_eq!(info["tracks"].as_array().unwrap().len(), 2);

    nervess()
        .arg("call")
        .arg(&project)
        .arg("no_such_tool")
        .assert()
        .failure()
        .stderr(predicate::str::contains("no tool"));
    nervess()
        .arg("call")
        .arg(&project)
        .arg("create_track")
        .arg("{not json")
        .assert()
        .failure()
        .stderr(predicate::str::contains("not JSON"));
}

#[test]
fn tools_list_with_schemas() {
    let all = json_out(nervess().arg("tools"));
    let names: Vec<&str> = all
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"create_track"));
    assert!(all[0]["input_schema"].is_object());
    nervess()
        .args(["tools", "create_track", "--format", "md"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("## `create_track`")
                .and(predicate::str::contains("| `instrument` |")),
        );
}
