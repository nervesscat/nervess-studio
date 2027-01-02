//! Live with fake ports: what a controller, a keyboard and a microphone do end to end.

use crate::fake::{FakeAudio, FakeMidi};
use crate::*;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use studio_core::{
    Actor, ClipContent, Command, Id, MappingTarget, Project, Session, Source, TrackKind,
};

#[derive(Default)]
struct FakeClock {
    pos: AtomicU64,
    playing: std::sync::atomic::AtomicBool,
    secs: AtomicU64,
}

impl FakeClock {
    fn at(&self, beats: f64) {
        self.pos.store(beats.to_bits(), Relaxed);
    }

    fn time(&self, seconds: f64) {
        self.secs.store(seconds.to_bits(), Relaxed);
    }
}

impl Clock for FakeClock {
    fn now(&self) -> ClockReading {
        let p = f64::from_bits(self.pos.load(Relaxed));
        ClockReading {
            playing: self.playing.load(Relaxed),
            counting_in: p < 0.0,
            position_beats: p,
        }
    }

    fn seconds(&self) -> f64 {
        f64::from_bits(self.secs.load(Relaxed))
    }
}

type Played = Arc<Mutex<Vec<(Id, u8, bool)>>>;

struct Sink(Played);

impl NoteSink for Sink {
    fn note_on(&mut self, track: Id, pitch: u8, _: f32) {
        self.0.lock().unwrap().push((track, pitch, true));
    }
    fn note_off(&mut self, track: Id, pitch: u8) {
        self.0.lock().unwrap().push((track, pitch, false));
    }
}

struct Rig {
    live: Live,
    events: Receiver<LiveEvent>,
    midi: FakeMidi,
    mic: FakeAudio,
    clock: Arc<FakeClock>,
    played: Played,
    session: Session,
    keys: Id,
    vox: Id,
}

fn dir() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("studio-io-live-{}", std::process::id()))
}

fn rig() -> Rig {
    let midi = FakeMidi::with_ports(&["Keystation", "Knobs"]);
    let mic = FakeAudio::new("Mic", 2, 48_000);
    let clock = Arc::new(FakeClock::default());
    let played: Played = Arc::default();
    let (live, events) = Live::new(LiveConfig {
        midi: Box::new(midi.clone()),
        audio: Box::new(mic.clone()),
        notes: Box::new(Sink(played.clone())),
        clock: clock.clone(),
        devices: Box::new(studio_engine::device_info),
        recordings_dir: dir(),
        hardware: false,
    });
    let mut session = Session::new(Project::default());
    let me = Actor::human();
    let mut add = |name: &str, kind| {
        session
            .execute(
                &me,
                Source::Ui,
                Command::AddTrack {
                    name: name.into(),
                    kind,
                    color: None,
                    index: None,
                },
            )
            .unwrap()
            .created[0]
    };
    let keys = add("Keys", TrackKind::Instrument);
    let vox = add("Vox", TrackKind::Audio);
    live.set_project(session.project());
    Rig {
        live,
        events,
        midi,
        mic,
        clock,
        played,
        session,
        keys,
        vox,
    }
}

impl Rig {
    fn run(&mut self, c: Command) {
        self.session
            .execute(&Actor::human(), Source::Ui, c)
            .unwrap();
        self.live.set_project(self.session.project());
    }

    fn arm(&mut self, track: Id, armed: bool) {
        self.run(Command::SetTrackArmed { track, armed });
    }

    fn drain(&self) -> Vec<LiveEvent> {
        self.events
            .try_iter()
            .filter(|e| !matches!(e, LiveEvent::Midi { .. } | LiveEvent::Status))
            .collect()
    }
}

