//! `nervess stems`: rendered stems back into a project that plays like the mix.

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
fn stems_round_trip_through_a_project() {
    let dir = tempfile::tempdir().unwrap();
    let song = dir.path().join("song.nervess");
    nervess()
        .arg("call")
        .arg(&song)
        .arg("--new")
        .args(["--batch", "-"])
        .write_stdin(
            r#"[{"tool": "create_track", "arguments": {"instrument": "poly", "name": "Keys", "notes": "C4:2"}},
                {"tool": "create_track", "arguments": {"instrument": "poly", "name": "Lead", "notes": "G4:2"}}]"#,
        )
        .assert()
        .success();
    let mix = dir.path().join("mix.wav");
    nervess()
        .arg("render")
        .arg(&song)
        .arg("-o")
        .arg(&mix)
        .args(["--stems", "--tail", "0.5"])
        .assert()
        .success();
    // One stem as FLAC, to check the decode-to-WAV path.
    let stems = dir.path().join("mix stems");
    nervess()
        .arg("convert")
        .arg(stems.join("02 Lead.wav"))
        .arg(stems.join("02 Lead.flac"))
        .assert()
        .success();
    std::fs::remove_file(stems.join("02 Lead.wav")).unwrap();

    let project = dir.path().join("from-stems.nervess");
    let r = json_out(
        nervess()
            .arg("stems")
            .arg(&stems)
            .arg("-o")
            .arg(&project)
            .args(["--tempo", "120"]),
    );
    let t = r["tracks"].as_array().unwrap();
    assert_eq!(t.len(), 2, "{r}");
    assert_eq!(t[0]["track"], "Keys");
    assert_eq!(t[1]["track"], "Lead");
    let v = json_out(nervess().arg("validate").arg(&project));
    assert_eq!(v["validation"]["ok"], true, "{v}");
    assert_eq!(
        v["validation"]["warnings"], 0,
        "the audio files are found: {v}"
    );

    // The stems project sounds like the mix.
    let a = json_out(nervess().arg("analyze").arg(&mix));
    let b = json_out(nervess().arg("analyze").arg(&project));
    let (la, lb) = (
        a["loudness_lufs"].as_f64().unwrap(),
        b["loudness_lufs"].as_f64().unwrap(),
    );
    assert!((la - lb).abs() < 1.0, "{la} vs {lb}");
}
