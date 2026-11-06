//! `nervess render` over several projects, and `--watch`.

use assert_cmd::Command;
use serde_json::Value;
use std::io::BufRead;
use std::path::Path;

fn nervess() -> Command {
    Command::cargo_bin("nervess").unwrap()
}

fn make(path: &Path, note: &str) {
    nervess()
        .arg("call")
        .arg(path)
        .arg("create_track")
        .arg(format!(r#"{{"instrument": "poly", "notes": "{note}:1"}}"#))
        .arg("--new")
        .assert()
        .success();
}

#[test]
fn several_projects_render_into_a_folder() {
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = (dir.path().join("a.nervess"), dir.path().join("b.nervess"));
    make(&a, "C4");
    make(&b, "E4");
    let out = dir.path().join("renders");
    let o = nervess()
        .arg("render")
        .arg(&a)
        .arg(&b)
        .arg("--out-dir")
        .arg(&out)
        .args(["--format", "flac", "--tail", "0.2"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let v: Value = serde_json::from_slice(&o).unwrap();
    assert_eq!(v.as_array().unwrap().len(), 2, "{v}");
    assert!(out.join("a.flac").exists() && out.join("b.flac").exists());
    nervess()
        .arg("render")
        .arg(&a)
        .arg(&b)
        .args(["-o", "x.wav"])
        .assert()
        .failure();
}

#[test]
fn watch_renders_again_when_the_project_changes() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.nervess");
    make(&a, "C4");
    let out = dir.path().join("a.wav");
    let mut child = std::process::Command::new(assert_cmd::cargo::cargo_bin("nervess"))
        .arg("render")
        .arg(&a)
        .arg("-o")
        .arg(&out)
        .args(["--watch", "--watch-count", "2", "--tail", "0.2"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let mut lines = std::io::BufReader::new(child.stdout.take().unwrap()).lines();
    let first: Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
    assert!(first["files"].is_array(), "{first}");
    // Edit the project (a newer mtime): it renders again and exits after the second.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    nervess()
        .arg("run")
        .arg(&a)
        .arg("-")
        .write_stdin(r#"{"type": "set_tempo", "bpm": 90}"#)
        .assert()
        .success();
    let second: Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
    assert!(
        second["files"][0]["seconds"].as_f64().unwrap()
            > first["files"][0]["seconds"].as_f64().unwrap()
    );
    assert!(child.wait().unwrap().success());
}