#[test]
fn a_controller_plays_the_armed_track_and_the_note_off_follows_the_note() {
    let mut r = rig();
    r.live.connect_midi("Keystation").unwrap();
    assert!(r.live.connect_midi("Nope").is_err());
    let st = r.live.status();
    assert!(st.midi_inputs[0].connected && !st.midi_inputs[1].connected);

    r.midi.send("Keystation", &[0x90, 60, 100]);
    assert!(
        r.played.lock().unwrap().is_empty(),
        "nothing armed, no focus"
    );
    r.arm(r.keys, true);
    r.midi.send("Keystation", &[0x90, 60, 100]);
    // Disarmed while held: the note-off still reaches the track it went to.
    r.arm(r.keys, false);
    r.midi.send("Keystation", &[0x80, 60, 0]);
    let k = r.keys;
    assert_eq!(
        *r.played.lock().unwrap(),
        vec![(k, 60, true), (k, 60, false)]
    );

    // Sustain holds note-offs until the pedal comes up.
    r.played.lock().unwrap().clear();
    r.live.note(64, 0.8, true, Some(k));
    r.midi.send("Keystation", &[0xb0, 64, 127]);
    r.live.note(64, 0.0, false, None);
    assert_eq!(r.played.lock().unwrap().len(), 1);
    r.midi.send("Keystation", &[0xb0, 64, 0]);
    assert_eq!(
        *r.played.lock().unwrap(),
        vec![(k, 64, true), (k, 64, false)]
    );

    r.live.disconnect_midi("Keystation");
    assert_eq!(r.midi.open_count(), 0);
    assert!(!r.midi.send("Keystation", &[0x90, 60, 100]));
}

#[test]
fn an_unplugged_controller_releases_its_notes_and_reconnects_when_it_comes_back() {
    let mut r = rig();
    r.live.connect_midi("Keystation").unwrap();
    r.arm(r.keys, true);
    let k = r.keys;
    r.midi.send("Keystation", &[0x90, 60, 100]);
    r.midi.unplug("Keystation");
    r.live.rescan_midi().unwrap();
    // The note it was holding does not hang.
    assert_eq!(
        *r.played.lock().unwrap(),
        vec![(k, 60, true), (k, 60, false)]
    );
    let st = r.live.status();
    assert!(st.midi_inputs.iter().all(|p| p.id != "Keystation"));
    assert_eq!(r.midi.open_count(), 0);
    // Plugged back in: connected again without asking.
    r.midi.plug("Keystation");
    r.live.rescan_midi().unwrap();
    let st = r.live.status();
    assert!(st
        .midi_inputs
        .iter()
        .any(|p| p.id == "Keystation" && p.connected));
    assert!(r.midi.send("Keystation", &[0x90, 62, 100]));
    // Disconnected by hand, it stays disconnected across a replug.
    r.live.disconnect_midi("Keystation");
    r.midi.unplug("Keystation");
    r.live.rescan_midi().unwrap();
    r.midi.plug("Keystation");
    r.live.rescan_midi().unwrap();
    assert_eq!(r.midi.open_count(), 0);
}

#[test]
fn all_notes_off_releases_held_and_sustained_notes_and_is_never_learnt() {
    let mut r = rig();
    r.live.connect_midi("Keystation").unwrap();
    r.arm(r.keys, true);
    let k = r.keys;
    r.midi.send("Keystation", &[0xb0, 64, 127]); // sustain down
    r.midi.send("Keystation", &[0x90, 60, 100]);
    r.midi.send("Keystation", &[0x80, 60, 0]); // held by the pedal
    r.midi.send("Keystation", &[0x90, 64, 100]); // still down
    r.live
        .learn(Some(MappingTarget::TrackVolume { track: k }))
        .unwrap();
    r.midi.send("Keystation", &[0xb0, 123, 0]); // All Notes Off
    let mut played = r.played.lock().unwrap().clone();
    played.sort();
    assert_eq!(
        played,
        vec![(k, 60, false), (k, 60, true), (k, 64, false), (k, 64, true)]
    );
    // Learn is still waiting for a real control, and the pedal is up again.
    assert!(r.live.status().learn.is_some());
    assert!(r.drain().is_empty());
    r.played.lock().unwrap().clear();
    r.midi.send("Keystation", &[0x90, 67, 100]);
    r.midi.send("Keystation", &[0x80, 67, 0]);
    assert_eq!(
        *r.played.lock().unwrap(),
        vec![(k, 67, true), (k, 67, false)]
    );
    // Reset All Controllers (121) and Local Control (122) leave notes alone.
    r.midi.send("Keystation", &[0x90, 69, 100]);
    r.midi.send("Keystation", &[0xb0, 121, 0]);
    assert_eq!(r.played.lock().unwrap().len(), 3);
}

