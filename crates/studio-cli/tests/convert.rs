//! `nervess convert` between formats, depths and rates.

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
fn a_render_converts_to_flac_at_44k_and_back() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("song.nervess");
    nervess()
        .arg("call")
        .arg(&project)
        .arg("create_track")
        .arg(r#"{"instrument": "poly", "notes": "A4:2"}"#)
        .arg("--new")
        .assert()
        .success();
    let wav = dir.path().join("mix.wav");
    nervess()
        .arg("render")
        .arg(&project)
        .arg("-o")
        .arg(&wav)
        .args(["--tail", "0.2"])
        .assert()
        .success();
    let src = json_out(nervess().arg("analyze").arg(&wav));

    let flac = dir.path().join("mix.flac");
    let r = json_out(
        nervess()
            .arg("convert")
            .arg(&wav)
            .arg(&flac)
            .args(["--rate", "44100", "--bits", "16"]),
    );
    let ratio: f64 = r["seconds"].as_f64().unwrap() / src["seconds"].as_f64().unwrap();
    assert!((ratio - 1.0).abs() < 0.001, "same length: {r}");
    let a = json_out(nervess().arg("analyze").arg(&flac));
    assert_eq!(a["sample_rate"], 44_100);
    let (la, ls) = (
        a["loudness_lufs"].as_f64().unwrap(),
        src["loudness_lufs"].as_f64().unwrap(),
    );
    assert!((la - ls).abs() < 0.3, "{la} vs {ls}");

    // Gain and mono, back to WAV; refuses to overwrite.
    let back = dir.path().join("back.wav");
    let r = json_out(
        nervess()
            .arg("convert")
            .arg(&flac)
            .arg(&back)
            .args(["--gain", "-6", "--mono"]),
    );
    // Folding to mono can only lower the peak further.
    assert!(
        r["peak_db"].as_f64().unwrap() <= a["peak_db"].as_f64().unwrap() - 5.9,
        "{r}"
    );
    nervess()
        .arg("convert")
        .arg(&flac)
        .arg(&back)
        .assert()
        .failure();
    nervess()
        .arg("convert")
        .arg(&flac)
        .arg(dir.path().join("x.flac"))
        .args(["--bits", "32f"])
        .assert()
        .failure();
}
