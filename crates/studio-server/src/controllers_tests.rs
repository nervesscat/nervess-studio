//! Hardware controllers over HTTP: scripts, assignment, focus, and transport buttons.

use crate::routes;
use crate::state::{AppState, Studio};
use crate::transport::{Audio, AudioMode};
use axum::body::{to_bytes, Body};
use axum::http::{header, Request, StatusCode};
use axum::Router;
use serde_json::{json, Value};
use studio_core::{Project, Session};
use tower::ServiceExt;

const NANO: &str = "nanoKONTROL2 MIDI 1";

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

fn studio() -> (Router, AppState, studio_io::fake::FakeMidi) {
    // Each test its own folder: tests run side by side.
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("studio-ctl-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("controllers")).unwrap();
    std::fs::write(
        dir.join("controllers/mine.json"),
        r#"{"id":"me.box","name":"My box","match":["My Box"],"knobs":{"cc":[1]}}"#,
    )
    .unwrap();
    let midi = studio_io::fake::FakeMidi::with_ports(&[NANO]);
    let transport = std::sync::Arc::new(crate::state::Shared::new(Audio::open(AudioMode::Silent)));
    let io = crate::io::Io::with_ports(
        transport.clone(),
        &dir,
        Box::new(midi.clone()),
        Box::new(studio_io::fake::FakeAudio::new("Mic", 2, 48_000)),
        false,
    );
    let state = AppState::with_io(
        Studio::new(
            Session::new(Project::default()).with_sink(Box::new(
                studio_log::ActionLog::open(dir.join("actions.jsonl")).unwrap(),
            )),
            dir,
        ),
        transport,
        io,
        None,
    );
    (routes::app(state.clone()), state, midi)
}

/// Runs what live input asked for, as the studio's live loop does.
fn pump(st: &AppState, events: &std::sync::mpsc::Receiver<studio_io::LiveEvent>) {
    while let Ok(e) = events.try_recv() {
        crate::io::handle(st, e);
    }
}

#[tokio::test]
async fn controllers_list_scripts_take_assignments_and_run_the_transport() {
    let (app, st, midi) = studio();
    let events = st.io.take_events().unwrap();
    let (s, _) = call(
        &app,
        "POST",
        "/api/io/midi/connect",
        Some(json!({ "id": NANO })),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let (s, v) = call(&app, "GET", "/api/io/controllers", None).await;
    assert_eq!(s, StatusCode::OK);
    let ids: Vec<&str> = v["scripts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_str().unwrap())
        .collect();
    assert!(
        ids.contains(&"korg.nanokontrol2") && ids.contains(&"me.box"),
        "{ids:?}"
    );
    assert_eq!(v["controllers"][0]["script"], "korg.nanokontrol2");

    // Play on the controller plays; the loop button sets a loop; stop stops.
    midi.send(NANO, &[0xb0, 41, 127]);
    pump(&st, &events);
    assert!(st.audio.lock().unwrap().is_playing());
    midi.send(NANO, &[0xb0, 46, 127]);
    pump(&st, &events);
    assert_eq!(
        st.studio.lock().unwrap().session.project().loop_region,
        Some((0.0, 16.0))
    );
    midi.send(NANO, &[0xb0, 42, 127]);
    pump(&st, &events);
    assert!(!st.audio.lock().unwrap().is_playing());
    // Undo on the loop.
    st.studio
        .lock()
        .unwrap()
        .session
        .undo(&studio_core::Actor::human(), studio_core::Source::Ui);

    // Assign by hand, then none, then back to auto.
    let assign = |script: Value| {
        call(
            &app,
            "POST",
            "/api/io/controllers/assign",
            Some(json!({ "port": NANO, "script": script })),
        )
    };
    let (s, v) = assign(json!("me.box")).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["controllers"][0]["script"], "me.box");
    assert_eq!(v["controllers"][0]["assigned"], true);
    let (_, v) = assign(Value::Null).await;
    assert_eq!(v["controllers"][0]["script"], Value::Null);
    let (s, _) = assign(json!("no.such")).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (_, v) = assign(json!("auto")).await;
    assert_eq!(v["controllers"][0]["script"], "korg.nanokontrol2");

    // Focus a track's instrument: the knobs' labels follow.
    let (_, v) = call(
        &app,
        "POST",
        "/api/commands",
        Some(json!({ "commands": [
            { "type": "add_track", "name": "Lead", "kind": "instrument" },
        ]})),
    )
    .await;
    let t = v["outcomes"][0]["created"][0].as_u64().unwrap();
    call(
        &app,
        "POST",
        "/api/commands",
        Some(json!({ "commands": [
            { "type": "set_instrument", "track": t, "kind": "synth.basic" },
        ]})),
    )
    .await;
    let (s, v) = call(&app, "POST", "/api/io/focus", Some(json!({ "track": t }))).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["focus"]["track"], t);
    let label = studio_engine::device_info("synth.basic").unwrap().params[0].name;
    assert_eq!(v["controllers"][0]["view"]["knobs"][0]["label"], label);
}

#[tokio::test]
async fn a_script_saved_over_http_is_used_kept_and_readable() {
    let (app, st, _midi) = studio();
    let (s, _) = call(
        &app,
        "POST",
        "/api/io/midi/connect",
        Some(json!({ "id": NANO })),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    // Start from the built-in script, give the nanoKONTROL a transport-less layout of our own.
    let (s, mut script) = call(
        &app,
        "GET",
        "/api/io/controllers/scripts/korg.nanokontrol2",
        None,
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    script["id"] = json!("me.nano");
    script["name"] = json!("My nano");
    script["match"] = json!(["nanoKONTROL2 MIDI"]);
    script["buttons"] = json!({});
    let (s, v) = call(
        &app,
        "POST",
        "/api/io/controllers/scripts",
        Some(json!({ "script": script })),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        v["controllers"][0]["script"], "me.nano",
        "longer match wins"
    );
    assert!(st.io.scripts_dir.join("me.nano.json").exists());
    // A script that claims one CC twice is refused.
    script["knobs"] = json!({ "cc": [0] });
    let (s, _) = call(
        &app,
        "POST",
        "/api/io/controllers/scripts",
        Some(json!({ "script": script })),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = call(&app, "GET", "/api/io/controllers/scripts/no.such", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_eq!(st.io.controllers_msg()["type"], "controllers");
    let (s, v) = call(
        &app,
        "POST",
        "/api/io/controllers/velocity",
        Some(json!({ "port": NANO, "curve": { "fixed": 100 } })),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["controllers"][0]["velocity"], json!({ "fixed": 100 }));
}

/// Calls an MCP tool over `/mcp`: `Ok(structuredContent)` or `Err(error text)`.
async fn mcp_tool(app: &Router, name: &str, args: Value) -> Result<Value, String> {
    let (s, v) = call(
        app,
        "POST",
        "/mcp",
        Some(json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": { "name": name, "arguments": args } })),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let r = &v["result"];
    if r["isError"] == true {
        Err(r["content"][0]["text"].as_str().unwrap_or("").into())
    } else {
        Ok(r["structuredContent"].clone())
    }
}

#[tokio::test]
async fn agents_list_assign_and_focus_controllers_over_mcp() {
    let (app, _st, _midi) = studio();
    call(
        &app,
        "POST",
        "/api/io/midi/connect",
        Some(json!({ "id": NANO })),
    )
    .await;
    let v = mcp_tool(&app, "list_controllers", json!({})).await.unwrap();
    assert!(
        v["scripts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["id"] == "me.box"),
        "{v}"
    );
    assert_eq!(v["controllers"][0]["port"], NANO);
    assert_eq!(v["controllers"][0]["script"], "korg.nanokontrol2");

    let v = mcp_tool(
        &app,
        "assign_controller",
        json!({ "port": NANO, "script": "me.box" }),
    )
    .await
    .unwrap();
    assert_eq!(v["controllers"][0]["script"], "me.box");
    assert_eq!(v["controllers"][0]["assigned"], true);
    let e = mcp_tool(
        &app,
        "assign_controller",
        json!({ "port": NANO, "script": "no.such" }),
    )
    .await
    .unwrap_err();
    assert!(e.contains("no.such"), "{e}");
    let v = mcp_tool(
        &app,
        "assign_controller",
        json!({ "port": NANO, "script": "auto" }),
    )
    .await
    .unwrap();
    assert_eq!(v["controllers"][0]["script"], "korg.nanokontrol2");
    assert_eq!(v["controllers"][0]["assigned"], false);

    mcp_tool(
        &app,
        "create_track",
        json!({ "name": "Bass", "instrument": "synth.basic" }),
    )
    .await
    .unwrap();
    let v = mcp_tool(&app, "focus_controllers", json!({ "track": "Bass" }))
        .await
        .unwrap();
    assert_eq!(v["focus"]["track_name"], "Bass", "{v}");
    assert_eq!(v["focus"]["device_kind"], "synth.basic", "{v}");
    let label = studio_engine::device_info("synth.basic").unwrap().params[0].name;
    assert_eq!(v["controllers"][0]["view"]["knobs"][0]["label"], label);

    let (_, actions) = call(&app, "GET", "/api/actions?limit=50", None).await;
    let assigns = actions
        .as_array()
        .unwrap()
        .iter()
        .filter(|a| a["what"] == "controller_assign" && a["actor"]["kind"] == "agent")
        .count();
    assert_eq!(assigns, 2, "{actions}");
}