#[test]
fn midi_learn_maps_a_cc_then_the_knob_drives_the_target_as_one_gesture() {
    let mut r = rig();
    r.live.connect_midi("Knobs").unwrap();
    let target = MappingTarget::TrackVolume { track: r.keys };
    r.live.learn(Some(target.clone())).unwrap();
    assert_eq!(r.live.status().learn, Some(target.clone()));
    assert!(r
        .live
        .learn(Some(MappingTarget::TrackPan { track: 999 }))
        .is_err());
    r.midi.send("Knobs", &[0xb2, 21, 10]);
    let ev = r.drain();
    let LiveEvent::Learned { command } = &ev[0] else {
        panic!("{ev:?}")
    };
    assert_eq!(
        *command,
        Command::AddMidiMapping {
            channel: Some(2),
            cc: 21,
            target,
            min: None,
            max: None
        }
    );
    r.run(command.clone());
    assert_eq!(r.live.status().learn, None);

    // Now the knob moves the fader: each step a gesture of that mapping.
    for v in [20, 60, 90] {
        r.midi.send("Knobs", &[0xb2, 21, v]);
    }
    r.midi.send("Knobs", &[0xb3, 21, 50]); // another channel: not mapped
    let ev = r.drain();
    assert_eq!(ev.len(), 3, "{ev:?}");
    let me = Actor::human();
    for e in ev {
        let LiveEvent::Control { command, gesture } = e else {
            panic!()
        };
        assert!(gesture.starts_with("midi-mapping:"));
        r.session
            .execute_gesture(&me, Source::Ui, command, &gesture)
            .unwrap();
    }
    let vol = r.session.project().track(r.keys).unwrap().bus.volume_db;
    assert!(vol > -6.0 && vol < 0.0, "{vol}");
    // One undo step back to before the sweep (the mapping stays).
    r.session.undo(&me, Source::Ui);
    assert_eq!(
        r.session.project().track(r.keys).unwrap().bus.volume_db,
        0.0
    );
    assert_eq!(r.session.project().midi_mappings.len(), 1);
}

#[test]
fn a_mapped_button_flips_on_the_press_only() {
    let mut r = rig();
    r.live.connect_midi("Knobs").unwrap();
    r.run(Command::AddMidiMapping {
        channel: None,
        cc: 30,
        target: MappingTarget::TrackMute { track: r.keys },
        min: None,
        max: None,
    });
    r.midi.send("Knobs", &[0xb0, 30, 127]);
    r.midi.send("Knobs", &[0xb0, 30, 127]);
    r.midi.send("Knobs", &[0xb0, 30, 0]);
    let ev = r.drain();
    assert_eq!(ev.len(), 1, "{ev:?}");
}

#[test]
fn recording_with_a_count_in_lands_the_played_notes_as_one_command() {
    let mut r = rig();
    assert!(r.live.start_recording().is_err(), "nothing armed");
    r.arm(r.keys, true);
    r.run(Command::SetMetronome {
        metronome: studio_core::Metronome {
            count_in_bars: 1,
            ..Default::default()
        },
    });
    r.clock.at(2.0);
    let start = r.live.start_recording().unwrap();
    assert_eq!((start.start, start.count_in_beats), (2.0, 4.0));
    r.clock.at(-2.0);
    assert_eq!(r.live.status().state, RecordState::CountIn);
    r.clock.at(2.5);
    r.live.note(60, 0.9, true, None);
    r.clock.at(3.0);
    r.live.note(60, 0.0, false, None);
    r.clock.at(3.5);
    r.live.note(67, 0.7, true, None);
    r.clock.at(4.0);
    assert_eq!(r.live.status().state, RecordState::Recording);
    let rec = r.live.stop_recording().unwrap();
    assert_eq!(rec.detail["midi"]["notes"], 2);
    assert_eq!(rec.commands.len(), 1);
    r.session
        .execute_batch(&Actor::human(), Source::Ui, rec.commands)
        .unwrap();
    let clip = &r.session.project().clips[0];
    assert_eq!((clip.start, clip.length), (2.0, 2.0));
    let ClipContent::Midi { notes } = &clip.content else {
        panic!()
    };
    let n: Vec<_> = notes.iter().map(|n| (n.pitch, n.start, n.length)).collect();
    assert_eq!(n, vec![(60, 0.5, 0.5), (67, 1.5, 0.5)]);
    assert_eq!(r.live.status().state, RecordState::Idle);
}

