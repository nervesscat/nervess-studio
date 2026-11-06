//! The protocol the UI and agents code against, end to end over real sockets: HTTP, `/ws` and
//! MCP at `/mcp` on one running server, plus the built UI at `/`. Silent clock, no device.

use futures_util::StreamExt;
use reqwest::{Client, StatusCode};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;
use studio_server::transport::AudioMode;
use studio_server::{start, Options, Running};
use tokio_tungstenite::tungstenite::Message;

struct Studio {
    r: Running,
    c: Client,
    data: PathBuf,
}

impl Studio {
    async fn start(tag: &str, ui: Option<PathBuf>) -> Self {
        let data = std::env::temp_dir().join(format!("studio-proto-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let opts = Options {
            port: 0,
            data: data.clone(),
            ui,
            audio: AudioMode::Silent,
            ..Default::default()
        };
        Self {
            r: start(&opts).await.unwrap(),
            c: Client::new(),
            data,
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.r.url())
    }

    async fn get(&self, path: &str) -> Value {
        let resp = self.c.get(self.url(path)).send().await.unwrap();
        assert!(resp.status().is_success(), "GET {path}: {}", resp.status());
        resp.json().await.unwrap()
    }

    async fn post_status(&self, path: &str, body: Value) -> (StatusCode, Value) {
        let resp = self
            .c
            .post(self.url(path))
            .json(&body)
            .send()
            .await
            .unwrap();
        let s = resp.status();
        (s, resp.json().await.unwrap_or(Value::Null))
    }

    async fn post(&self, path: &str, body: Value) -> Value {
        let (s, v) = self.post_status(path, body).await;
        assert!(s.is_success(), "POST {path}: {s} {v}");
        v
    }

    async fn post_bytes(&self, path: &str, body: Vec<u8>) -> Value {
        let resp = self.c.post(self.url(path)).body(body).send().await.unwrap();
        let s = resp.status();
        let v: Value = resp.json().await.unwrap_or(Value::Null);
        assert!(s.is_success(), "POST {path}: {s} {v}");
        v
    }

    /// A synth track with a four-beat clip of three notes; returns (track, clip).
    async fn synth_track(&self) -> (u64, u64) {
        let created = |v: &Value, i: usize| v["outcomes"][i]["created"][0].as_u64().unwrap();
        let v = self
            .post(
                "/api/commands",
                json!({ "commands": [{ "type": "add_track", "name": "Keys", "kind": "instrument", "color": null, "index": null }] }),
            )
            .await;
        let track = created(&v, 0);
        let v = self
            .post(
                "/api/commands",
                json!({ "commands": [
                    { "type": "set_instrument", "track": track, "kind": "synth.basic", "name": null },
                    { "type": "add_midi_clip", "track": track, "start": 0.0, "length": 4.0, "name": null },
                ] }),
            )
            .await;
        let clip = created(&v, 1);
        let notes: Vec<Value> = [60, 64, 67]
            .iter()
            .enumerate()
            .map(|(i, p)| json!({ "pitch": p, "start": i as f64, "length": 1.0, "velocity": 0.8 }))
            .collect();
        self.post(
            "/api/commands",
            json!({ "commands": [{ "type": "add_notes", "clip": clip, "notes": notes }] }),
        )
        .await;
        (track, clip)
    }

    fn events(&self) -> Vec<String> {
        studio_log::read_all(&self.data.join("actions.jsonl"))
            .unwrap()
            .into_iter()
            .filter_map(|e| match e.action {
                studio_core::Action::Event { what, .. } => Some(what),
                _ => None,
            })
            .collect()
    }

    async fn stop(self) {
        self.r.shutdown().await.unwrap();
        let _ = std::fs::remove_dir_all(&self.data);
    }
}

/// An MCP client over streamable HTTP.
struct Mcp<'a> {
    s: &'a Studio,
    sid: String,
    next: u64,
}

