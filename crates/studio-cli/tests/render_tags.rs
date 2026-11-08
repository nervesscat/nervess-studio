//! Rendered files carry their title, artist and tempo.

use assert_cmd::Command;

fn nervess() -> Command {
    Command::cargo_bin("nervess").unwrap()
}

#[test]
fn flac_and_wav_renders_are_tagged() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("song.nervess");
    nervess()
        .arg("call")
        .arg(&project)
        .arg("create_track")
        .arg(r#"{"instrument": "poly", "name": "Keys", "notes": "C4:1"}"#)
        .arg("--new")
        .assert()
        .success();
    let flac = dir.path().join("mix.flac");
    nervess()
        .arg("render")
        .arg(&project)
        .arg("-o")
        .arg(&flac)
        .args(["--artist", "Nervess", "--stems", "--tail", "0.2"])
        .assert()
        .success();
    let r = claxon::FlacReader::open(&flac).unwrap();
    assert_eq!(r.get_tag("TITLE").next(), Some("song"));
    assert_eq!(r.get_tag("ARTIST").next(), Some("Nervess"));
    assert_eq!(r.get_tag("BPM").next(), Some("120"));
    let stem = claxon::FlacReader::open(dir.path().join("mix stems").join("01 Keys.flac")).unwrap();
    assert_eq!(stem.get_tag("TITLE").next(), Some("song - Keys"));

    let wav = dir.path().join("mix.wav");
    nervess()
        .arg("render")
        .arg(&project)
        .arg("-o")
        .arg(&wav)
        .args(["--title", "Night Drive", "--bits", "16", "--tail", "0.2"])
        .assert()
        .success();
    let b = std::fs::read(&wav).unwrap();
    assert!(String::from_utf8_lossy(&b).contains("Night Drive"));
    // Still a WAV every reader takes: analyze reads it back.
    nervess().arg("analyze").arg(&wav).assert().success();

    let bare = dir.path().join("bare.wav");
    nervess()
        .arg("render")
        .arg(&project)
        .arg("-o")
        .arg(&bare)
        .args(["--no-tags", "--tail", "0.2"])
        .assert()
        .success();
    assert!(!String::from_utf8_lossy(&std::fs::read(&bare).unwrap()).contains("LIST"));
}

#[test]
fn the_artist_comes_from_the_project_info_unless_given() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("credited.nervess");
    nervess()
        .arg("call")
        .arg(&project)
        .arg("create_track")
        .arg(r#"{"instrument": "poly", "name": "Keys", "notes": "C4:1"}"#)
        .arg("--new")
        .assert()
        .success();
    nervess()
        .arg("call")
        .arg(&project)
        .arg("set_project_info")
        .arg(r#"{"artist": "From The Info"}"#)
        .assert()
        .success();
    let flac = dir.path().join("mix.flac");
    nervess()
        .arg("render")
        .arg(&project)
        .arg("-o")
        .arg(&flac)
        .args(["--tail", "0.2"])
        .assert()
        .success();
    let r = claxon::FlacReader::open(&flac).unwrap();
    assert_eq!(r.get_tag("ARTIST").next(), Some("From The Info"));
    nervess()
        .arg("render")
        .arg(&project)
        .arg("-o")
        .arg(&flac)
        .args(["--artist", "Given", "--tail", "0.2"])
        .assert()
        .success();
    let r = claxon::FlacReader::open(&flac).unwrap();
    assert_eq!(r.get_tag("ARTIST").next(), Some("Given"));
}