#[test]
fn an_audio_track_records_the_selected_input_to_a_wav_clip() {
    let mut r = rig();
    r.arm(r.vox, true);
    assert!(r.live.start_recording().is_err(), "no input selected");
    r.live
        .set_audio_input(Some(AudioInputChoice {
            device: "Mic".into(),
            first_channel: 1,
            stereo: false,
        }))
        .unwrap();
    // The hook monitors the input once installed.
    let _hook = r.live.audio_hook(48_000.0);
    r.live.set_monitoring(true);
    r.run(Command::SetMetronome {
        metronome: studio_core::Metronome {
            count_in_bars: 0,
            ..Default::default()
        },
    });
    r.clock.at(0.0);
    r.clock.playing.store(true, Relaxed);
    let start = r.live.start_recording().unwrap();
    assert!(start.was_playing && start.count_in_beats == 0.0);
    let block: Vec<f32> = (0..2 * 480)
        .map(|i| if i % 2 == 1 { 0.5 } else { 0.0 })
        .collect();
    for _ in 0..100 {
        r.mic.feed(&block);
        r.live.tick().unwrap();
    }
    r.clock.at(2.0);
    assert!(r.live.status().input_peak[0] > 0.4);
    let rec = r.live.stop_recording().unwrap();
    let file = rec.detail["audio"]["file"].as_str().unwrap().to_string();
    r.session
        .execute_batch(&Actor::human(), Source::Ui, rec.commands)
        .unwrap();
    let clip = &r.session.project().clips[0];
    assert_eq!(clip.track, r.vox);
    assert!((clip.length - 2.0).abs() < 1e-3);
    let reader = hound::WavReader::open(&file).unwrap();
    assert_eq!(reader.len(), 48_000);
    let s: Vec<f32> = reader
        .into_samples::<f32>()
        .take(10)
        .map(|s| s.unwrap())
        .collect();
    assert!(s.iter().all(|x| *x == 0.5), "channel 1 recorded");
    let _ = std::fs::remove_file(file);
}

#[test]
fn capture_lands_the_last_phrase_played_while_not_recording_as_one_undo_step() {
    let mut r = rig();
    let k = r.keys;
    assert!(
        r.live.capture(None, None).is_err(),
        "nothing armed, no focus"
    );
    assert_eq!(r.live.capture(Some(k), None), Ok(None), "nothing played");
    assert!(r.live.capture(Some(r.vox), None).is_err());
    r.arm(k, true);
    // An old phrase, then a gap, then the one to capture; transport stopped at beat 5.2.
    r.clock.at(5.2);
    let mut play = |pitch, on: f64, off: f64| {
        r.clock.time(on);
        r.live.note(pitch, 0.8, true, None);
        r.clock.time(off);
        r.live.note(pitch, 0.0, false, None);
    };
    play(48, 0.0, 0.2);
    play(60, 10.0, 10.5);
    play(64, 10.5, 11.0);
    r.clock.time(20.0);
    assert_eq!(r.live.status().capture_notes, 2);
    assert!(
        r.events.try_iter().any(|e| matches!(e, LiveEvent::Status)),
        "the count of notes to capture is told as they are played"
    );
    let cap = r.live.capture(None, None).unwrap().unwrap();
    assert_eq!(cap.detail["midi"]["notes"], 2);
    assert_eq!(r.live.status().capture_notes, 1, "the older phrase is next");
    let me = Actor::human();
    r.session
        .execute_batch(&me, Source::Ui, cap.commands)
        .unwrap();
    let clip = &r.session.project().clips[0];
    assert_eq!((clip.track, clip.start), (k, 4.0));
    let ClipContent::Midi { notes } = &clip.content else {
        panic!()
    };
    // The first note on the playhead's nearest beat (5), the next half a second later.
    let bps = r.session.project().tempo_bpm / 60.0;
    assert_eq!(notes[0].pitch, 60);
    assert!((notes[0].start - 1.0).abs() < 1e-9);
    assert!((notes[1].start - (1.0 + 0.5 * bps)).abs() < 1e-9);
    r.session.undo(&me, Source::Ui);
    assert!(r.session.project().clips.is_empty());

    // While recording, notes go to the recording, not the capture buffer.
    r.live.set_project(r.session.project());
    r.live.capture(None, None).unwrap();
    assert_eq!(r.live.status().capture_notes, 0);
    r.clock.at(0.0);
    r.live.start_recording().unwrap();
    r.live.note(60, 0.8, true, None);
    r.live.note(60, 0.0, false, None);
    assert!(r.live.capture(None, None).is_err());
    r.live.stop_recording().unwrap();
    assert_eq!(r.live.status().capture_notes, 0);
}

