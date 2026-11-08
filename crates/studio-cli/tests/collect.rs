//! `nervess collect`: a project with audio from elsewhere becomes a self-contained folder.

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
fn audio_from_anywhere_is_copied_and_relinked() {
    let dir = tempfile::tempdir().unwrap();
    // A loop somewhere else on disk (an absolute path) and one next to the project.
    let elsewhere = tempfile::tempdir().unwrap();
    let src = dir.path().join("src.nervess");
    nervess()
        .arg("call")
        .arg(&src)
        .arg("create_track")
        .arg(r#"{"instrument": "poly", "notes": "C4:2"}"#)
        .arg("--new")
        .assert()
        .success();
    let loop_wav = elsewhere.path().join("loop.wav");
    nervess()
        .arg("render")
        .arg(&src)
        .arg("-o")
        .arg(&loop_wav)
        .args(["--tail", "0.2"])
        .assert()
        .success();
    std::fs::copy(&loop_wav, dir.path().join("loop.wav")).unwrap();

    let song = dir.path().join("song.nervess");
    let cmds = format!(
        r#"[{{"type":"add_track","name":"A","kind":"audio"}},
            {{"type":"add_audio_clip","track":"$0","start":0,"length":4,"source":{abs}}},
            {{"type":"add_audio_clip","track":"$0","start":4,"length":4,"source":"loop.wav"}}]"#,
        abs = serde_json::to_string(&loop_wav.to_string_lossy()).unwrap()
    );
    nervess()
        .arg("run")
        .arg(&song)
        .arg("-")
        .arg("--new")
        .write_stdin(cmds)
        .assert()
        .success();

    let out = dir.path().join("collected");
    let r = json_out(nervess().arg("collect").arg(&song).arg("-o").arg(&out));
    assert_eq!(r["files"].as_object().unwrap().len(), 2, "{r}");
    assert!(out.join("samples/loop.wav").exists());
    assert!(
        out.join("samples/loop 2.wav").exists(),
        "same name, another file"
    );
    // The collected project stands alone: move the originals away and it still validates.
    std::fs::remove_file(&loop_wav).unwrap();
    std::fs::remove_file(dir.path().join("loop.wav")).unwrap();
    let v = json_out(nervess().arg("validate").arg(out.join("song.nervess")));
    assert_eq!(v["validation"]["warnings"], 0, "{v}");

    // The originals are gone now: collecting the old project fails, unless allowed.
    nervess()
        .arg("collect")
        .arg(&song)
        .arg("-o")
        .arg(dir.path().join("again"))
        .assert()
        .failure()
        .stderr(predicate::str::contains("missing audio files"));
    nervess()
        .arg("collect")
        .arg(&song)
        .arg("-o")
        .arg(&out)
        .assert()
        .failure()
        .stderr(predicate::str::contains("not empty"));
}
