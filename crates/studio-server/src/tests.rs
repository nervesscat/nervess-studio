//! The HTTP API end to end, through the router (no socket): requests in, JSON and the action log
//! out.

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

fn studio(tag: &str) -> (Router, PathBuf) {
    let dir = std::env::temp_dir().join(format!("studio-http-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let log = ActionLog::open(dir.join("actions.jsonl")).unwrap();
    let session = Session::new(Project::default()).with_sink(Box::new(log));
    let state = AppState::new(
        Studio::new(session, dir.clone()),
        Audio::open(AudioMode::Silent),
        None,
    );
    (routes::app(state), dir)
}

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

#[tokio::test]
async fn events_and_transport() {
    let (app, dir) = studio("events");
    let (s, _) = call(
        &app,
        "POST",
        "/api/event",
        Some(json!({ "what": "audition", "detail": { "pitch": 60 } })),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = call(&app, "POST", "/api/event", Some(json!({ "what": " " }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    let (_, t) = call(
        &app,
        "POST",
        "/api/transport",
        Some(json!({ "action": "seek", "beats": 8.0 })),
    )
    .await;
    assert_eq!(t, json!({ "playing": false, "position_beats": 8.0 }));
    let (_, t) = call(
        &app,
        "POST",
        "/api/transport",
        Some(json!({ "action": "toggle" })),
    )
    .await;
    assert_eq!(t["playing"], true);
    let (_, t) = call(
        &app,
        "POST",
        "/api/transport",
        Some(json!({ "action": "stop" })),
    )
    .await;
    assert_eq!(t["playing"], false);
    let (s, _) = call(
        &app,
        "POST",
        "/api/transport",
        Some(json!({ "action": "seek" })),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    assert_eq!(logged_events(&dir), ["audition", "play", "stop"]);
}

#[tokio::test]
async fn play_logs_the_loop_region() {
    let (app, dir) = studio("loop-play");
    let set = json!({ "commands": [{ "type": "set_loop_region", "region": [4.0, 8.0] }] });
    let (s, _) = call(&app, "POST", "/api/commands", Some(set)).await;
    assert_eq!(s, StatusCode::OK);
    let play = json!({ "action": "play" });
    call(&app, "POST", "/api/transport", Some(play)).await;
    let details: Vec<Value> = studio_log::read_all(&dir.join("actions.jsonl"))
        .unwrap()
        .into_iter()
        .filter_map(|e| match e.action {
            studio_core::Action::Event { what, detail } if what == "play" => Some(detail),
            _ => None,
        })
        .collect();
    assert_eq!(details.len(), 1);
    assert_eq!(details[0]["loop_region"], json!([4.0, 8.0]));
}

#[tokio::test]
async fn save_new_open_and_recover() {
    let (app, dir) = studio("files");
    let add = json!({ "commands": [{ "type": "add_track", "name": "Keys", "kind": "instrument", "color": null, "index": null }] });
    let (s, _) = call(&app, "POST", "/api/commands", Some(add)).await;
    assert_eq!(s, StatusCode::OK);
    let (_, cur) = call(&app, "GET", "/api/files/current", None).await;
    assert_eq!(
        (cur["dirty"].clone(), cur["path"].clone()),
        (json!(true), Value::Null)
    );
    let (s, _) = call(&app, "POST", "/api/files/save", None).await;
    assert_eq!(s, StatusCode::CONFLICT);

    let (s, saved) = call(
        &app,
        "POST",
        "/api/files/save-as",
        Some(json!({ "path": "song" })),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let path = dir.join("projects").join("song.nervess");
    assert_eq!(saved["path"], json!(path));
    assert_eq!(saved["dirty"], false);
    assert!(path.is_file());

    let (_, fresh) = call(
        &app,
        "POST",
        "/api/files/new",
        Some(json!({ "name": "Two" })),
    )
    .await;
    assert_eq!(
        (fresh["name"].clone(), fresh["dirty"].clone()),
        (json!("Two"), json!(false))
    );
    let (_, p) = call(&app, "GET", "/api/project", None).await;
    assert_eq!(p["tracks"], json!([]));

    let (_, opened) = call(
        &app,
        "POST",
        "/api/files/open",
        Some(json!({ "path": "song.nervess" })),
    )
    .await;
    assert_eq!(opened["dirty"], false);
    let (_, p) = call(&app, "GET", "/api/project", None).await;
    assert_eq!(p["tracks"][0]["name"], "Keys");
    assert_eq!(p["file"]["path"], json!(path));
    let (_, recent) = call(&app, "GET", "/api/files/recent", None).await;
    assert_eq!(recent.as_array().unwrap().len(), 1);
    let (s, _) = call(
        &app,
        "POST",
        "/api/files/open",
        Some(json!({ "path": "nope" })),
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // An autosave newer than the file is offered, and recovering keeps the file, unsaved.
    let mut newer: Project = studio_files::project::open(&path).unwrap();
    newer.tempo_bpm = 140.0;
    std::thread::sleep(std::time::Duration::from_millis(1100));
    studio_files::project::autosave(&dir, Some(&path), &newer).unwrap();
    let (_, cur) = call(&app, "GET", "/api/files/current", None).await;
    assert!(cur["recovery"]["path"].is_string(), "{cur}");
    let (s, rec) = call(&app, "POST", "/api/files/recover", None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        (rec["path"].clone(), rec["dirty"].clone()),
        (json!(path), json!(true))
    );
    let (_, p) = call(&app, "GET", "/api/project", None).await;
    assert_eq!(p["tempo_bpm"], 140.0);

    let events = logged_events(&dir);
    assert!(events.contains(&"project_saved".to_string()));
    assert_eq!(events.iter().filter(|e| *e == "project_loaded").count(), 3);
}

#[tokio::test]
async fn devices_and_midi_export() {
    let (app, _) = studio("devices");
    let (_, devices) = call(&app, "GET", "/api/devices", None).await;
    assert!(devices.as_array().is_some_and(|d| !d.is_empty()));
    let req = Request::post("/api/export/midi")
        .body(Body::empty())
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.headers()[header::CONTENT_TYPE], "audio/midi");
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    assert_eq!(&bytes[..4], b"MThd");
}

#[tokio::test]
async fn render_from_far_before_the_start_answers() {
    let (app, _) = studio("render-bounds");
    let (s, a) = call(
        &app,
        "POST",
        "/api/render",
        Some(json!({ "from_beats": -1e300 })),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(a["seconds"], 2.0, "the empty project plus its tail: {a}");
}

#[tokio::test]
async fn sample_peaks() {
    let (app, dir) = studio("peaks");
    // A quarter second at 48 kHz: silence on the left, ±0.5 on the right in the second half.
    let frames = 12_000;
    let audio = studio_engine::Stereo {
        sample_rate: 48_000,
        left: vec![0.0; frames],
        right: (0..frames)
            .map(|i| match (i >= frames / 2, i % 2) {
                (true, 0) => 0.5,
                (true, _) => -0.5,
                _ => 0.0,
            })
            .collect(),
    };
    std::fs::create_dir_all(&dir).unwrap();
    let wav = dir.join("tone.wav");
    studio_engine::wav::write(&wav, &audio).unwrap();
    let req = Request::post("/api/import/audio?name=tone.wav")
        .header(header::CONTENT_TYPE, "audio/wav")
        .body(Body::from(std::fs::read(&wav).unwrap()))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    let info: Value = serde_json::from_slice(&bytes).unwrap();
    let source = info["path"].as_str().unwrap().to_string();

    let uri = |q: &str| format!("/api/samples/peaks?{q}");
    let enc = |p: &str| p.replace('%', "%25").replace(' ', "%20");
    let (s, p) = call(&app, "GET", &uri(&format!("path={}", enc(&source))), None).await;
    assert_eq!(s, StatusCode::OK, "{p}");
    assert_eq!(p["path"], json!(source));
    assert_eq!(
        (p["sample_rate"].clone(), p["channels"].clone()),
        (json!(48_000), json!(2))
    );
    assert_eq!(p["frames_per_bucket"], 480);
    assert!((p["seconds"].as_f64().unwrap() - 0.25).abs() < 1e-9);
    let (min, max) = (p["min"].as_array().unwrap(), p["max"].as_array().unwrap());
    assert_eq!(min.len(), 25);
    assert_eq!((min[0].clone(), max[0].clone()), (json!(0.0), json!(0.0)));
    assert_eq!(
        (min[24].clone(), max[24].clone()),
        (json!(-0.5), json!(0.5))
    );

    // Served again from the cache, the same; a coarser resolution is its own entry.
    let (_, again) = call(&app, "GET", &uri(&format!("path={}", enc(&source))), None).await;
    assert_eq!(again, p);
    let (_, coarse) = call(
        &app,
        "GET",
        &uri(&format!("path={}&per_second=10", enc(&source))),
        None,
    )
    .await;
    assert_eq!(coarse["min"].as_array().unwrap().len(), 3);

    let (s, _) = call(&app, "GET", &uri("path=missing.wav"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = call(&app, "GET", &uri("path="), None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let junk = dir.join("junk.wav");
    std::fs::write(&junk, b"RIFF nope").unwrap();
    let (s, _) = call(
        &app,
        "GET",
        &uri(&format!("path={}", enc(junk.to_str().unwrap()))),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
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
    let audio = std::sync::Arc::new(std::sync::Mutex::new(Audio::open(AudioMode::Silent)));
    let io = crate::io::Io::with_ports(
        &audio,
        &dir,
        Box::new(midi.clone()),
        Box::new(mic.clone()),
        false,
    );
    let state = AppState::with_io(Studio::new(session, dir.clone()), audio, io, None);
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
