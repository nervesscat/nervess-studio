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

pub(crate) fn studio(tag: &str) -> (Router, PathBuf) {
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

pub(crate) async fn call(
    app: &Router,
    method: &str,
    uri: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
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

    // The fine level as bytes: the same peaks as its JSON, i16 after a 32-byte header.
    let (_, fine) = call(
        &app,
        "GET",
        &uri(&format!("path={}&per_second=1000", enc(&source))),
        None,
    )
    .await;
    let req = Request::get(uri(&format!(
        "path={}&per_second=1000&format=bin",
        enc(&source)
    )))
    .body(Body::empty())
    .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        resp.headers()[header::CONTENT_TYPE],
        "application/octet-stream"
    );
    let b = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    assert_eq!(&b[..4], b"NPK1");
    let n = fine["min"].as_array().unwrap().len();
    assert_eq!(n, 250);
    assert_eq!(
        u32::from_le_bytes(b[16..20].try_into().unwrap()) as usize,
        n
    );
    assert_eq!(
        u32::from_le_bytes(b[12..16].try_into().unwrap()),
        fine["frames_per_bucket"].as_u64().unwrap() as u32
    );
    assert_eq!(b.len(), 32 + n * 4);
    let max_last = i16::from_le_bytes(b[32 + n * 4 - 2..].try_into().unwrap());
    assert_eq!(max_last, 16384, "0.5 of full scale");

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

#[tokio::test]
async fn a_render_is_logged() {
    let (app, dir) = studio("render-event");
    let (s, _) = call(&app, "POST", "/api/render", Some(json!({ "seconds": 0.2 }))).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(logged_events(&dir), ["render"]);
}

#[tokio::test]
async fn mcp_transport_tools_drive_the_studio_transport() {
    let (app, dir) = studio("mcp-transport");
    let play = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": { "name": "play", "arguments": { "from": "2.1" } } });
    let (s, r) = call(&app, "POST", "/mcp", Some(play)).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(r["result"]["structuredContent"]["playing"], true, "{r}");
    let (_, t) = call(&app, "GET", "/api/transport", None).await;
    assert_eq!(t["playing"], true);
    assert!(t["position_beats"].as_f64().unwrap() >= 4.0);
    let stop = json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call",
        "params": { "name": "stop", "arguments": {} } });
    call(&app, "POST", "/mcp", Some(stop)).await;
    let (_, t) = call(&app, "GET", "/api/transport", None).await;
    assert_eq!(t["playing"], false);
    assert_eq!(logged_events(&dir), ["play", "stop"]);
}

