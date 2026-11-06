//! Controller scripts against messages as the hardware sends them.

use super::*;
use crate::midi::MidiMessage;

fn parse(bytes: &[u8]) -> MidiMessage {
    MidiMessage::parse(bytes).unwrap()
}

/// Runs a recorded stream (one message per entry) through the script for `port`.
fn play(port: &str, fixture: &[&[u8]]) -> (String, Vec<Option<SurfaceAction>>) {
    let lib = Library::default();
    let p = lib.detect(port).unwrap();
    let actions = fixture.iter().map(|b| p.interpret(&parse(b))).collect();
    (p.id.clone(), actions)
}

#[test]
fn every_builtin_script_parses_and_validates() {
    let all = builtin();
    assert_eq!(all.len(), 7);
    let mut ids: Vec<_> = all.iter().map(|p| p.id.as_str()).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), all.len(), "ids are unique");
    for p in &all {
        p.validate().unwrap();
        // Round trip: what the settings page saves loads back the same.
        let json = serde_json::to_string(p).unwrap();
        assert_eq!(&ControllerProfile::from_json(&json).unwrap(), p);
    }
}

#[test]
fn ports_pick_their_scripts_by_name_and_daw_ports_are_left_alone() {
    let lib = Library::default();
    let id = |port: &str| lib.detect(port).map(|p| p.id.as_str());
    assert_eq!(
        id("MPK mini 3:MPK mini 3 MIDI 1 24:0"),
        Some("akai.mpk-mini")
    );
    assert_eq!(id("MPKmini2"), Some("akai.mpk-mini"));
    assert_eq!(id("Arturia MiniLab mkII"), Some("arturia.minilab"));
    assert_eq!(id("Minilab3 MIDI"), Some("arturia.minilab"));
    assert_eq!(id("KeyLab Essential 61 mk3 MIDI"), Some("arturia.keylab"));
    assert_eq!(
        id("Launchkey Mini MK3 MIDI Port"),
        Some("novation.launchkey")
    );
    assert_eq!(
        id("nanoKONTROL2:nanoKONTROL2 _ CTRL 20:0"),
        Some("korg.nanokontrol2")
    );
    assert_eq!(id("Oxygen Pro 49"), Some("m-audio.oxygen"));
    assert_eq!(id("USB MIDI Keyboard"), Some(GENERIC), "unknown → generic");
    // The DAW port of a Launchkey is not its keys port: generic, not the Launchkey script.
    assert_eq!(id("Launchkey Mini MK3 DAW Port"), Some(GENERIC));
}

#[test]
fn nanokontrol2_faders_knobs_strip_buttons_and_transport() {
    // Recorded from a nanoKONTROL2 in its factory CC scene (channel 1).
    let fixture: &[&[u8]] = &[
        &[0xb0, 0x00, 0x40], // fader 1 to the middle
        &[0xb0, 0x13, 0x7f], // knob 4 all the way up
        &[0xb0, 0x30, 0x7f], // M button 1 pressed
        &[0xb0, 0x30, 0x00], // ... released
        &[0xb0, 0x29, 0x7f], // play pressed
        &[0xb0, 0x2d, 0x7f], // record pressed
        &[0xb0, 0x3b, 0x7f], // track >
        &[0xb0, 0x01, 0x10], // fader 2
        &[0x90, 0x3c, 0x40], // not something it claims
    ];
    let (id, a) = play("nanoKONTROL2 MIDI 1", fixture);
    assert_eq!(id, "korg.nanokontrol2");
    use ControlValue::Absolute;
    use SurfaceAction::*;
    assert_eq!(
        a,
        vec![
            Some(Fader {
                index: 0,
                value: Absolute(64)
            }),
            Some(Knob {
                index: 3,
                value: Absolute(127)
            }),
            Some(Strip {
                row: StripButton::Mute,
                index: 0,
                pressed: true
            }),
            Some(Strip {
                row: StripButton::Mute,
                index: 0,
                pressed: false
            }),
            Some(Button {
                button: super::Button::Play,
                pressed: true
            }),
            Some(Button {
                button: super::Button::Record,
                pressed: true
            }),
            Some(Button {
                button: super::Button::TrackNext,
                pressed: true
            }),
            Some(Fader {
                index: 1,
                value: Absolute(16)
            }),
            None,
        ]
    );
    let p = Library::default().get("korg.nanokontrol2").unwrap().clone();
    assert_eq!(p.led(super::Button::Play, true), Some([0xb0, 41, 127]));
    assert_eq!(
        p.strip_led(StripButton::Solo, 2, false),
        Some([0xb0, 34, 0])
    );
}