#[test]
fn the_midi_monitor_shows_every_input_including_what_live_input_ignores() {
    let mut r = rig();
    r.arm(r.keys, true);
    r.live.connect_midi("Keystation").unwrap();
    r.live.connect_midi("Knobs").unwrap();
    r.midi.send("Keystation", &[0x90, 60, 100]);
    r.midi.send("Knobs", &[0xc2, 7]);
    r.midi.send("Knobs", &[0xd0, 40]);
    r.midi.send("Keystation", &[0x80, 60, 0]);
    let page = r.live.midi_monitor(0);
    let seen: Vec<(&str, Decoded)> = page
        .messages
        .iter()
        .map(|m| (m.port.as_str(), m.decoded))
        .collect();
    assert_eq!(
        seen,
        vec![
            (
                "Keystation",
                Decoded::NoteOn {
                    channel: 1,
                    note: 60,
                    velocity: 100
                }
            ),
            (
                "Knobs",
                Decoded::ProgramChange {
                    channel: 3,
                    program: 7
                }
            ),
            (
                "Knobs",
                Decoded::ChannelPressure {
                    channel: 1,
                    value: 40
                }
            ),
            (
                "Keystation",
                Decoded::NoteOff {
                    channel: 1,
                    note: 60,
                    velocity: 0
                }
            ),
        ]
    );
    // Monitoring changes nothing about playing: the note still sounded and stopped.
    assert_eq!(
        *r.played.lock().unwrap(),
        vec![(r.keys, 60, true), (r.keys, 60, false)]
    );
    assert_eq!(r.live.midi_monitor(page.next).messages, vec![]);
    // A port connected again keeps its name in the monitor.
    r.live.disconnect_midi("Knobs");
    r.live.connect_midi("Knobs").unwrap();
    r.midi.send("Knobs", &[0xe0, 0, 0]);
    let more = r.live.midi_monitor(page.next).messages;
    assert_eq!(more.len(), 1);
    assert_eq!(more[0].port, "Knobs");
}

#[test]
fn monitoring_auto_follows_the_armed_audio_tracks_and_the_transport() {
    let mut r = rig();
    r.live
        .set_audio_input(Some(AudioInputChoice {
            device: "Mic".into(),
            first_channel: 0,
            stereo: true,
        }))
        .unwrap();
    let _hook = r.live.audio_hook(48_000.0);
    let mode = |r: &Rig, monitor| {
        r.live.set_settings(RecordSettings {
            monitor,
            ..r.live.settings()
        });
        r.live.tick().unwrap();
        r.live.status().monitoring
    };
    assert!(!mode(&r, MonitorMode::Off));
    assert!(mode(&r, MonitorMode::On));
    // Auto: nothing armed, nothing heard; armed and stopped, heard.
    assert!(!mode(&r, MonitorMode::Auto));
    r.arm(r.vox, true);
    r.live.tick().unwrap();
    assert!(r.live.status().monitoring);
    // Playing back without recording: the track's audio is heard, not the input.
    r.clock.playing.store(true, Relaxed);
    r.live.tick().unwrap();
    assert!(!r.live.status().monitoring);
    // Recording: the input again.
    r.run(Command::SetMetronome {
        metronome: studio_core::Metronome {
            count_in_bars: 0,
            ..Default::default()
        },
    });
    r.live.start_recording().unwrap();
    assert!(r.live.status().monitoring);
    r.live.stop_recording().unwrap();
    r.live.tick().unwrap();
    assert!(!r.live.status().monitoring);
    // The old switch still works and sets the mode.
    r.live.set_monitoring(true);
    assert_eq!(r.live.settings().monitor, MonitorMode::On);
    assert!(r.live.status().monitoring);
    // An instrument track armed alone does not open the input in Auto.
    r.arm(r.vox, false);
    r.arm(r.keys, true);
    r.clock.playing.store(false, Relaxed);
    assert!(!mode(&r, MonitorMode::Auto));
}

