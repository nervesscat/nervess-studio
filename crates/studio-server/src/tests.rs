//! The HTTP API end to end, through the router (no socket): requests in, JSON and the action log
//! out.

use crate::routes;
use crate::state::{AppState, Studio};
use crate::transport::Transport;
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
    let state = AppState::new(Studio::new(session, dir.clone()), Transport::new(), None);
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

/// Calls an MCP tool over `/mcp`: `Ok(structuredContent)`, or `Err(error text)`.
async fn mcp(app: &Router, tool: &str, args: Value) -> Result<Value, String> {
    let msg = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": { "name": tool, "arguments": args } });
    let (s, reply) = call(app, "POST", "/mcp", Some(msg)).await;
    assert_eq!(s, StatusCode::OK, "{reply}");
    let r = &reply["result"];
    if r["isError"] == json!(true) {
        Err(r["content"][0]["text"].as_str().unwrap_or("").to_string())
    } else {
        Ok(r["structuredContent"].clone())
    }
}

#[tokio::test]
async fn mcp_saves_opens_and_reports_the_file() {
    let (app, dir) = studio("mcp-files");
    let add = json!({ "commands": [{ "type": "add_track", "name": "Bass", "kind": "instrument", "color": null, "index": null }] });
    mcp(&app, "execute", add).await.unwrap();
    let st = mcp(&app, "project_file", json!({})).await.unwrap();
    assert_eq!(
        (st["dirty"].clone(), st["path"].clone()),
        (json!(true), Value::Null)
    );
    let e = mcp(&app, "save_project", json!({})).await.unwrap_err();
    assert!(e.contains("no file yet"), "{e}");

    let saved = mcp(&app, "save_project", json!({ "path": "groove" }))
        .await
        .unwrap();
    let path = dir.join("projects").join("groove.nervess");
    assert_eq!(
        (saved["path"].clone(), saved["dirty"].clone()),
        (json!(path), json!(false))
    );
    assert!(path.is_file());
    // The HTTP API sees the same file state.
    let (_, cur) = call(&app, "GET", "/api/files/current", None).await;
    assert_eq!(
        (cur["path"].clone(), cur["dirty"].clone()),
        (json!(path), json!(false))
    );

    // Saving again goes to the current file.
    let tempo = json!({ "commands": [{ "type": "set_tempo", "bpm": 100.0 }] });
    mcp(&app, "execute", tempo).await.unwrap();
    assert_eq!(
        mcp(&app, "project_file", json!({})).await.unwrap()["dirty"],
        true
    );
    let again = mcp(&app, "save_project", json!({})).await.unwrap();
    assert_eq!(
        (again["path"].clone(), again["dirty"].clone()),
        (json!(path), json!(false))
    );

    mcp(&app, "new_project", json!({})).await.unwrap();
    let (_, p) = call(&app, "GET", "/api/project", None).await;
    assert_eq!(p["tracks"], json!([]));
    // The extension is added when the path has none.
    let opened = mcp(&app, "open_project", json!({ "path": "groove" }))
        .await
        .unwrap();
    assert_eq!(
        (opened["path"].clone(), opened["dirty"].clone()),
        (json!(path), json!(false))
    );
    let (_, p) = call(&app, "GET", "/api/project", None).await;
    assert_eq!(
        (p["tracks"][0]["name"].clone(), p["tempo_bpm"].clone()),
        (json!("Bass"), json!(100.0))
    );
    assert!(mcp(&app, "open_project", json!({ "path": "nope" }))
        .await
        .is_err());

    let recent = mcp(&app, "list_recent_projects", json!({})).await.unwrap();
    assert_eq!(recent.as_array().unwrap().len(), 1);

    let events = logged_events(&dir);
    assert_eq!(events.iter().filter(|e| *e == "project_saved").count(), 2);
    assert_eq!(events.iter().filter(|e| *e == "project_loaded").count(), 2);
}

#[tokio::test]
async fn mcp_new_project_autosaves_unsaved_changes() {
    let (app, dir) = studio("mcp-new");
    let tempo = json!({ "commands": [{ "type": "set_tempo", "bpm": 133.0 }] });
    mcp(&app, "execute", tempo).await.unwrap();
    let fresh = mcp(&app, "new_project", json!({ "name": "Sketch" }))
        .await
        .unwrap();
    assert_eq!(
        (
            fresh["name"].clone(),
            fresh["dirty"].clone(),
            fresh["path"].clone()
        ),
        (json!("Sketch"), json!(false), Value::Null)
    );
    let autosaves = studio_files::project::autosaves(&dir);
    assert_eq!(autosaves.len(), 1, "the unsaved project was autosaved");
    let kept = studio_files::project::open(&autosaves[0].path).unwrap();
    assert_eq!(kept.tempo_bpm, 133.0);
    let (_, cur) = call(&app, "GET", "/api/files/current", None).await;
    assert_eq!(cur["name"], "Sketch");
}