impl<'a> Mcp<'a> {
    async fn connect(s: &'a Studio, name: &str) -> Mcp<'a> {
        let resp = s
            .c
            .post(s.url("/mcp"))
            .json(&json!({
                "jsonrpc": "2.0", "id": 0, "method": "initialize",
                "params": { "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": name, "version": "1" } },
            }))
            .send()
            .await
            .unwrap();
        assert!(resp.status().is_success());
        let sid = resp.headers()["mcp-session-id"]
            .to_str()
            .unwrap()
            .to_string();
        let init: Value = resp.json().await.unwrap();
        assert!(
            init["result"]["capabilities"]["tools"].is_object(),
            "{init}"
        );
        let resp =
            s.c.post(s.url("/mcp"))
                .header("mcp-session-id", &sid)
                .json(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }))
                .send()
                .await
                .unwrap();
        assert_eq!(resp.status(), StatusCode::ACCEPTED);
        Mcp { s, sid, next: 1 }
    }

    async fn rpc(&mut self, method: &str, params: Value) -> Value {
        self.next += 1;
        let resp: Value = self
            .s
            .c
            .post(self.s.url("/mcp"))
            .header("mcp-session-id", &self.sid)
            .json(&json!({ "jsonrpc": "2.0", "id": self.next, "method": method, "params": params }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(resp["id"], self.next, "{resp}");
        resp
    }

    /// Calls a tool and parses its text result as JSON (or returns the error text).
    async fn call(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        let r = self
            .rpc("tools/call", json!({ "name": tool, "arguments": args }))
            .await;
        if let Some(e) = r.get("error") {
            return Err(e.to_string());
        }
        let r = &r["result"];
        let text = r["content"][0]["text"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        if r["isError"] == true {
            return Err(text);
        }
        Ok(serde_json::from_str(&text).unwrap_or(Value::String(text)))
    }
}

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn socket(s: &Studio) -> Socket {
    let url = format!("ws://{}/ws", s.r.addr);
    tokio_tungstenite::connect_async(url).await.unwrap().0
}

/// The next message of `kind` within two seconds that satisfies `pred`.
async fn next_msg(ws: &mut Socket, kind: &str, pred: impl Fn(&Value) -> bool) -> Value {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    loop {
        match tokio::time::timeout_at(deadline, ws.next()).await {
            Ok(Some(Ok(Message::Text(t)))) => {
                let v: Value = serde_json::from_str(&t).unwrap();
                if v["type"] == kind && pred(&v) {
                    return v;
                }
            }
            Ok(Some(Ok(_))) => {}
            other => panic!("no {kind} message: {other:?}"),
        }
    }
}

#[tokio::test]
async fn an_agent_edits_over_mcp_and_the_ui_sees_it_live() {
    let s = Studio::start("mcp", None).await;
    let mut ws = socket(&s).await;
    let first = next_msg(&mut ws, "project", |_| true).await;
    assert_eq!(first["project"]["tracks"], json!([]));

    let mut mcp = Mcp::connect(&s, "test-agent").await;
    let tools = mcp.rpc("tools/list", json!({})).await;
    let names: Vec<&str> = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    for t in ["create_track", "get_project", "add_notes", "undo"] {
        assert!(names.contains(&t), "{t} in {names:?}");
    }
    let made = mcp
        .call(
            "create_track",
            json!({ "name": "Bass", "instrument": "basic", "notes": "C2:1 E2:1 G2:1 C3:1" }),
        )
        .await
        .unwrap();
    let track = made["track"].as_u64().unwrap();

    // The UI's socket gets the new project without asking.
    let p = next_msg(&mut ws, "project", |v| {
        v["project"]["tracks"]
            .as_array()
            .is_some_and(|t| !t.is_empty())
    })
    .await;
    assert_eq!(p["project"]["tracks"][0]["id"], track);
    assert_eq!(p["project"]["can_undo"], true);

    // The action log names the agent; the UI's undo takes the agent's step back.
    let actions = s.get("/api/actions?limit=50").await;
    let by_agent = actions
        .as_array()
        .unwrap()
        .iter()
        .any(|a| a["actor"]["name"] == "test-agent" && a["action"] == "command");
    assert!(by_agent, "{actions}");
    s.post("/api/undo", json!({})).await;
    let p = mcp.call("get_project", json!({})).await.unwrap();
    assert_eq!(p["tracks"].as_array().map_or(0, Vec::len), 0, "{p}");

    // Bad tool calls are errors to the agent, not to the studio.
    assert!(mcp.call("no_such_tool", json!({})).await.is_err());
    assert!(mcp
        .call("add_notes", json!({ "clip": 424242, "notes": "C4:1" }))
        .await
        .is_err());
    s.get("/api/project").await;
    s.stop().await;
}

#[tokio::test]
async fn files_new_save_open_and_recent() {
    let s = Studio::start("files", None).await;
    let mut ws = socket(&s).await;
    s.synth_track().await;
    let cur = s.get("/api/files/current").await;
    assert_eq!(
        (cur["dirty"].clone(), cur["path"].clone()),
        (json!(true), Value::Null)
    );
    let (st, _) = s.post_status("/api/files/save", json!({})).await;
    assert_eq!(st, StatusCode::CONFLICT, "nowhere to save yet");

    let saved = s
        .post("/api/files/save-as", json!({ "path": "song" }))
        .await;
    let path = saved["path"].as_str().unwrap().to_string();
    assert!(
        Path::new(&path).is_file() && path.ends_with("song.nervess"),
        "{path}"
    );
    assert_eq!(saved["dirty"], false);
    let p = next_msg(&mut ws, "project", |v| {
        v["project"]["file"]["path"].is_string()
    })
    .await;
    assert_eq!(p["project"]["file"]["path"], path);

    let fresh = s.post("/api/files/new", json!({ "name": "Second" })).await;
    assert_eq!(
        (fresh["name"].clone(), fresh["path"].clone()),
        (json!("Second"), Value::Null)
    );
    assert_eq!(s.get("/api/project").await["tracks"], json!([]));

    let opened = s.post("/api/files/open", json!({ "path": path })).await;
    assert_eq!(opened["path"], path);
    assert_eq!(
        s.get("/api/project").await["tracks"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let (st, _) = s
        .post_status("/api/files/open", json!({ "path": "missing.nervess" }))
        .await;
    assert!(st.is_client_error(), "{st}");

    let recent = s.get("/api/files/recent").await;
    assert_eq!(recent[0]["path"], path, "{recent}");
    let ev = s.events();
    assert!(ev.contains(&"project_saved".to_string()), "{ev:?}");
    assert!(
        ev.iter().filter(|e| *e == "project_loaded").count() >= 2,
        "{ev:?}"
    );
    s.stop().await;
}

#[tokio::test]
async fn midi_round_trips_and_bounces_write_the_mix_and_stems() {
    let s = Studio::start("midi", None).await;
    let (track, _) = s.synth_track().await;

    let resp =
        s.c.post(s.url("/api/export/midi"))
            .json(&json!({}))
            .send()
            .await
            .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let smf = resp.bytes().await.unwrap().to_vec();
    assert_eq!(&smf[..4], b"MThd");

    let bounce = s
        .post(
            "/api/export/wav",
            json!({ "path": "bounce/mix.wav", "stems": true, "tail_seconds": 0.25 }),
        )
        .await;
    let files = bounce["files"].as_array().unwrap();
    assert_eq!(files.len(), 2, "mix and one stem: {bounce}");
    for f in files {
        let p = f["path"].as_str().unwrap();
        let bytes = std::fs::read(p).unwrap();
        assert_eq!(&bytes[..4], b"RIFF", "{p}");
        assert!(bytes.len() > 48_000, "{p}: {} bytes", bytes.len());
    }
    assert!(files.iter().any(|f| f["track"] == track), "{bounce}");
    assert!(s.events().contains(&"render".to_string()));

    s.post("/api/files/new", json!({})).await;
    let imported = s.post_bytes("/api/import/midi", smf).await;
    assert!(imported["notes"].as_u64().unwrap() >= 3, "{imported}");
    let p = s.get("/api/project").await;
    let notes: usize = p["clips"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["content"]["notes"].as_array().map_or(0, Vec::len))
        .sum();
    assert_eq!(notes, 3, "{p}");
    // One undo step takes the whole import back.
    s.post("/api/undo", json!({})).await;
    assert_eq!(s.get("/api/project").await["clips"], json!([]));

    let resp =
        s.c.post(s.url("/api/import/midi"))
            .body(b"not a midi file".to_vec())
            .send()
            .await
            .unwrap();
    assert!(resp.status().is_client_error());
    s.stop().await;
}

/// A 16-bit mono WAV of `n` frames of a quiet square wave.
fn wav(n: u32) -> Vec<u8> {
    let mut b = Vec::new();
    let data = n * 2;
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes()); // PCM
    b.extend_from_slice(&1u16.to_le_bytes()); // mono
    b.extend_from_slice(&48_000u32.to_le_bytes());
    b.extend_from_slice(&96_000u32.to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data.to_le_bytes());
    for i in 0..n {
        let v: i16 = if (i / 50) % 2 == 0 { 4000 } else { -4000 };
        b.extend_from_slice(&v.to_le_bytes());
    }
    b
}

#[tokio::test]
async fn audio_imports_onto_a_new_track() {
    let s = Studio::start("audio", None).await;
    let v = s
        .post_bytes(
            "/api/import/audio?name=hit.wav&add_track=true&start=2",
            wav(24_000),
        )
        .await;
    assert!((v["seconds"].as_f64().unwrap() - 0.5).abs() < 1e-6, "{v}");
    assert!(Path::new(v["path"].as_str().unwrap()).is_file());
    let p = s.get("/api/project").await;
    assert_eq!(p["tracks"][0]["kind"], "audio", "{p}");
    assert_eq!(p["clips"][0]["start"], 2.0, "{p}");
    let resp =
        s.c.post(s.url("/api/import/audio?name=x.wav"))
            .body(b"RIFF....nope".to_vec())
            .send()
            .await
            .unwrap();
    assert!(resp.status().is_client_error());
    s.stop().await;
}

#[tokio::test]
async fn events_are_logged_and_bad_requests_answer_json_errors() {
    let s = Studio::start("events", None).await;
    s.post(
        "/api/event",
        json!({ "what": "preset_browse", "detail": { "kind": "synth.basic" } }),
    )
    .await;
    let (st, v) = s.post_status("/api/event", json!({ "what": "" })).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert!(v["error"].is_string());
    let (st, v) = s
        .post_status(
            "/api/commands",
            json!({ "commands": [{ "type": "remove_track", "track": 777 }] }),
        )
        .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(v["error"].is_string(), "{v}");
    let (st, _) = s
        .post_status("/api/transport", json!({ "action": "seek" }))
        .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert!(s.events().contains(&"preset_browse".to_string()));
    s.stop().await;
}

#[tokio::test]
async fn the_built_ui_is_served_at_the_root() {
    let ui = std::env::temp_dir().join(format!("studio-proto-dist-{}", std::process::id()));
    std::fs::create_dir_all(ui.join("assets")).unwrap();
    std::fs::write(
        ui.join("index.html"),
        "<!doctype html><title>studio</title>",
    )
    .unwrap();
    std::fs::write(ui.join("assets/app-1234.js"), "console.log(1)").unwrap();
    let s = Studio::start("ui", Some(ui.clone())).await;

    let get = |p: &str| s.c.get(s.url(p)).send();
    let index = get("/").await.unwrap();
    assert_eq!(index.status(), StatusCode::OK);
    assert!(index.headers()["content-type"]
        .to_str()
        .unwrap()
        .starts_with("text/html"));
    assert!(index
        .text()
        .await
        .unwrap()
        .contains("<title>studio</title>"));
    let js = get("/assets/app-1234.js").await.unwrap();
    assert!(js.headers()["content-type"]
        .to_str()
        .unwrap()
        .contains("javascript"));
    assert!(js.headers()["cache-control"]
        .to_str()
        .unwrap()
        .contains("immutable"));
    // Client-side routes get the app; missing assets and unknown API paths do not.
    let route = get("/mixer").await.unwrap();
    assert!(route
        .text()
        .await
        .unwrap()
        .contains("<title>studio</title>"));
    assert_eq!(
        get("/assets/missing.js").await.unwrap().status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        get("/api/nope").await.unwrap().status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        get("/../Cargo.toml").await.unwrap().status(),
        StatusCode::NOT_FOUND
    );
    s.stop().await;
    let _ = std::fs::remove_dir_all(&ui);
}