#[test]
fn midi_latency_compensation_lands_notes_earlier() {
    let mut r = rig();
    r.arm(r.keys, true);
    r.live.set_settings(RecordSettings {
        count_in: false,
        midi_offset_ms: 250.0, // half a beat at 120 bpm
        ..RecordSettings::default()
    });
    r.clock.at(0.0);
    r.clock.playing.store(true, Relaxed);
    r.live.start_recording().unwrap();
    r.clock.at(2.5);
    r.live.note(60, 0.9, true, None);
    r.clock.at(3.5);
    r.live.note(60, 0.0, false, None);
    r.clock.at(4.0);
    let rec = r.live.stop_recording().unwrap();
    let Command::RecordMidi { takes, .. } = &rec.commands[0] else {
        panic!("{:?}", rec.commands)
    };
    let n = &takes[0][0];
    assert!((n.start - 2.0).abs() < 1e-9, "{}", n.start);
    assert!((n.length - 1.0).abs() < 1e-9, "{}", n.length);
}

#[test]
fn pre_roll_plays_bars_before_the_point_and_keeps_only_what_follows_it() {
    let mut r = rig();
    r.arm(r.keys, true);
    // A loop around the point: the run-up inside it is not a wrap.
    r.run(Command::SetLoopRegion {
        region: Some((4.0, 12.0)),
    });
    r.live.set_settings(RecordSettings {
        pre_roll_bars: 1,
        ..RecordSettings::default()
    });
    r.clock.at(8.0);
    let start = r.live.start_recording().unwrap();
    assert_eq!(start.play_from, Some(4.0));
    assert_eq!(start.count_in_beats, 0.0, "pre-roll replaces the count-in");
    r.clock.playing.store(true, Relaxed);
    r.clock.at(4.0);
    r.live.tick().unwrap();
    r.clock.at(5.0);
    r.live.note(60, 0.9, true, None); // in the pre-roll: not kept
    r.clock.at(6.0);
    r.live.note(60, 0.0, false, None);
    r.clock.at(9.0);
    r.live.note(64, 0.9, true, None);
    r.clock.at(10.0);
    r.live.note(64, 0.0, false, None);
    r.live.tick().unwrap();
    let rec = r.live.stop_recording().unwrap();
    assert_eq!(rec.detail["midi"]["passes"], 1, "{}", rec.detail);
    let Command::RecordMidi { start, takes, .. } = &rec.commands[0] else {
        panic!("{:?}", rec.commands)
    };
    assert_eq!(*start, 8.0);
    assert_eq!(takes.len(), 1);
    let n: Vec<_> = takes[0].iter().map(|n| (n.pitch, n.start)).collect();
    assert_eq!(n, vec![(64, 1.0)]);
    // At the very top there is nothing to pre-roll: the count-in applies as before.
    r.clock.playing.store(false, Relaxed);
    r.clock.at(0.0);
    let s = r.live.start_recording().unwrap();
    assert_eq!(s.play_from, None);
    r.live.stop_recording().unwrap();
}

