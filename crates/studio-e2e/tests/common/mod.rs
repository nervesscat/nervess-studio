//! Shared helpers for the server tests: a studio server on a free port with its own data dir,
//! and clients for its HTTP API, its WebSocket and its MCP endpoint.

#![allow(dead_code)]

use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

/// How long any single request or wait may take before the test fails.
pub const TIMEOUT: Duration = Duration::from_secs(10);

/// A fresh, unique directory under the system temp dir, removed on drop.
pub struct TempDir(pub PathBuf);

impl TempDir {
    pub fn new(tag: &str) -> Self {
        static N: AtomicU64 = AtomicU64::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let dir = std::env::temp_dir().join(format!(
            "studio-e2e-{tag}-{}-{n}-{nanos}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A studio server serving on 127.0.0.1 with its own data dir.
pub struct Server {
    running: Option<studio_server::Running>,
    pub addr: std::net::SocketAddr,
    pub http: reqwest::Client,
    dir: TempDir,
}

impl Server {
    pub async fn start(tag: &str) -> Self {
        let dir = TempDir::new(tag);
        let opts = studio_server::Options {
            port: 0,
            data: dir.path().join("data"),
            ..Default::default()
        };
        let running = studio_server::start(&opts).await.expect("server starts");
        let http = reqwest::Client::builder()
            .no_proxy()
            .timeout(TIMEOUT)
            .build()
            .unwrap();
        Self {
            addr: running.addr,
            running: Some(running),
            http,
            dir,
        }
    }

    pub fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.addr)
    }

    /// The server's data dir (action log, autosaves, projects).
    pub fn data(&self) -> PathBuf {
        self.dir.path().join("data")
    }

    /// A scratch dir next to the data dir, removed with the server.
    pub fn scratch(&self) -> PathBuf {
        let p = self.dir.path().join("scratch");
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    async fn reply(resp: reqwest::Response) -> (u16, Value) {
        let status = resp.status().as_u16();
        let text = resp.text().await.unwrap_or_default();
        (status, serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    pub async fn get(&self, path: &str) -> (u16, Value) {
        let resp = self.http.get(self.url(path)).send().await.unwrap();
        Self::reply(resp).await
    }

    pub async fn post(&self, path: &str, body: Value) -> (u16, Value) {
        let resp = self
            .http
            .post(self.url(path))
            .json(&body)
            .send()
            .await
            .unwrap();
        Self::reply(resp).await
    }

    pub async fn post_empty(&self, path: &str) -> (u16, Value) {
        let resp = self.http.post(self.url(path)).send().await.unwrap();
        Self::reply(resp).await
    }

    /// `POST /api/commands` with a list of commands.
    pub async fn commands(&self, commands: Value) -> (u16, Value) {
        self.post("/api/commands", json!({ "commands": commands }))
            .await
    }

    /// Runs commands that must succeed; returns the ids they created, flattened.
    pub async fn exec(&self, commands: Value) -> Vec<u64> {
        let (s, v) = self.commands(commands.clone()).await;
        assert_eq!(s, 200, "{commands} -> {v}");
        v["outcomes"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|o| o["created"].as_array().unwrap().clone())
            .map(|id| id.as_u64().unwrap())
            .collect()
    }

    /// `GET /api/project`: the model plus revision, undo state and file status.
    pub async fn project(&self) -> Value {
        let (s, v) = self.get("/api/project").await;
        assert_eq!(s, 200);
        v
    }

    /// The project model only, without the session fields (revision, undo state, file).
    pub async fn model(&self) -> Value {
        model_of(&self.project().await)
    }

    /// Every entry of `actions.jsonl` in the data dir.
    pub fn log(&self) -> Vec<Value> {
        let text = std::fs::read_to_string(self.data().join("actions.jsonl")).unwrap_or_default();
        text.lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    /// Stops the server (autosave, `session_end`). The data dir lives as long as the returned
    /// guard.
    pub async fn stop(self) -> TempDir {
        let Server { running, dir, .. } = self;
        if let Some(r) = running {
            tokio::time::timeout(TIMEOUT, r.shutdown())
                .await
                .expect("shutdown in time")
                .expect("clean shutdown");
        }
        dir
    }
}

/// A project as `/api/project` or the WebSocket sends it, minus the session-only fields.
pub fn model_of(project: &Value) -> Value {
    let mut v = project.clone();
    if let Some(o) = v.as_object_mut() {
        for k in [
            "revision",
            "can_undo",
            "can_redo",
            "undo_label",
            "redo_label",
            "file",
        ] {
            o.remove(k);
        }
    }
    v
}

/// Whether two JSON values are equal, numbers compared at f32 precision: the server widens the
/// model's f32 fields to f64 in some replies (0.8 reads 0.800000011920929) but not in others.
pub fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            let (x, y) = (x.as_f64().unwrap(), y.as_f64().unwrap());
            x == y || (x - y).abs() <= 1e-6 * x.abs().max(y.abs())
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(x, y)| same(x, y))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| same(v, w)))
        }
        _ => a == b,
    }
}

/// A registered instrument kind from `/api/devices`, preferring the basic synth.
pub async fn instrument_kind(server: &Server) -> String {
    let (_, devices) = server.get("/api/devices").await;
    let kinds: Vec<&str> = devices
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["role"] == "instrument")
        .filter_map(|d| d["kind"].as_str())
        .collect();
    assert!(!kinds.is_empty(), "some instrument is registered");
    kinds
        .iter()
        .find(|k| **k == "synth.basic")
        .unwrap_or(&kinds[0])
        .to_string()
}

