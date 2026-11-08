//! `nervess midi file.mid --info` describes a MIDI file without writing anything.

use assert_cmd::Command;

fn nervess() -> Command {
    Command::cargo_bin("nervess").unwrap()
}

#[test]
fn info_lists_parts_and_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let song = dir.path().join("song.nervess");
    nervess()
        .arg("call")
        .arg(&song)
        .args(["--new", "--batch", "-"])
        .write_stdin(
            r#"[{"tool": "create_track", "arguments": {"instrument": "poly", "name": "Keys", "notes": "C4:1 E4:1 G4:1"}},
                {"tool": "create_track", "arguments": {"instrument": "poly", "name": "Bass", "notes": "C2:2"}}]"#,
        )
        .assert()
        .success();
    let mid = dir.path().join("song.mid");
    nervess()
        .arg("export-midi")
        .arg(&song)
        .arg("-o")
        .arg(&mid)
        .assert()
        .success();
    let out = nervess()
        .arg("midi")
        .arg(&mid)
        .arg("--info")
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let v: serde_json::Value = serde_json::from_slice(&out).unwrap();
    let t = v["tracks"].as_array().unwrap();
    assert_eq!(t.len(), 2, "{v}");
    assert_eq!(v["notes"], 4);
    assert_eq!(t[0]["lowest"], 60);
    assert_eq!(t[0]["highest"], 67);
    // Without --info the default output (song.nervess, which exists) would be refused.
    nervess().arg("midi").arg(&mid).assert().failure();
}