#[test]
fn pads_are_pads_only_on_their_channel_and_keys_still_play() {
    // An MPK mini: a pad on channel 10, then the same note from the keys on channel 1.
    let fixture: &[&[u8]] = &[
        &[0x99, 0x24, 0x64], // pad 1 hit
        &[0x89, 0x24, 0x00], // pad 1 released
        &[0x99, 0x2c, 0x7f], // pad 9 (bank B)
        &[0x90, 0x24, 0x50], // key C2: not a pad
        &[0xb0, 0x46, 0x20], // knob 1
        &[0xb0, 0x01, 0x40], // mod wheel: plays as usual
        &[0xe0, 0x00, 0x40], // pitch bend: plays as usual
    ];
    let (id, a) = play("MPK mini 3", fixture);
    assert_eq!(id, "akai.mpk-mini");
    use SurfaceAction::*;
    assert_eq!(
        a,
        vec![
            Some(Pad {
                index: 0,
                velocity: 100
            }),
            Some(Pad {
                index: 0,
                velocity: 0
            }),
            Some(Pad {
                index: 8,
                velocity: 127
            }),
            None,
            Some(Knob {
                index: 0,
                value: ControlValue::Absolute(32)
            }),
            None,
            None,
        ]
    );
}

#[test]
fn relative_encoders_decode_each_convention() {
    use ControlValue::Relative;
    assert_eq!(EncoderMode::RelativeOffset.decode(65), Relative(1));
    assert_eq!(EncoderMode::RelativeOffset.decode(60), Relative(-4));
    assert_eq!(EncoderMode::RelativeTwos.decode(3), Relative(3));
    assert_eq!(EncoderMode::RelativeTwos.decode(127), Relative(-1));
    assert_eq!(EncoderMode::RelativeTwos.decode(64), Relative(-64));
    assert_eq!(EncoderMode::RelativeSigned.decode(2), Relative(2));
    assert_eq!(EncoderMode::RelativeSigned.decode(0x41), Relative(-1));
    assert_eq!(EncoderMode::Absolute.decode(99), ControlValue::Absolute(99));
}

#[test]
fn user_scripts_load_from_a_folder_replace_builtins_and_bad_ones_are_reported() {
    let dir = std::env::temp_dir().join(format!("studio-io-scripts-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("mine.json"),
        r#"{"id":"me.box","name":"My box","match":["My Box"],
            "knobs":{"cc":[1,2],"channel":2,"mode":"relative_twos"},
            "buttons":{"play":{"note":94}}}"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("generic.json"),
        r#"{"id":"generic","name":"My generic","knobs":{"cc":[30]}}"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("clash.json"),
        r#"{"id":"x","name":"X","knobs":{"cc":[7]},"faders":{"cc":[7]}}"#,
    )
    .unwrap();
    std::fs::write(dir.join("junk.json"), "{").unwrap();
    std::fs::write(dir.join("readme.txt"), "not a script").unwrap();
    let mut lib = Library::default();
    let errors = lib.load_dir(&dir);
    std::fs::remove_dir_all(&dir).ok();
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert!(
        errors.iter().any(|e| e.contains("same message")),
        "{errors:?}"
    );
    assert_eq!(lib.get(GENERIC).unwrap().name, "My generic");
    assert_eq!(lib.all().len(), 8);
    let p = lib.detect("my box port 1").unwrap();
    assert_eq!(p.id, "me.box");
    assert_eq!(
        p.interpret(&parse(&[0xb1, 2, 126])),
        Some(SurfaceAction::Knob {
            index: 1,
            value: ControlValue::Relative(-2)
        })
    );
    assert_eq!(p.interpret(&parse(&[0xb0, 2, 126])), None, "wrong channel");
    assert_eq!(
        p.interpret(&parse(&[0x90, 94, 127])),
        Some(SurfaceAction::Button {
            button: super::Button::Play,
            pressed: true
        })
    );
    assert!(lib.load_dir(Path::new("/no/such/dir")).is_empty());
}

use std::path::Path;
