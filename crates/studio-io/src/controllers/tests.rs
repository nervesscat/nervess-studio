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
    assert_eq!(all.len(), 10);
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
    assert_eq!(id("X-Touch MIDI In"), Some("mackie.control"));
    assert_eq!(id("X-Touch Extender MIDI In"), Some("mackie.extender"));
    assert_eq!(id("MCU Pro XT USB"), Some("mackie.extender"));
    assert_eq!(id("Oxygen Pro 49 HUI"), Some("mackie.hui"));
    assert_eq!(id("KeyLab Essential 61 mk3 DAW"), Some("mackie.control"));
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
    assert_eq!(lib.all().len(), 11);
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

mod surfaces {
    use super::super::surface::*;
    use super::super::*;
    use studio_core::{Actor, Command, Id, Project, Session, Source, TrackKind};
    use studio_device::DeviceInfo;

    fn lookup(kind: &str) -> Option<&'static DeviceInfo> {
        studio_engine::device_info(kind)
    }

    fn run(s: &mut Session, c: Command) -> Vec<Id> {
        s.execute(&Actor::human(), Source::Ui, c).unwrap().created
    }

    /// A lead (synth.basic + an effect) and a drum track.
    fn studio() -> (Session, Id, Id, Id, Id) {
        let mut s = Session::new(Project::default());
        let track = |s: &mut Session, name: &str, kind: &str| {
            let t = run(
                s,
                Command::AddTrack {
                    name: name.into(),
                    kind: TrackKind::Instrument,
                    color: None,
                    index: None,
                },
            )[0];
            let d = run(
                s,
                Command::SetInstrument {
                    track: t,
                    kind: kind.into(),
                    name: None,
                },
            )[0];
            (t, d)
        };
        let (lead, synth) = track(&mut s, "Lead", "synth.basic");
        let (drums, _) = track(&mut s, "Drums", "synth.drums");
        let fx = run(
            &mut s,
            Command::AddEffect {
                track: Some(lead),
                kind: "fx.delay".into(),
                name: None,
                index: None,
            },
        )[0];
        (s, lead, synth, drums, fx)
    }

    fn surface(id: &str) -> Surface {
        Surface::new(Library::default().get(id).unwrap().clone())
    }

    /// Feeds raw bytes through the script and the surface, running the commands it asks for.
    fn feed(sf: &mut Surface, focus: &mut Focus, s: &mut Session, bytes: &[u8]) -> Vec<Outcome> {
        let msg = crate::midi::MidiMessage::parse(bytes).unwrap();
        let Some(a) = sf.profile.interpret(&msg) else {
            return Vec::new();
        };
        let out = sf.handle(a, focus, &s.project().clone(), &lookup);
        for o in &out {
            if let Outcome::Command { command, gesture } = o {
                s.execute_gesture(&Actor::human(), Source::Ui, command.clone(), gesture)
                    .unwrap();
            }
        }
        out
    }

    #[test]
    fn knobs_follow_the_focused_device_page_by_page_with_pickup() {
        let (mut s, lead, synth, _, fx) = studio();
        let mut sf = surface("akai.mpk-mini");
        let mut focus = Focus::default();
        focus.select(s.project(), None, Some(synth));
        assert_eq!(focus.track, Some(lead));
        let info = lookup("synth.basic").unwrap();
        let first = &info.params[0];
        let at =
            |s: &Session, d: Id, p: &str| s.project().device(d).unwrap().params.get(p).copied();
        // Knob 1 swept from the bottom: pickup waits for it to reach the value, then follows.
        for v in 0..=127u8 {
            feed(&mut sf, &mut focus, &mut s, &[0xb0, 70, v]);
        }
        let top = at(&s, synth, first.id).unwrap();
        assert!((top - first.max).abs() < 1e-3, "{top} vs {}", first.max);
        // The whole sweep is one undo step.
        assert!(s.undo(&Actor::human(), Source::Ui));
        assert_ne!(at(&s, synth, first.id), Some(top));
        // Next page: knob 1 is now the ninth parameter.
        let pages = page_count(info, 8);
        let out = feed(&mut sf, &mut focus, &mut s, &[0xb0, 70, 0]);
        assert!(out.is_empty() || matches!(&out[0], Outcome::Command { .. }));
        assert!(sf.view(&focus, s.project(), &lookup).pages == pages);
        // Device next moves to the delay (the track's next device), page 0.
        let mut nk = surface("korg.nanokontrol2");
        nk.profile.buttons.insert(
            Button::DeviceNext,
            Trigger {
                cc: Some(90),
                note: None,
                channel: None,
            },
        );
        let out = feed(&mut nk, &mut focus, &mut s, &[0xb0, 90, 127]);
        assert_eq!(out, vec![Outcome::Focus]);
        assert_eq!(focus.device, Some(fx));
        let view = nk.view(&focus, s.project(), &lookup);
        assert_eq!(
            view.knobs[0].label,
            lookup("fx.delay").unwrap().params[0].name
        );
    }

    #[test]
    fn faders_strips_and_banks_work_the_tracks_and_pads_play_the_drums() {
        let (mut s, lead, _, drums, _) = studio();
        let mut sf = surface("korg.nanokontrol2");
        let mut focus = Focus::default();
        // Fader 2 (drums) from where unity sits: picks up and moves the volume.
        let unity = (0.75f32 * 127.0).round() as u8;
        feed(&mut sf, &mut focus, &mut s, &[0xb0, 1, unity]);
        feed(&mut sf, &mut focus, &mut s, &[0xb0, 1, 127]);
        assert!((s.project().track(drums).unwrap().bus.volume_db - 6.0).abs() < 1e-3);
        // M 1 mutes the lead; S 2 solos the drums; R 1 arms the lead.
        feed(&mut sf, &mut focus, &mut s, &[0xb0, 48, 127]);
        feed(&mut sf, &mut focus, &mut s, &[0xb0, 48, 0]);
        feed(&mut sf, &mut focus, &mut s, &[0xb0, 33, 127]);
        feed(&mut sf, &mut focus, &mut s, &[0xb0, 64, 127]);
        let p = s.project();
        assert!(p.track(lead).unwrap().mute && p.track(drums).unwrap().solo);
        assert!(p.track(lead).unwrap().armed);
        // Knobs with nothing focused pan the bank.
        feed(&mut sf, &mut focus, &mut s, &[0xb0, 16, 64]);
        feed(&mut sf, &mut focus, &mut s, &[0xb0, 16, 0]);
        assert_eq!(s.project().track(lead).unwrap().bus.pan, -1.0);
        // Transport.
        assert_eq!(
            feed(&mut sf, &mut focus, &mut s, &[0xb0, 41, 127]),
            vec![Outcome::Transport(TransportAction::Play)]
        );
        assert!(feed(&mut sf, &mut focus, &mut s, &[0xb0, 41, 0]).is_empty());
        // Track > focuses the first track, then the drums.
        feed(&mut sf, &mut focus, &mut s, &[0xb0, 59, 127]);
        feed(&mut sf, &mut focus, &mut s, &[0xb0, 59, 127]);
        assert_eq!(focus.track, Some(drums));
        // Only two tracks: bank stays.
        feed(&mut sf, &mut focus, &mut s, &[0xb0, 59, 127]);
        assert_eq!(focus.bank, 0);
        // An MPK mini's pad plays its note on the drum track, whatever is focused.
        let mut mpk = surface("akai.mpk-mini");
        focus.select(s.project(), Some(lead), None);
        assert_eq!(
            feed(&mut mpk, &mut focus, &mut s, &[0x99, 38, 90]),
            vec![Outcome::Note {
                track: drums,
                pitch: 38,
                velocity: 90
            }]
        );
    }
}