#[tokio::test]
async fn pause_resume_and_forget_the_log() {
    let (app, dir) = studio("privacy");
    let (_, v) = call(&app, "GET", "/api/log/privacy", None).await;
    assert_eq!(v["paused"], false);
    let (s, v) = call(
        &app,
        "POST",
        "/api/log/privacy",
        Some(json!({ "paused": true })),
    )
    .await;
    assert_eq!((s, v["paused"].clone()), (StatusCode::OK, json!(true)));
    let tempo = json!({ "commands": [{ "type": "set_tempo", "bpm": 101.0 }] });
    call(&app, "POST", "/api/commands", Some(tempo)).await;
    call(
        &app,
        "POST",
        "/api/log/privacy",
        Some(json!({ "paused": false })),
    )
    .await;
    assert_eq!(logged_events(&dir), ["logging_paused", "logging_resumed"]);
    let commands = |dir: &std::path::Path| {
        studio_log::read_all(&dir.join("actions.jsonl"))
            .unwrap()
            .iter()
            .filter(|e| matches!(e.action, studio_core::Action::Command { .. }))
            .count()
    };
    assert_eq!(commands(&dir), 0, "nothing logged while paused");

    let (_, v) = call(
        &app,
        "POST",
        "/api/log/forget",
        Some(json!({ "since_ms": 0 })),
    )
    .await;
    assert_eq!(
        (v["preview"].clone(), v["entries"].clone()),
        (json!(true), json!(2))
    );
    let (s, _) = call(
        &app,
        "POST",
        "/api/log/forget",
        Some(json!({ "since_ms": 5, "until_ms": 1 })),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let all = json!({ "since_ms": 0, "confirm": true });
    let (_, v) = call(&app, "POST", "/api/log/forget", Some(all)).await;
    assert_eq!(v["forgotten"]["entries"], 2);
    assert_eq!(logged_events(&dir), ["log_forgotten"]);
}

#[tokio::test]
async fn malformed_requests_answer_json_errors() {
    let (app, _) = studio("json-errors");
    let raw = |method: &'static str, uri: &'static str, body: &'static str| {
        let app = app.clone();
        async move {
            let req = Request::builder()
                .method(method)
                .uri(uri)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body))
                .unwrap();
            let resp = app.oneshot(req).await.unwrap();
            let status = resp.status();
            let allow = resp.headers().get(header::ALLOW).cloned();
            let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
            let v: Value = serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| panic!("{uri}: not JSON: {}", String::from_utf8_lossy(&bytes)));
            (status, v["error"].as_str().unwrap_or("").to_string(), allow)
        }
    };
    // Not JSON at all.
    let (s, e, _) = raw("POST", "/api/commands", "{not json").await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{e}");
    assert!(!e.is_empty());
    // JSON, but not the shape the route takes.
    let (s, e, _) = raw("POST", "/api/commands", r#"{"commandz": []}"#).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(e.contains("commands"), "{e}");
    // A route that does not exist, and a method a route does not take.
    let (s, e, _) = raw("GET", "/api/nothing-here", "").await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert!(e.contains("/api/nothing-here"), "{e}");
    let (s, e, allow) = raw("DELETE", "/api/project", "").await;
    assert_eq!(s, StatusCode::METHOD_NOT_ALLOWED, "{e}");
    assert!(allow.is_some(), "Allow is kept");
    // Errors the routes write themselves are untouched.
    let (s, e, _) = raw("POST", "/api/files/save", "").await;
    assert_eq!(s, StatusCode::CONFLICT, "{e}");
}

#[tokio::test]
async fn an_agents_new_song_leaves_the_unsaved_ones_alone() {
    let (app, _dir) = studio("agent-new");
    let track =
        json!({ "commands": [{ "type": "add_track", "name": "Mine", "kind": "instrument" }] });
    let new = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call",
                      "params": { "name": "new_project", "arguments": {} } });
    let mut kept = Vec::new();
    for _ in 0..2 {
        call(&app, "POST", "/api/commands", Some(track.clone())).await;
        let (_, before) = call(&app, "GET", "/api/project", None).await;
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        let (_, r) = call(&app, "POST", "/mcp", Some(new.clone())).await;
        let to = &r["result"]["structuredContent"]["previous_autosave"];
        kept.push(to.as_str().expect("the old song is autosaved").to_string());
        let (_, after) = call(&app, "GET", "/api/project", None).await;
        assert_ne!(
            before["file"]["opened_at_ms"],
            after["file"]["opened_at_ms"]
        );
    }
    // Both were called Untitled and neither had a file.
    assert_ne!(kept[0], kept[1]);
    let (_, work) = call(&app, "GET", "/api/files/unsaved", None).await;
    assert_eq!(work["items"].as_array().unwrap().len(), 2, "{work}");
}

#[tokio::test]
async fn a_request_names_its_song_when_another_is_open() {
    let (app, _dir) = studio("inbox-song");
    let name = |n: &str| json!({ "commands": [{ "type": "set_project_name", "name": n }] });
    let ask = json!({ "text": "make the bass darker" });
    call(&app, "POST", "/api/commands", Some(name("First"))).await;
    let (_, r) = call(&app, "POST", "/api/inbox", Some(ask)).await;
    assert!(r.get("song").is_none());
    // Renamed since: still this song.
    call(&app, "POST", "/api/commands", Some(name("Better name"))).await;
    let (_, list) = call(&app, "GET", "/api/inbox", None).await;
    assert!(list[0].get("song").is_none(), "{list}");
    // The clock of the log is in milliseconds.
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    let (s, _) = call(&app, "POST", "/api/files/new", Some(json!({}))).await;
    assert_eq!(s, StatusCode::OK);
    let (_, list) = call(&app, "GET", "/api/inbox", None).await;
    assert_eq!(list[0]["song"], "First");
}

