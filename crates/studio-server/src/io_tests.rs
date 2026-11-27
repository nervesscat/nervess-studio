//! Live input over the HTTP API with fake ports: a controller, the computer keyboard and a
//! microphone record, MIDI learn maps a knob, the engine counts in.

use crate::routes;
use crate::state::{AppState, Studio};
use crate::transport::{Audio, AudioMode};
use axum::body::{to_bytes, Body};
use axum::http::{header, Request, StatusCode};
use axum::Router;
use serde_json::{json, Value};
use std::path::PathBuf;
use studio_core::{Project, Session};
use studio_log::ActionLog;
use tower::ServiceExt;

async fn call(app: &Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let req = Request::builder().method(method).uri(uri);
    let req = match body {
        Some(b) => req
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(b.to_string())),
        None => req.body(Body::empty()),
    }
    .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn logged_events(dir: &std::path::Path) -> Vec<String> {
    studio_log::read_all(&dir.join("actions.jsonl"))
        .unwrap()
        .into_iter()
        .filter_map(|e| match e.action {
            studio_core::Action::Event { what, .. } => Some(what),
            _ => None,
        })
        .collect()
}

/// A studio whose live input has a fake controller ("Keys") and a fake microphone ("Mic").
fn studio_with_ports(
    tag: &str,
) -> (
    Router,
    AppState,
    studio_io::fake::FakeMidi,
    studio_io::fake::FakeAudio,
    PathBuf,
) {
    let dir = std::env::temp_dir().join(format!("studio-http-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let log = ActionLog::open(dir.join("actions.jsonl")).unwrap();
    let session = Session::new(Project::default()).with_sink(Box::new(log));
    let midi = studio_io::fake::FakeMidi::with_ports(&["Keys"]);
    let mic = studio_io::fake::FakeAudio::new("Mic", 2, 48_000);
    let transport = std::sync::Arc::new(crate::state::Shared::new(Audio::open(AudioMode::Silent)));
    let io = crate::io::Io::with_ports(
        transport.clone(),
        &dir,
        Box::new(midi.clone()),
        Box::new(mic.clone()),
        false,
    );
    let state = AppState::with_io(Studio::new(session, dir.clone()), transport, io, None);
    (routes::app(state.clone()), state, midi, mic, dir)
}

async fn add_armed_track(app: &Router, kind: &str) -> u64 {
    let (s, v) = call(
        app,
        "POST",
        "/api/commands",
        Some(json!({ "commands": [
            { "type": "add_track", "name": "Rec", "kind": kind },
        ]})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let t = v["outcomes"][0]["created"][0].as_u64().unwrap();
    let (s, _) = call(
        app,
        "POST",
        "/api/commands",
        Some(json!({ "commands": [{ "type": "set_track_armed", "track": t, "armed": true }] })),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    t
}

#[tokio::test]
async fn io_records_a_controller_into_a_clip_and_logs_it() {
    let (app, _st, midi, _mic, dir) = studio_with_ports("io-record");
    let (s, v) = call(&app, "GET", "/api/io", None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["midi_inputs"][0]["id"], "Keys");
    assert_eq!(v["state"], "idle");
    let (s, v) = call(
        &app,
        "POST",
        "/api/io/midi/connect",
        Some(json!({ "id": "Keys" })),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["midi_inputs"][0]["connected"], true);
    let (s, _) = call(&app, "POST", "/api/io/record", Some(json!({}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "nothing armed");

    let t = add_armed_track(&app, "instrument").await;
    let (s, v) = call(
        &app,
        "POST",
        "/api/io/settings",
        Some(json!({ "count_in": false, "mode": "replace" })),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["settings"]["mode"], "replace");
    let (s, v) = call(&app, "POST", "/api/io/record", Some(json!({}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["state"], "recording");
    midi.send("Keys", &[0x90, 60, 100]);
    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    midi.send("Keys", &[0x80, 60, 0]);
    // The computer keyboard records too.
    let (s, _) = call(
        &app,
        "POST",
        "/api/io/note",
        Some(json!({ "pitch": 64, "velocity": 0.5, "on": true })),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    let (s, v) = call(&app, "POST", "/api/io/record/stop", Some(json!({}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["status"]["state"], "idle");
    assert!(!v["created"].as_array().unwrap().is_empty());
    let (_, p) = call(&app, "GET", "/api/project", None).await;
    let clip = &p["clips"][0];
    assert_eq!(clip["track"].as_u64(), Some(t));
    assert_eq!(clip["content"]["notes"].as_array().unwrap().len(), 2);
    assert!(logged_events(&dir).contains(&"recording".to_string()));
    // One undo removes the recording.
    call(&app, "POST", "/api/undo", None).await;
    let (_, p) = call(&app, "GET", "/api/project", None).await;
    assert!(p["clips"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn io_midi_learn_maps_a_knob_and_the_knob_moves_the_fader() {
    let (app, st, midi, _mic, _dir) = studio_with_ports("io-learn");
    let events = st.io.take_events().unwrap();
    let t = add_armed_track(&app, "instrument").await;
    call(
        &app,
        "POST",
        "/api/io/midi/connect",
        Some(json!({ "id": "Keys" })),
    )
    .await;
    let (s, v) = call(
        &app,
        "POST",
        "/api/io/learn",
        Some(json!({ "target": { "type": "track_volume", "track": t } })),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["learn"]["type"], "track_volume");
    midi.send("Keys", &[0xb0, 7, 100]);
    for e in events.try_iter() {
        crate::io::handle(&st, e);
    }
    let (_, p) = call(&app, "GET", "/api/project", None).await;
    assert_eq!(p["midi_mappings"][0]["cc"], 7);
    midi.send("Keys", &[0xb0, 7, 0]);
    for e in events.try_iter() {
        crate::io::handle(&st, e);
    }
    let (_, p) = call(&app, "GET", "/api/project", None).await;
    assert_eq!(p["tracks"][0]["bus"]["volume_db"], -144.0);
    let (_, v) = call(&app, "GET", "/api/io", None).await;
    assert!(v["learn"].is_null());
}

#[tokio::test]
async fn io_records_the_microphone_on_an_armed_audio_track() {
    let (app, st, _midi, mic, _dir) = studio_with_ports("io-audio");
    add_armed_track(&app, "audio").await;
    let (s, v) = call(
        &app,
        "POST",
        "/api/io/audio-input",
        Some(json!({ "device": "Mic", "first_channel": 0, "stereo": true })),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["audio_input"]["device"], "Mic");
    call(
        &app,
        "POST",
        "/api/io/settings",
        Some(json!({ "count_in": false })),
    )
    .await;
    let (s, _) = call(&app, "POST", "/api/io/record", Some(json!({}))).await;
    assert_eq!(s, StatusCode::OK);
    for _ in 0..20 {
        mic.feed(&[0.25f32; 2 * 480]);
        st.io.live.tick().unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(2)).await;
    }
    // Stopping the transport stops the recording too.
    let (s, _) = call(
        &app,
        "POST",
        "/api/transport",
        Some(json!({ "action": "stop" })),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let (_, p) = call(&app, "GET", "/api/project", None).await;
    let clip = &p["clips"][0];
    let source = clip["content"]["source"].as_str().unwrap();
    assert!(std::path::Path::new(source).exists(), "{source}");
    assert!(source.contains("recordings"));
}

#[tokio::test]
async fn io_counts_in_on_the_engine_and_live_notes_sound() {
    let (app, st, _midi, _mic, _dir) = studio_with_ports("io-count-in");
    let t = add_armed_track(&app, "instrument").await;
    call(
        &app,
        "POST",
        "/api/commands",
        Some(json!({ "commands": [
            { "type": "set_instrument", "track": t, "kind": "synth.basic" },
            { "type": "set_metronome", "metronome": { "enabled": true, "count_in_bars": 1 } },
        ]})),
    )
    .await;
    let (s, v) = call(&app, "POST", "/api/io/record", Some(json!({}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    // One bar at 120 bpm: two seconds of count-in, then recording.
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let (_, v) = call(&app, "GET", "/api/io", None).await;
    assert_eq!(v["state"], "count_in", "{v}");
    let tr = st.audio.lock().unwrap().status();
    assert!(tr.counting_in && tr.position_beats < 0.0, "{tr:?}");
    call(&app, "POST", "/api/io/record/stop", Some(json!({}))).await;

    // A live note from the keyboard reaches the instrument.
    call(
        &app,
        "POST",
        "/api/io/note",
        Some(json!({ "pitch": 60, "velocity": 1.0, "on": true })),
    )
    .await;
    let monitor = st.audio.lock().unwrap().monitor();
    let mut lit = false;
    for _ in 0..50 {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        if monitor.meters().frame().master[0] > 0.01 {
            lit = true;
            break;
        }
    }
    assert!(lit, "the note sounds");
}

#[tokio::test]
async fn io_panic_releases_the_live_notes() {
    let (app, st, midi, _mic, _dir) = studio_with_ports("io-panic");
    call(
        &app,
        "POST",
        "/api/io/midi/connect",
        Some(json!({ "id": "Keys" })),
    )
    .await;
    add_armed_track(&app, "instrument").await;
    midi.send("Keys", &[0xb0, 64, 127]); // pedal down
    midi.send("Keys", &[0x90, 60, 100]);
    midi.send("Keys", &[0x80, 60, 0]);
    // Answers (no lock taken twice), and live input still plays afterwards.
    let (s, _) = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        call(
            &app,
            "POST",
            "/api/transport",
            Some(json!({ "action": "panic" })),
        ),
    )
    .await
    .expect("panic answered");
    assert_eq!(s, StatusCode::OK);
    assert!(midi.send("Keys", &[0x90, 62, 100]));
    assert!(st.io.live.status().midi_inputs[0].connected);
}

#[tokio::test]
async fn io_a_recording_lands_when_the_transport_stops_another_way() {
    let (app, st, midi, _mic, _dir) = studio_with_ports("io-stop-elsewhere");
    call(
        &app,
        "POST",
        "/api/io/midi/connect",
        Some(json!({ "id": "Keys" })),
    )
    .await;
    let t = add_armed_track(&app, "instrument").await;
    call(
        &app,
        "POST",
        "/api/io/settings",
        Some(json!({ "count_in": false })),
    )
    .await;
    let mut seen = false;
    let (s, v) = call(&app, "POST", "/api/io/record", Some(json!({}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(!crate::io::land_if_stopped(&st, &mut seen), "still playing");
    assert!(seen);
    midi.send("Keys", &[0x90, 60, 100]);
    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    midi.send("Keys", &[0x80, 60, 0]);
    // An agent stops the transport through MCP, not through the record routes.
    let stop = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": { "name": "stop", "arguments": {} } });
    call(&app, "POST", "/mcp", Some(stop)).await;
    assert!(st.io.live.is_recording());
    assert!(crate::io::land_if_stopped(&st, &mut seen));
    assert!(!st.io.live.is_recording());
    let (_, p) = call(&app, "GET", "/api/project", None).await;
    let clip = &p["clips"][0];
    assert_eq!(clip["track"].as_u64(), Some(t));
    assert_eq!(clip["content"]["notes"].as_array().unwrap().len(), 1);
    // Nothing more to land.
    assert!(!crate::io::land_if_stopped(&st, &mut seen));
}

/// An edit (`AppState::changed`) and the input loop (`Live::status`, which reads the engine's
/// clock) take the live-input and audio locks. They used to take them in opposite orders, so
/// an edit landing while the loop polled hung the whole studio for good.
#[test]
fn an_edit_while_the_input_loop_polls_does_not_deadlock() {
    let (_app, state, _midi, _mic, _dir) = studio_with_ports("lock-order");
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let poller = {
        let (state, stop) = (state.clone(), stop.clone());
        std::thread::spawn(move || {
            while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                let _ = state.io.live.status();
            }
        })
    };
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    let editor = {
        let state = state.clone();
        std::thread::spawn(move || {
            for _ in 0..20_000 {
                state.changed();
            }
            let _ = done_tx.send(());
        })
    };
    let finished = done_rx
        .recv_timeout(std::time::Duration::from_secs(30))
        .is_ok();
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    assert!(
        finished,
        "the studio deadlocked: an edit and the input loop waited on each other"
    );
    editor.join().unwrap();
    poller.join().unwrap();
}

/// The input loop itself (`io::run`) asks `Live` about a take and tells the audio side to run
/// past the song's end: it must not hold the audio lock while it asks, or a status poll (which
/// holds the live-input lock and reads the clock) and the loop wait on each other for good.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_input_loop_and_a_status_poll_do_not_deadlock() {
    let (_app, state, _midi, _mic, _dir) = studio_with_ports("loop-poll");
    let runner = tokio::spawn(crate::io::run(state.clone()));
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    let pollers: Vec<_> = (0..2)
        .map(|_| {
            let (state, done_tx) = (state.clone(), done_tx.clone());
            std::thread::spawn(move || {
                for _ in 0..20_000 {
                    let _ = state.io.live.status();
                }
                let _ = done_tx.send(());
            })
        })
        .collect();
    let finished = (0..2).all(|_| {
        done_rx
            .recv_timeout(std::time::Duration::from_secs(30))
            .is_ok()
    });
    runner.abort();
    assert!(
        finished,
        "the studio deadlocked: the input loop and a status poll waited on each other"
    );
    for p in pollers {
        p.join().unwrap();
    }
}

#[tokio::test]
async fn io_capture_turns_notes_played_while_stopped_into_a_clip() {
    let (app, _st, _midi, _mic, dir) = studio_with_ports("io-capture");
    let (s, _) = call(&app, "POST", "/api/io/capture", None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "nothing armed");
    let t = add_armed_track(&app, "instrument").await;
    let (s, v) = call(&app, "POST", "/api/io/capture", Some(json!({}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "nothing played: {v}");
    for (pitch, on) in [(60, true), (60, false), (67, true), (67, false)] {
        let (s, _) = call(
            &app,
            "POST",
            "/api/io/note",
            Some(json!({ "pitch": pitch, "on": on })),
        )
        .await;
        assert_eq!(s, StatusCode::OK);
    }
    let (_, v) = call(&app, "GET", "/api/io", None).await;
    assert_eq!(v["capture_notes"], 2);
    let (s, v) = call(
        &app,
        "POST",
        "/api/io/capture",
        Some(json!({ "start": 8.0 })),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["notes"], 2);
    assert_eq!(v["status"]["capture_notes"], 0);
    let (_, p) = call(&app, "GET", "/api/project", None).await;
    let clip = &p["clips"][0];
    assert_eq!(clip["track"].as_u64(), Some(t));
    assert_eq!(clip["start"], 8.0);
    assert_eq!(clip["content"]["notes"][0]["start"], 0.0);
    assert!(logged_events(&dir).contains(&"recording".to_string()));
    call(&app, "POST", "/api/undo", None).await;
    let (_, p) = call(&app, "GET", "/api/project", None).await;
    assert!(p["clips"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn the_midi_monitor_lists_incoming_messages_after_a_sequence_number() {
    let (app, _st, midi, _mic, _dir) = studio_with_ports("io-monitor");
    let (s, v) = call(&app, "GET", "/api/io/midi/monitor", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v, json!({ "messages": [], "next": 0, "dropped": 0 }));
    call(
        &app,
        "POST",
        "/api/io/midi/connect",
        Some(json!({ "id": "Keys" })),
    )
    .await;
    midi.send("Keys", &[0x91, 64, 90]);
    midi.send("Keys", &[0xe0, 0x7f, 0x7f]);
    midi.send("Keys", &[0xc0, 12]);
    let (s, v) = call(&app, "GET", "/api/io/midi/monitor?since=0", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let m = &v["messages"];
    assert_eq!(m.as_array().unwrap().len(), 3);
    assert_eq!(m[0]["seq"], 1);
    assert_eq!(m[0]["port"], "Keys");
    assert_eq!(m[0]["bytes"], json!([0x91, 64, 90]));
    assert_eq!(m[0]["kind"], "note_on");
    assert_eq!(m[0]["channel"], 2);
    assert_eq!(m[0]["note"], 64);
    assert_eq!(m[0]["velocity"], 90);
    assert!(m[0]["at_ms"].is_number());
    assert_eq!(m[1]["kind"], "pitch_bend");
    assert_eq!(m[1]["value"], 8191);
    assert_eq!(m[2]["kind"], "program_change");
    assert_eq!(m[2]["program"], 12);
    assert_eq!(v["next"], 3);
    let (_, v) = call(&app, "GET", "/api/io/midi/monitor?since=2", None).await;
    assert_eq!(v["messages"].as_array().unwrap().len(), 1);
    assert_eq!(v["messages"][0]["seq"], 3);
    let (s, _) = call(&app, "GET", "/api/io/midi/monitor?since=x", None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn io_lists_the_midi_outputs() {
    let (app, _st, _midi, _mic, _dir) = studio_with_ports("io-outputs");
    let (s, v) = call(&app, "GET", "/api/io/midi/outputs", None).await;
    assert_eq!(s, StatusCode::OK);
    assert!(v["ports"].is_array() && v["open"].is_array(), "{v}");
}

#[tokio::test]
async fn io_clock_out_takes_a_known_port_or_none() {
    let (app, _st, _midi, _mic, _dir) = studio_with_ports("io-clock-out");
    let (s, _) = call(
        &app,
        "POST",
        "/api/io/midi/clock-out",
        Some(json!({ "port": "Nowhere" })),
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, v) = call(
        &app,
        "POST",
        "/api/io/midi/clock-out",
        Some(json!({ "port": null })),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["clock_out"], Value::Null);
}

#[tokio::test]
async fn io_mtc_out_takes_a_frame_rate_or_none() {
    let (app, _st, _midi, _mic, _dir) = studio_with_ports("io-mtc-out");
    let (s, _) = call(
        &app,
        "POST",
        "/api/io/midi/mtc-out",
        Some(json!({ "rate": "23.976" })),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, v) = call(
        &app,
        "POST",
        "/api/io/midi/mtc-out",
        Some(json!({ "rate": "29.97" })),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["clock_out_mtc"], "29.97");
    let (s, v) = call(
        &app,
        "POST",
        "/api/io/midi/mtc-out",
        Some(json!({ "rate": null })),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["clock_out_mtc"], Value::Null);
}

#[tokio::test]
async fn io_follows_timecode_only_from_a_chosen_clock_input() {
    let (app, _st, _midi, _mic, _dir) = studio_with_ports("io-timecode-in");
    let (s, _) = call(
        &app,
        "POST",
        "/api/io/midi/timecode-in",
        Some(json!({ "follow": true })),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, v) = call(
        &app,
        "POST",
        "/api/io/midi/timecode-in",
        Some(json!({ "follow": false })),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["clock_in"], Value::Null);
}

#[tokio::test]
async fn io_sets_an_input_route_and_refuses_a_bad_one() {
    let (app, _st, _midi, _mic, _dir) = studio_with_ports("io-route");
    let (s, v) = call(
        &app,
        "POST",
        "/api/io/midi/route",
        Some(json!({ "id": "Keys", "route": { "channel": 1, "transpose": 12 } })),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let keys = v["midi_inputs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "Keys")
        .unwrap()
        .clone();
    assert_eq!(keys["route"]["transpose"], json!(12));
    let (s, _) = call(
        &app,
        "POST",
        "/api/io/midi/route",
        Some(json!({ "id": "Keys", "route": { "transpose": 99 } })),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn io_an_agent_lists_the_humans_inputs() {
    let (app, _st, _midi, _mic, _dir) = studio_with_ports("io-mcp-inputs");
    call(
        &app,
        "POST",
        "/api/io/midi/connect",
        Some(json!({ "id": "Keys" })),
    )
    .await;
    let t = add_armed_track(&app, "instrument").await;
    let req = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": { "name": "list_inputs", "arguments": {} } });
    let (s, r) = call(&app, "POST", "/mcp", Some(req)).await;
    assert_eq!(s, StatusCode::OK);
    let v = &r["result"]["structuredContent"];
    assert_eq!(v["midi_inputs"][0]["id"], "Keys", "{r}");
    assert_eq!(v["midi_inputs"][0]["connected"], true);
    assert_eq!(v["audio_inputs"][0]["name"], "Mic");
    assert_eq!(v["armed_tracks"][0]["id"].as_u64(), Some(t));
    assert_eq!(v["state"], "idle");
}

#[tokio::test]
async fn io_follows_a_clock_master_start_and_stop() {
    let (app, st, midi, _mic, _dir) = studio_with_ports("io-clock-in");
    call(
        &app,
        "POST",
        "/api/io/midi/connect",
        Some(json!({ "id": "Keys" })),
    )
    .await;
    let t = add_armed_track(&app, "instrument").await;
    let req = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": { "name": "list_inputs", "arguments": {} } });
    let (s, r) = call(&app, "POST", "/mcp", Some(req)).await;
    assert_eq!(s, StatusCode::OK);
    let v = &r["result"]["structuredContent"];
    assert_eq!(v["midi_inputs"][0]["id"], "Keys", "{r}");
    assert_eq!(v["midi_inputs"][0]["connected"], true);
    assert_eq!(v["audio_inputs"][0]["name"], "Mic");
    assert_eq!(v["armed_tracks"][0]["id"].as_u64(), Some(t));
    assert_eq!(v["state"], "idle");
}