/// A registered effect from `/api/devices`: its kind and the first of its params.
pub async fn effect_with_param(server: &Server) -> (String, Value) {
    let (_, devices) = server.get("/api/devices").await;
    let fx = devices
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["role"] == "effect" && d["params"].as_array().is_some_and(|p| !p.is_empty()))
        .expect("some effect with params is registered")
        .clone();
    (
        fx["kind"].as_str().unwrap().to_string(),
        fx["params"][0].clone(),
    )
}

/// A WebSocket client of `/ws`.
pub struct Ws {
    stream: WebSocketStream<MaybeTlsStream<TcpStream>>,
}

impl Ws {
    pub async fn connect(server: &Server) -> Self {
        let url = format!("ws://{}/ws", server.addr);
        let (stream, _) = tokio::time::timeout(TIMEOUT, tokio_tungstenite::connect_async(url))
            .await
            .expect("ws connects in time")
            .expect("ws connects");
        Self { stream }
    }

    /// The next JSON message.
    pub async fn next(&mut self) -> Value {
        loop {
            let msg = tokio::time::timeout(TIMEOUT, self.stream.next())
                .await
                .expect("a ws message in time")
                .expect("the socket stays open")
                .expect("a ws message");
            match msg {
                Message::Text(t) => return serde_json::from_str(t.as_str()).unwrap(),
                Message::Ping(p) => {
                    let _ = self.stream.send(Message::Pong(p)).await;
                }
                Message::Close(c) => panic!("socket closed: {c:?}"),
                _ => {}
            }
        }
    }

    /// The next `{type:"project"}` message's project, skipping live messages.
    pub async fn next_project(&mut self) -> Value {
        loop {
            let m = self.next().await;
            if m["type"] == "project" {
                return m["project"].clone();
            }
        }
    }

    /// Waits for a project at `revision` or later.
    pub async fn project_at(&mut self, revision: u64) -> Value {
        loop {
            let p = self.next_project().await;
            if p["revision"].as_u64().unwrap() >= revision {
                return p;
            }
        }
    }

    pub async fn close(mut self) {
        let _ = self.stream.close(None).await;
    }
}

/// An MCP client of `/mcp` (streamable HTTP, JSON replies).
pub struct Mcp {
    http: reqwest::Client,
    url: String,
    pub session: Option<String>,
    next_id: u64,
}

impl Mcp {
    pub fn new(server: &Server) -> Self {
        Self {
            http: server.http.clone(),
            url: server.url("/mcp"),
            session: None,
            next_id: 1,
        }
    }

    /// `initialize` as `client`; keeps the session id the server hands out.
    pub async fn connect(server: &Server, client: &str) -> (Self, Value) {
        let mut c = Self::new(server);
        let init = c
            .rpc(
                "initialize",
                json!({
                    "protocolVersion": "2025-06-18",
                    "capabilities": {},
                    "clientInfo": { "name": client, "version": "1" },
                }),
            )
            .await;
        c.notify("notifications/initialized").await;
        (c, init)
    }

    /// Posts one JSON-RPC message; returns the status, the session header and the body.
    pub async fn post(&mut self, msg: &Value) -> (u16, Option<String>, Value) {
        let mut req = self
            .http
            .post(&self.url)
            .header("accept", "application/json, text/event-stream")
            .json(msg);
        if let Some(sid) = &self.session {
            req = req.header("mcp-session-id", sid);
        }
        let resp = req.send().await.expect("mcp answers");
        let status = resp.status().as_u16();
        let sid = resp
            .headers()
            .get("mcp-session-id")
            .and_then(|v| v.to_str().ok())
            .map(String::from);
        if let Some(s) = &sid {
            self.session = Some(s.clone());
        }
        let text = resp.text().await.unwrap_or_default();
        (
            status,
            sid,
            serde_json::from_str(&text).unwrap_or(Value::Null),
        )
    }

    /// Posts one message in this session, reporting transport failures instead of panicking.
    pub async fn try_post(&self, msg: &Value) -> Result<(u16, Value), String> {
        let mut req = self.http.post(&self.url).json(msg);
        if let Some(sid) = &self.session {
            req = req.header("mcp-session-id", sid);
        }
        let resp = req.send().await.map_err(|e| format!("{e:?}"))?;
        let status = resp.status().as_u16();
        let text = resp.text().await.map_err(|e| format!("{e:?}"))?;
        Ok((status, serde_json::from_str(&text).unwrap_or(Value::Null)))
    }

    /// A request: the whole JSON-RPC reply (with `result` or `error`).
    pub async fn rpc(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        let (status, _, reply) = self
            .post(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))
            .await;
        assert_eq!(status, 200, "{method}: {reply}");
        assert_eq!(reply["jsonrpc"], "2.0", "{reply}");
        assert_eq!(reply["id"], id, "{reply}");
        reply
    }

    /// A notification: no reply, 202.
    pub async fn notify(&mut self, method: &str) {
        let (status, _, _) = self
            .post(&json!({ "jsonrpc": "2.0", "method": method }))
            .await;
        assert_eq!(status, 202, "{method}");
    }

    /// `tools/call`: `Ok(structuredContent)`, or `Err(text)` for a tool error. Panics on a
    /// protocol error.
    pub async fn call(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        let reply = self
            .rpc("tools/call", json!({ "name": tool, "arguments": args }))
            .await;
        assert!(reply.get("error").is_none(), "{tool}: {reply}");
        let r = &reply["result"];
        assert!(r["content"].is_array(), "{tool}: {reply}");
        if r["isError"] == true {
            Err(r["content"][0]["text"].as_str().unwrap_or("").to_string())
        } else {
            Ok(r["structuredContent"].clone())
        }
    }

    /// A tool call that must succeed.
    pub async fn ok(&mut self, tool: &str, args: Value) -> Value {
        match self.call(tool, args.clone()).await {
            Ok(v) => v,
            Err(e) => panic!("{tool} {args} failed: {e}"),
        }
    }
}