#[tokio::test]
async fn inbox_posts_lists_and_shows_replies() {
    let (app, dir) = studio("inbox");
    let (s, r) = call(
        &app,
        "POST",
        "/api/inbox",
        Some(json!({ "text": "make the bass darker" })),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(r["id"], 1);
    let (s, _) = call(&app, "POST", "/api/inbox", Some(json!({ "text": " " }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    // One sent by mistake is taken back, once.
    let (_, r) = call(&app, "POST", "/api/inbox", Some(json!({ "text": "oops" }))).await;
    let back = json!({ "id": r["id"] });
    let (s, _) = call(&app, "POST", "/api/inbox/withdraw", Some(back.clone())).await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = call(&app, "POST", "/api/inbox/withdraw", Some(back)).await;
    assert_eq!(s, StatusCode::CONFLICT);
    let bad_track = json!({ "text": "louder", "track": 42 });
    let (s, _) = call(&app, "POST", "/api/inbox", Some(bad_track)).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    // An agent answers over MCP.
    let mcp = |id: u64, name: &str, args: Value| {
        json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call",
                "params": { "name": name, "arguments": args } })
    };
    let (_, open) = call(&app, "POST", "/mcp", Some(mcp(1, "inbox", json!({})))).await;
    assert_eq!(
        open["result"]["structuredContent"][0]["text"],
        "make the bass darker"
    );
    let done = mcp(2, "inbox_done", json!({ "id": 1, "reply": "Cutoff down." }));
    let (_, d) = call(&app, "POST", "/mcp", Some(done)).await;
    assert_eq!(
        d["result"]["structuredContent"]["handled"]["by"], "mcp",
        "{d}"
    );

    let (_, list) = call(&app, "GET", "/api/inbox", None).await;
    assert_eq!(list[0]["handled"]["reply"], "Cutoff down.");
    assert_eq!(
        logged_events(&dir),
        [
            "agent_request",
            "agent_request",
            "agent_request_withdrawn",
            "agent_request_handled"
        ]
    );
}

#[tokio::test]
async fn unknown_or_misplaced_device_kinds_are_rejected() {
    let (app, _dir) = studio("kinds");
    let add =
        json!({ "commands": [{ "type": "add_track", "name": "Lead", "kind": "instrument" }] });
    let (s, v) = call(&app, "POST", "/api/commands", Some(add)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let track = v["outcomes"][0]["created"][0].clone();
    let (_, before) = call(&app, "GET", "/api/project", None).await;
    for (cmd, why) in [
        (
            json!({ "type": "set_instrument", "track": track, "kind": "synth.does-not-exist" }),
            "unknown device kind",
        ),
        (
            json!({ "type": "set_instrument", "track": track, "kind": "fx.bitcrush" }),
            "not an instrument",
        ),
        (
            json!({ "type": "add_effect", "track": track, "kind": "synth.basic" }),
            "not an effect",
        ),
    ] {
        let (s, v) = call(
            &app,
            "POST",
            "/api/commands",
            Some(json!({ "commands": [cmd] })),
        )
        .await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
        assert!(v["error"].as_str().unwrap().contains(why), "{v}");
    }
    let (_, after) = call(&app, "GET", "/api/project", None).await;
    assert_eq!(before, after);
    let ok = json!({ "commands": [{ "type": "set_instrument", "track": track, "kind": "synth.basic" }] });
    let (s, v) = call(&app, "POST", "/api/commands", Some(ok)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
}

#[tokio::test]
async fn saves_keep_the_replaced_version_as_a_backup() {
    let (app, dir) = studio("backups");
    let (_, b) = call(&app, "GET", "/api/files/backups", None).await;
    assert_eq!(b, json!([]), "no file, no backups");
    let save_as = json!({ "path": "keep" });
    call(&app, "POST", "/api/files/save-as", Some(save_as)).await;
    let tempo = json!({ "commands": [{ "type": "set_tempo", "bpm": 133.0 }] });
    call(&app, "POST", "/api/commands", Some(tempo)).await;
    let (s, _) = call(&app, "POST", "/api/files/save", None).await;
    assert_eq!(s, StatusCode::OK);
    let (_, b) = call(&app, "GET", "/api/files/backups", None).await;
    let b = b.as_array().unwrap();
    assert_eq!(b.len(), 1, "{b:?}");
    let backup = std::path::PathBuf::from(b[0]["path"].as_str().unwrap());
    assert!(backup.starts_with(dir.join("projects").join("Backup")));
    assert!(b[0]["name"].as_str().unwrap().starts_with("keep ["));
    let old = studio_files::project::open(&backup).unwrap();
    assert_ne!(
        old.tempo_bpm, 133.0,
        "the backup is the version before the save"
    );
}

/// A project with one instrument track (synth.poly, then fx.chorus): `(track, instrument)`.
async fn poly_track(app: &Router) -> (u64, u64) {
    let add = json!({ "commands": [
        { "type": "add_track", "name": "Keys", "kind": "instrument", "color": null, "index": null },
    ] });
    let (_, out) = call(app, "POST", "/api/commands", Some(add)).await;
    let track = out["outcomes"][0]["created"][0].as_u64().unwrap();
    let devs = json!({ "commands": [
        { "type": "set_instrument", "track": track, "kind": "synth.poly", "name": null },
        { "type": "add_effect", "track": track, "kind": "fx.chorus", "name": null, "index": null },
    ] });
    let (_, out) = call(app, "POST", "/api/commands", Some(devs)).await;
    (track, out["outcomes"][0]["created"][0].as_u64().unwrap())
}

#[tokio::test]
async fn device_presets_save_list_apply_undo() {
    let (app, dir) = studio("user-presets");
    let (_, dev) = poly_track(&app).await;
    let param = &studio_engine::device_info("synth.poly").unwrap().params[0];
    let set = |v: f32| json!({ "commands": [{ "type": "set_param", "device": dev, "param": param.id, "value": v }] });
    call(&app, "POST", "/api/commands", Some(set(param.max))).await;

    let save = json!({ "device": dev, "name": "Bright", "tags": ["Keys"], "category": "Lead" });
    let (s, saved) = call(&app, "POST", "/api/presets", Some(save.clone())).await;
    assert_eq!(s, StatusCode::OK, "{saved}");
    assert_eq!(saved["tags"], json!(["keys"]));
    let (s, _) = call(&app, "POST", "/api/presets", Some(save)).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = call(
        &app,
        "POST",
        "/api/presets",
        Some(json!({ "device": 999, "name": "X" })),
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    let fav = json!({ "key": "device:synth.poly:Bright", "on": true });
    let (s, _) = call(&app, "POST", "/api/presets/favourite", Some(fav)).await;
    assert_eq!(s, StatusCode::OK);
    let bad = json!({ "key": "nope", "on": true });
    let (s, _) = call(&app, "POST", "/api/presets/favourite", Some(bad)).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (_, list) = call(&app, "GET", "/api/presets?kind=synth.poly", None).await;
    assert_eq!(list["presets"][0]["name"], "Bright");
    assert_eq!(list["presets"][0]["favourite"], true);
    assert_eq!(list["favourites"], json!(["device:synth.poly:Bright"]));

    call(&app, "POST", "/api/commands", Some(set(param.min))).await;
    let apply = json!({ "device": dev, "name": "bright" });
    let (s, out) = call(&app, "POST", "/api/presets/apply", Some(apply)).await;
    assert_eq!(s, StatusCode::OK, "{out}");
    let value = |p: &Value| {
        p["tracks"][0]["instrument"]["params"][param.id]
            .as_f64()
            .unwrap()
    };
    let (_, p) = call(&app, "GET", "/api/project", None).await;
    assert_eq!(value(&p), param.max as f64);
    // One undo step back to before the preset.
    call(&app, "POST", "/api/undo", None).await;
    let (_, p) = call(&app, "GET", "/api/project", None).await;
    assert_eq!(value(&p), param.min as f64);
    let missing = json!({ "device": dev, "name": "Nope" });
    let (s, _) = call(&app, "POST", "/api/presets/apply", Some(missing)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    let rename = json!({ "kind": "synth.poly", "from": "Bright", "to": "Brighter" });
    let (s, _) = call(&app, "POST", "/api/presets/rename", Some(rename)).await;
    assert_eq!(s, StatusCode::OK);
    let del = json!({ "kind": "synth.poly", "name": "Brighter" });
    let (s, _) = call(&app, "POST", "/api/presets/delete", Some(del.clone())).await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = call(&app, "POST", "/api/presets/delete", Some(del)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (_, list) = call(&app, "GET", "/api/presets", None).await;
    assert_eq!(list, json!({ "presets": [], "favourites": [] }));
    assert!(logged_events(&dir).contains(&"preset_load".to_string()));
}

#[tokio::test]
async fn chain_presets_apply_as_one_step() {
    let (app, _) = studio("user-chains");
    let (track, _) = poly_track(&app).await;
    let save = json!({ "track": track, "name": "Keys chain" });
    let (s, _) = call(&app, "POST", "/api/chains", Some(save)).await;
    assert_eq!(s, StatusCode::OK);
    let add = json!({ "commands": [
        { "type": "add_track", "name": "Other", "kind": "instrument", "color": null, "index": null },
    ] });
    let (_, out) = call(&app, "POST", "/api/commands", Some(add)).await;
    let other = out["outcomes"][0]["created"][0].as_u64().unwrap();
    let apply = json!({ "track": other, "name": "keys chain" });
    let (s, out) = call(&app, "POST", "/api/chains/apply", Some(apply)).await;
    assert_eq!(s, StatusCode::OK, "{out}");
    let (_, p) = call(&app, "GET", "/api/project", None).await;
    assert_eq!(p["tracks"][1]["instrument"]["kind"], "synth.poly");
    assert_eq!(p["tracks"][1]["bus"]["effects"][0]["kind"], "fx.chorus");
    call(&app, "POST", "/api/undo", None).await;
    let (_, p) = call(&app, "GET", "/api/project", None).await;
    assert!(p["tracks"][1]["instrument"].is_null());
    let (_, chains) = call(&app, "GET", "/api/chains", None).await;
    assert_eq!(chains["chains"][0]["name"], "Keys chain");
    let bad = json!({ "track": 999, "name": "Keys chain" });
    let (s, _) = call(&app, "POST", "/api/chains/apply", Some(bad)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn templates_list_save_and_start_a_project() {
    let (app, dir) = studio("templates");
    let (_, list) = call(&app, "GET", "/api/templates", None).await;
    let list = list["templates"].as_array().unwrap().clone();
    assert!(list
        .iter()
        .any(|t| t["name"] == "House" && t["builtin"] == true));
    assert!(list.iter().all(|t| t.get("project").is_none()));
    let (_, full) = call(&app, "GET", "/api/templates?full=1", None).await;
    assert!(full["templates"][0]["project"].is_object());

    poly_track(&app).await;
    let save = json!({ "name": "Mine", "genre": "Pop" });
    let (s, saved) = call(&app, "POST", "/api/templates", Some(save)).await;
    assert_eq!(s, StatusCode::OK, "{saved}");
    assert_eq!(saved["tracks"], 1);
    let clash = json!({ "name": "house" });
    let (s, _) = call(&app, "POST", "/api/templates", Some(clash)).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    let (s, status) = call(
        &app,
        "POST",
        "/api/templates/new",
        Some(json!({ "name": "techno" })),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        (status["name"].clone(), status["dirty"].clone()),
        (json!("Techno"), json!(false))
    );
    let (_, p) = call(&app, "GET", "/api/project", None).await;
    assert_eq!(p["tempo_bpm"], 132.0);
    assert!(!p["tracks"].as_array().unwrap().is_empty());
    let (s, _) = call(
        &app,
        "POST",
        "/api/templates/new",
        Some(json!({ "name": "Nope" })),
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = call(
        &app,
        "POST",
        "/api/templates/new",
        Some(json!({ "name": "Mine" })),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let (_, p) = call(&app, "GET", "/api/project", None).await;
    assert_eq!(p["tracks"][0]["instrument"]["kind"], "synth.poly");
    assert!(logged_events(&dir).contains(&"template_new".to_string()));
}

#[tokio::test]
async fn plugin_editor_routes_take_plugin_devices_only() {
    let (app, dir) = studio("plugin-editor");
    let add = json!({ "commands": [
        { "type": "add_track", "name": "Keys", "kind": "instrument", "color": null, "index": null },
    ] });
    call(&app, "POST", "/api/commands", Some(add)).await;
    let (_, p) = call(&app, "GET", "/api/project", None).await;
    let track = p["tracks"][0]["id"].as_u64().unwrap();
    let set = json!({ "commands": [
        { "type": "set_instrument", "track": track, "kind": "synth.basic", "name": null },
    ] });
    let (s, _) = call(&app, "POST", "/api/commands", Some(set)).await;
    assert_eq!(s, StatusCode::OK);
    let (_, p) = call(&app, "GET", "/api/project", None).await;
    let device = p["tracks"][0]["instrument"]["id"].as_u64().unwrap();

    let open = |device: u64| json!({ "device": device, "open": true });
    let (s, e) = call(&app, "POST", "/api/plugins/editor", Some(open(device))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{e}");
    let (s, _) = call(&app, "POST", "/api/plugins/editor", Some(open(987_654))).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, v) = call(&app, "GET", "/api/plugins/running", None).await;
    assert_eq!(s, StatusCode::OK);
    assert!(v["running"].is_array());
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn vst3_preset_routes_take_vst3_devices_only() {
    let (app, dir) = studio("vst3-preset-routes");
    let add = json!({ "commands": [
        { "type": "add_track", "name": "Keys", "kind": "instrument", "color": null, "index": null },
    ] });
    call(&app, "POST", "/api/commands", Some(add)).await;
    let (_, p) = call(&app, "GET", "/api/project", None).await;
    let track = p["tracks"][0]["id"].as_u64().unwrap();
    let set = json!({ "commands": [
        { "type": "set_instrument", "track": track, "kind": "synth.basic", "name": null },
    ] });
    call(&app, "POST", "/api/commands", Some(set)).await;
    let (_, p) = call(&app, "GET", "/api/project", None).await;
    let device = p["tracks"][0]["instrument"]["id"].as_u64().unwrap();
    let (s, e) = call(
        &app,
        "GET",
        &format!("/api/plugins/{device}/vst3-presets"),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{e}");
    let body = json!({ "path": "/nowhere/else.vstpreset" });
    let (s, e) = call(
        &app,
        "POST",
        &format!("/api/plugins/{device}/vst3-preset"),
        Some(body),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{e}");
    let (s, _) = call(&app, "GET", "/api/plugins/987654/vst3-presets", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let save = json!({ "name": "Mine" });
    let (s, e) = call(
        &app,
        "POST",
        &format!("/api/plugins/{device}/vst3-preset/save"),
        Some(save),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{e}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn sandbox_choice_routes_take_plugin_kinds_only() {
    let (app, dir) = studio("plugin-sandbox-choice");
    let (s, v) = call(&app, "GET", "/api/plugins/sandboxed", None).await;
    assert_eq!(s, StatusCode::OK);
    assert!(v["kinds"].is_array(), "{v}");
    assert!(v["all"].is_boolean() && v["host_found"].is_boolean(), "{v}");
    let body = json!({ "kind": "synth.basic", "on": true });
    let (s, e) = call(&app, "PUT", "/api/plugins/sandboxed", Some(body)).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{e}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn recent_projects_can_be_forgotten() {
    let (app, _) = studio("forget-recent");
    for name in ["one", "two"] {
        call(
            &app,
            "POST",
            "/api/files/save-as",
            Some(json!({ "path": name })),
        )
        .await;
    }
    let (_, r) = call(&app, "GET", "/api/files/recent", None).await;
    assert_eq!(r.as_array().unwrap().len(), 2, "{r}");
    let forget = json!({ "path": "one.nervess" });
    let (s, r) = call(&app, "POST", "/api/files/recent/forget", Some(forget)).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(r.as_array().unwrap().len(), 1, "{r}");
    assert!(r[0]["path"].as_str().unwrap().ends_with("two.nervess"));
    let (_, r) = call(&app, "POST", "/api/files/recent/forget", Some(json!({}))).await;
    assert_eq!(r, json!([]));
}

#[tokio::test]
async fn mcp_file_tools_move_the_studio_open_file() {
    let (app, _dir) = studio("mcp-files");
    let tool = |id: u64, name: &str, args: Value| {
        json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": { "name": name, "arguments": args } })
    };
    let ok = |r: &Value| r["result"]["isError"] != json!(true);
    let add = json!({ "commands": [{ "type": "set_tempo", "bpm": 99.0 }] });
    let (_, r) = call(&app, "POST", "/mcp", Some(tool(1, "execute", add))).await;
    assert!(ok(&r), "{r}");
    let (_, cur) = call(&app, "GET", "/api/files/current", None).await;
    assert_eq!(
        (cur["path"].clone(), cur["dirty"].clone()),
        (Value::Null, json!(true))
    );

    let save = tool(2, "save_project", json!({ "path": "mine" }));
    let (_, r) = call(&app, "POST", "/mcp", Some(save)).await;
    assert!(ok(&r), "{r}");
    let saved = r["result"]["structuredContent"]["path"].clone();
    let (_, cur) = call(&app, "GET", "/api/files/current", None).await;
    assert_eq!(
        (cur["path"].clone(), cur["dirty"].clone()),
        (saved.clone(), json!(false))
    );

    // The UI's Save now writes the file the agent saved.
    let (s, _) = call(&app, "POST", "/api/files/save", Some(json!({}))).await;
    assert_eq!(s, StatusCode::OK);

    let (_, r) = call(
        &app,
        "POST",
        "/mcp",
        Some(tool(3, "new_project", json!({}))),
    )
    .await;
    assert!(ok(&r), "{r}");
    let (_, cur) = call(&app, "GET", "/api/files/current", None).await;
    assert_eq!(cur["path"], Value::Null);
    let open = tool(4, "open_project", json!({ "path": "mine" }));
    let (_, r) = call(&app, "POST", "/mcp", Some(open)).await;
    assert!(ok(&r), "{r}");
    let (_, cur) = call(&app, "GET", "/api/files/current", None).await;
    assert_eq!(
        (cur["path"].clone(), cur["dirty"].clone()),
        (saved, json!(false))
    );
    let (_, t) = call(&app, "GET", "/api/transport", None).await;
    assert_eq!(
        (t["playing"].clone(), t["position_beats"].clone()),
        (json!(false), json!(0.0))
    );
}

#[tokio::test]
async fn freeze_renders_a_wav_and_unfreeze_undoes() {
    let (app, dir) = studio("freeze");
    let (track, _) = poly_track(&app).await;
    let frozen = |p: &Value| p["tracks"][0]["frozen"].clone();

    let (s, out) = call(
        &app,
        "POST",
        "/api/tracks/freeze",
        Some(json!({ "track": track })),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{out}");
    let source = out["source"].as_str().unwrap().to_string();
    // An unsaved project: the file goes to `<data>/projects/frozen`, stored absolute.
    let file = PathBuf::from(&source);
    assert!(file.starts_with(std::path::absolute(dir.join("projects/frozen")).unwrap()));
    let wav = studio_engine::wav::read(&file).unwrap();
    assert!(wav.len() > 48_000, "the arrangement plus a tail");
    let (_, p) = call(&app, "GET", "/api/project", None).await;
    assert_eq!(frozen(&p), json!(source));

    let (s, _) = call(
        &app,
        "POST",
        "/api/tracks/unfreeze",
        Some(json!({ "track": track })),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let (_, p) = call(&app, "GET", "/api/project", None).await;
    assert!(frozen(&p).is_null());
    assert!(file.exists(), "unfreezing leaves the file");
    call(&app, "POST", "/api/undo", None).await;
    let (_, p) = call(&app, "GET", "/api/project", None).await;
    assert_eq!(frozen(&p), json!(source));

    let (s, _) = call(
        &app,
        "POST",
        "/api/tracks/freeze",
        Some(json!({ "track": 9999 })),
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

/// Saving an "Untitled" project as "My Song" names it "My Song" (the title bar and the
/// export's file name follow); a project with a name of its own keeps it.
#[tokio::test]
async fn save_as_names_an_untitled_project_after_its_file() {
    let (app, _dir) = studio("save-as-name");
    let (s, saved) = call(
        &app,
        "POST",
        "/api/files/save-as",
        Some(json!({ "path": "My Song" })),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(saved["name"], json!("My Song"));
    assert_eq!(saved["dirty"], json!(false), "the rename is saved with it");
    let (_, p) = call(&app, "GET", "/api/project", None).await;
    assert_eq!(p["name"], json!("My Song"));

    // Named on purpose: a later Save as keeps the name.
    call(
        &app,
        "POST",
        "/api/files/save-as",
        Some(json!({ "path": "copy.nervess" })),
    )
    .await;
    let (_, p) = call(&app, "GET", "/api/project", None).await;
    assert_eq!(p["name"], json!("My Song"));

    // The rename is one undo step.
    call(&app, "POST", "/api/undo", None).await;
    let (_, p) = call(&app, "GET", "/api/project", None).await;
    assert_eq!(p["name"], json!("Untitled"));
}