#[test]
fn an_input_route_filters_remaps_and_transposes_what_plays() {
    use crate::input_route::{InputRoute, MessageKind};
    let mut r = rig();
    r.live.connect_midi("Keystation").unwrap();
    r.arm(r.keys, true);
    let k = r.keys;
    r.live
        .set_input_route(
            "Keystation",
            InputRoute {
                channels: vec![2],
                block: vec![MessageKind::Cc],
                transpose: -12,
                ..Default::default()
            },
        )
        .unwrap();
    r.midi.send("Keystation", &[0x90, 60, 100]); // channel 1: filtered out
    r.midi.send("Keystation", &[0x91, 72, 100]); // channel 2: plays an octave down
    r.midi.send("Keystation", &[0xb1, 64, 127]); // a CC: blocked, so no pedal
    r.midi.send("Keystation", &[0x81, 72, 0]);
    assert_eq!(
        *r.played.lock().unwrap(),
        vec![(k, 60, true), (k, 60, false)]
    );
    let st = r.live.status();
    let port = st
        .midi_inputs
        .iter()
        .find(|p| p.id == "Keystation")
        .unwrap();
    assert_eq!(port.route.transpose, -12);
    // The monitor still shows everything that arrived.
    assert_eq!(r.live.midi_monitor(0).messages.len(), 4);
    // Bad settings are refused; the plain route takes the filter away.
    assert!(r
        .live
        .set_input_route(
            "Keystation",
            InputRoute {
                channel: Some(0),
                ..Default::default()
            }
        )
        .is_err());
    r.live
        .set_input_route("Keystation", InputRoute::default())
        .unwrap();
    r.played.lock().unwrap().clear();
    r.midi.send("Keystation", &[0x90, 64, 100]);
    assert_eq!(*r.played.lock().unwrap(), vec![(k, 64, true)]);
}

#[test]
fn step_input_writes_chords_at_the_cursor_and_follows_the_keys_not_the_pedal() {
    let mut r = rig();
    r.run(Command::AddMidiClip {
        track: r.keys,
        start: 4.0,
        length: 4.0,
        name: None,
    });
    let clip = r.session.project().clips[0].id;
    let input = StepInput {
        clip,
        cursor: 0.0,
        step: 0.5,
        gate: 1.0,
    };
    assert!(r
        .live
        .set_step_input(Some(StepInput { clip: 999, ..input }))
        .is_err());
    r.live.set_step_input(Some(input)).unwrap();
    r.live.connect_midi("Keystation").unwrap();
    r.midi.send("Keystation", &[0xb0, 64, 127]); // pedal down: ignored by step input
    for (p, on) in [
        (60, true),
        (64, true),
        (60, false),
        (64, false),
        (67, true),
        (67, false),
    ] {
        r.live.note(p, 0.8, on, None);
    }
    r.live.step_advance(1).unwrap(); // a rest
    r.live.note(72, 0.8, true, None);
    r.live.note(72, 0.0, false, None);
    let steps: Vec<Command> = r
        .events
        .try_iter()
        .filter_map(|e| match e {
            LiveEvent::Step { command } => Some(command),
            _ => None,
        })
        .collect();
    assert_eq!(steps.len(), 3);
    for c in steps {
        r.run(c);
    }
    let ClipContent::Midi { notes } = &r.session.project().clips[0].content else {
        panic!()
    };
    let n: Vec<_> = notes.iter().map(|n| (n.pitch, n.start)).collect();
    assert_eq!(n, vec![(60, 0.0), (64, 0.0), (67, 0.5), (72, 1.5)]);
    assert_eq!(r.live.status().step_input.unwrap().cursor, 2.0);
    // The clip removed: step input goes off.
    r.run(Command::RemoveClip { clip });
    assert!(r.live.status().step_input.is_none());
}

