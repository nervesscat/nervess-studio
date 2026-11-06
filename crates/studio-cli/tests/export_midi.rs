//! `nervess export-midi --track` and `--split`.

use assert_cmd::Command;
use serde_json::Value;

fn nervess() -> Command {
    Command::cargo_bin("nervess").unwrap()
}

fn json_out(cmd: &mut Command) -> Value {
    let out = cmd.assert().success().get_output().stdout.clone();
    serde_json::from_slice(&out).unwrap()
}

#[test]
fn chosen_tracks_and_one_file_per_track() {
    let dir = tempfile::tempdir().unwrap();
    let song = dir.path().join("song.nervess");
    nervess()
        .arg("call")
        .arg(&song)
        .args(["--new", "--batch", "-"])
        .write_stdin(
            r#"[{"tool": "create_track", "arguments": {"instrument": "poly", "name": "Keys", "notes": "C4:1 E4:1"}},
                {"tool": "create_track", "arguments": {"instrument": "poly", "name": "Bass", "notes": "C2:2"}}]"#,
        )
        .assert()
        .success();
    let bass = dir.path().join("bass.mid");
    nervess()
        .arg("export-midi")
        .arg(&song)
        .arg("-o")
        .arg(&bass)
        .args(["--track", "bass"])
        .assert()
        .success();
    let back = dir.path().join("bass.nervess");
    let r = json_out(nervess().arg("midi").arg(&bass).arg("-o").arg(&back));
    assert_eq!(r["notes"], 1, "only the bass: {r}");

    let r = json_out(
        nervess()
            .arg("export-midi")
            .arg(&song)
            .arg("-o")
            .arg(dir.path().join("parts.mid"))
            .arg("--split"),
    );
    assert_eq!(r["files"].as_array().unwrap().len(), 2, "{r}");
    assert!(dir.path().join("parts 01 Keys.mid").exists());
    assert!(dir.path().join("parts 02 Bass.mid").exists());
    nervess()
        .arg("export-midi")
        .arg(&song)
        .args(["--track", "nope"])
        .assert()
        .failure();
}