#[test]
fn the_transport_follows_an_external_clock_master() {
    use crate::sync::ClockEvent;
    let mut r = rig();
    r.live.connect_midi("Knobs").unwrap();
    r.live.set_clock_in(Some("Knobs".into()));
    r.drain();
    // A drum machine at 100 BPM: a tick every 25 ms.
    fn tick(r: &Rig, t: &mut u64, n: u32) {
        for _ in 0..n {
            *t += 25_000;
            r.midi.send_at("Knobs", *t, &[0xf8]);
        }
    }
    let mut t = 0u64;
    tick(&r, &mut t, 48);
    r.midi.send_at("Knobs", t, &[0xfa]);
    tick(&r, &mut t, 24);
    r.midi.send_at("Knobs", t, &[0xfc]);
    let syncs: Vec<_> = r
        .drain()
        .into_iter()
        .filter_map(|e| match e {
            LiveEvent::Sync { event, bpm } => Some((event, bpm)),
            _ => None,
        })
        .collect();
    assert_eq!(syncs.len(), 2, "{syncs:?}");
    assert_eq!(syncs[0].0, ClockEvent::Started { beat: 0.0 });
    assert_eq!(syncs[0].1, Some(100.0));
    assert_eq!(syncs[1].0, ClockEvent::Stopped { beat: 1.0 });
    let st = r.live.status();
    let c = st.clock_in.unwrap();
    assert_eq!(
        (c.port.as_str(), c.running, c.bpm),
        ("Knobs", false, Some(100.0))
    );
    // Clock plays nothing and stays out of the monitor; Start and Stop are shown.
    assert!(r.played.lock().unwrap().is_empty());
    assert_eq!(r.live.midi_monitor(0).messages.len(), 2);
    // Not the master any more: clock is ignored.
    r.live.set_clock_in(None);
    r.midi.send_at("Knobs", t, &[0xfa]);
    assert!(!r
        .drain()
        .iter()
        .any(|e| matches!(e, LiveEvent::Sync { .. })));
}

#[test]
fn the_transport_follows_a_master_timecode_when_asked() {
    use crate::sync::{mtc_quarter_frames, MtcRate, Timecode, TimecodeEvent};
    let mut r = rig();
    r.live.connect_midi("Knobs").unwrap();
    r.live.set_clock_in(Some("Knobs".into()));
    r.live.set_timecode_follow(true);
    r.drain();
    // A master at 25 fps, from 10 s: two cycles of quarter frames.
    for cycle in 0..2 {
        let tc = Timecode::from_seconds(10.0 + cycle as f64 * 0.08, MtcRate::Fps25);
        for q in mtc_quarter_frames(&tc) {
            r.midi.send("Knobs", &q);
        }
    }
    let events: Vec<TimecodeEvent> = r
        .drain()
        .into_iter()
        .filter_map(|e| match e {
            LiveEvent::Timecode { event } => Some(event),
            _ => None,
        })
        .collect();
    assert!(
        matches!(events.first(), Some(TimecodeEvent::Started { seconds }) if (seconds - 10.08).abs() < 0.05),
        "{events:?}"
    );
    assert!(r.live.status().clock_in.unwrap().timecode);
    // The master's clock is not followed while its timecode is.
    r.midi.send("Knobs", &[0xfa]);
    assert!(!r
        .drain()
        .iter()
        .any(|e| matches!(e, LiveEvent::Sync { .. })));
    // Its quarter frames stop: the transport is told, once the stop window has passed.
    std::thread::sleep(std::time::Duration::from_millis(350));
    r.live.poll_timecode();
    assert!(r.drain().iter().any(|e| matches!(
        e,
        LiveEvent::Timecode {
            event: TimecodeEvent::Stopped { .. }
        }
    )));
    // Following off: the clock is what counts again.
    r.live.set_timecode_follow(false);
    assert!(!r.live.status().clock_in.unwrap().timecode);
}

#[test]
fn the_status_says_what_latency_recordings_compensate() {
    let r = rig();
    assert_eq!(r.live.status().latency, RecordLatency::default());
    r.mic.set_latency(480);
    r.live
        .set_audio_input(Some(AudioInputChoice {
            device: "Mic".into(),
            first_channel: 0,
            stereo: true,
        }))
        .unwrap();
    let (c, _p) = studio_engine::realtime::channel(48_000.0);
    r.live.set_output(c.monitor(), 48_000);
    let l = r.live.status().latency;
    assert_eq!(l.input_ms, Some(10.0));
    assert_eq!(l.output_ms, None, "the output has not called back");
    assert_eq!(l.compensation_ms, 10.0);
}
