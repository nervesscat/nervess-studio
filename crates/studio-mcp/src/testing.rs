//! Test helpers: a fresh studio and calls through [`crate::handle`], the way a client sends them.
//! Each tool module's tests use these, e.g.
//! `let mut s = Studio::new(); let v = s.call("create_track", json!({...})).unwrap();`

use crate::{handle, Ctx};
use serde_json::{json, Value};
use std::path::PathBuf;
use studio_core::{Actor, Project, Session};

/// Tests that change the process-wide plugin registry (`studio_host::set_plugins`) or rely on it
/// being empty hold this, so they do not see each other's plugins.
pub static PLUGIN_REGISTRY: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Tests that install the process-wide soundbank resolver (so renders can read
/// `soundbank:` paths) hold this: the resolver is one per process, while each test has its own
/// data dir.
pub static SOUNDBANK_RESOLVER: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub struct Studio {
    pub session: Session,
    pub data_dir: PathBuf,
    /// A fake studio around the session, for the tools that need one.
    pub host: Option<FakeHost>,
    next_id: u64,
}

/// A host whose transport just keeps its state, and that remembers the project file.
#[derive(Default)]
pub struct FakeHost {
    pub status: Option<crate::TransportStatus>,
    pub file: Option<(Option<PathBuf>, u64)>,
    /// How many times the project was replaced (open, new).
    pub loads: usize,
    /// Every audition asked for: (track, pitches, velocity, seconds).
    pub auditions: Vec<(u64, Vec<u8>, f32, f64)>,
    /// What the next capture returns, and every capture asked for: (track, start).
    pub capture: Option<crate::CapturedMidi>,
    pub captures: Vec<(Option<u64>, Option<f64>)>,
    /// What [`crate::Host::cpu`] reports: shares by device id and by track id.
    pub cpu: Vec<(u64, f64)>,
    pub track_cpu: Vec<(u64, f64)>,
    /// The record settings patches merged so far.
    pub record_settings: serde_json::Map<String, serde_json::Value>,
    /// Every controller script chosen: (port, script).
    pub assigned: Vec<(String, Option<Option<String>>)>,
    /// Where the controllers' knobs point: (track, device).
    pub focus: (Option<u64>, Option<u64>),
}

impl crate::Host for FakeHost {
    fn transport(
        &mut self,
        _project: &Project,
        action: crate::TransportAction,
    ) -> Result<crate::TransportStatus, String> {
        use crate::TransportAction::*;
        let mut s = self.status.unwrap_or(crate::TransportStatus {
            playing: false,
            position_beats: 0.0,
        });
        match action {
            Status => {}
            Play => s.playing = true,
            Stop => s.playing = false,
            Seek(b) => s.position_beats = b,
        }
        self.status = Some(s);
        Ok(s)
    }

    fn project_file(&self) -> Option<PathBuf> {
        self.file.as_ref().and_then(|(p, _)| p.clone())
    }

    fn set_project_file(&mut self, path: Option<PathBuf>, revision: u64) {
        self.file = Some((path, revision));
    }

    fn project_loaded(&mut self) {
        self.loads += 1;
    }

    fn record_settings(&mut self, patch: &serde_json::Value) -> Result<serde_json::Value, String> {
        let obj = patch.as_object().ok_or("not an object")?;
        self.record_settings
            .extend(obj.iter().map(|(k, v)| (k.clone(), v.clone())));
        Ok(serde_json::json!({ "settings": self.record_settings }))
    }

    /// Every track of the project at -6 dB peak, plus one the project does not have.
    fn meters(&mut self) -> Result<crate::LiveMeters, String> {
        let l = crate::MeterLevel {
            peak_db: Some(-6.0),
            rms_db: Some(-12.04),
        };
        Ok(crate::LiveMeters {
            playing: self.status.is_some_and(|s| s.playing),
            tracks: vec![(1, l), (2, l), (9999, l)],
            master: l,
            clipped: false,
        })
    }

    fn cpu(&mut self) -> Result<crate::LiveCpu, String> {
        Ok(crate::LiveCpu {
            playing: self.status.is_some_and(|s| s.playing),
            engine: 0.25,
            devices: self.cpu.clone(),
            tracks: self.track_cpu.clone(),
            master: 0.0,
        })
    }

    fn audition(
        &mut self,
        track: u64,
        pitches: &[u8],
        velocity: f32,
        seconds: f64,
    ) -> Result<(), String> {
        self.auditions
            .push((track, pitches.to_vec(), velocity, seconds));
        Ok(())
    }

    fn capture_midi(
        &mut self,
        track: Option<u64>,
        start: Option<f64>,
    ) -> Result<Option<crate::CapturedMidi>, String> {
        self.captures.push((track, start));
        Ok(self.capture.take())
    }

    fn capture_notes(&mut self) -> Option<usize> {
        Some(self.capture.as_ref().map_or(0, |c| c.commands.len()))
    }

    /// One script, no controller connected, and the focus as set.
    fn controllers(&mut self) -> Result<Value, String> {
        Ok(json!({
            "scripts": [{ "id": "fake.pad", "name": "Fake pad", "vendor": "Test", "knobs": 8 }],
            "focus": { "track": self.focus.0, "device": self.focus.1, "page": 0, "bank": 0 },
            "controllers": [],
        }))
    }

    fn assign_controller(
        &mut self,
        port: &str,
        script: Option<Option<String>>,
    ) -> Result<Value, String> {
        self.assigned.push((port.into(), script));
        self.controllers()
    }

    /// Keeps the focus as given (the studio would pick a track's first device).
    fn focus_controllers(
        &mut self,
        track: Option<u64>,
        device: Option<u64>,
    ) -> Result<Value, String> {
        self.focus = (track, device);
        self.controllers()
    }
}

impl Studio {
    pub fn new() -> Self {
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let data_dir =
            std::env::temp_dir().join(format!("studio-mcp-test-{}-{n}", std::process::id()));
        Self {
            session: Session::new(Project::default()),
            data_dir,
            host: None,
            next_id: 1,
        }
    }

    /// Sends one JSON-RPC request and returns the whole reply.
    pub fn rpc(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        let mut ctx = Ctx::new(
            &mut self.session,
            Actor::agent("test"),
            self.data_dir.clone(),
        );
        ctx.host = self.host.as_mut().map(|h| h as &mut dyn crate::Host);
        handle(
            &mut ctx,
            &json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }),
        )
        .expect("requests get replies")
    }

    /// Calls a tool: `Ok(structuredContent)`, or `Err(error text)` when the tool failed.
    pub fn call(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        let reply = self.rpc("tools/call", json!({ "name": tool, "arguments": args }));
        if let Some(e) = reply.get("error") {
            return Err(format!("protocol error: {e}"));
        }
        let r = &reply["result"];
        if r["isError"] == json!(true) {
            Err(r["content"][0]["text"].as_str().unwrap_or("").to_string())
        } else {
            Ok(r["structuredContent"].clone())
        }
    }

    /// Calls a tool that must succeed.
    pub fn ok(&mut self, tool: &str, args: Value) -> Value {
        self.call(tool, args.clone())
            .unwrap_or_else(|e| panic!("{tool} {args} failed: {e}"))
    }

    pub fn project(&self) -> &Project {
        self.session.project()
    }
}

#[test]
fn lists_tools_resources_and_answers_calls() {
    let mut s = Studio::new();
    let init = s.rpc("initialize", json!({ "clientInfo": { "name": "t" } }));
    assert!(init["result"]["capabilities"]["resources"].is_object());
    let tools = s.rpc("tools/list", json!({}));
    let names: Vec<&str> = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"execute"));
    let mut sorted = names.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), names.len(), "tool names are unique");

    let res = s.rpc("resources/read", json!({ "uri": "studio://project" }));
    assert!(res["result"]["contents"][0]["text"]
        .as_str()
        .unwrap()
        .contains("tempo_bpm"));
    assert!(s.rpc("resources/read", json!({ "uri": "nope" }))["error"].is_object());
    assert!(s.rpc("prompts/list", json!({}))["result"]["prompts"].is_array());

    s.ok(
        "execute",
        json!({ "commands": [{ "type": "set_tempo", "bpm": 90.0 }] }),
    );
    assert_eq!(s.project().tempo_bpm, 90.0);
    assert!(s
        .call(
            "execute",
            json!({ "commands": [{ "type": "set_tempo", "bpm": 1.0 }] })
        )
        .is_err());
}

#[test]
fn a_plan_is_one_undo_step_with_known_ids() {
    use crate::plan::Plan;
    use studio_core::{Command, Source, TrackKind};
    let mut s = Studio::new();
    let mut ctx = Ctx::new(&mut s.session, Actor::agent("test"), s.data_dir.clone());
    let mut plan = Plan::new(&ctx);
    let t = plan
        .create(Command::AddTrack {
            name: "Lead".into(),
            kind: TrackKind::Instrument,
            color: None,
            index: None,
        })
        .unwrap();
    let d = plan
        .create(Command::SetInstrument {
            track: t,
            kind: "synth.basic".into(),
            name: None,
        })
        .unwrap();
    assert!(plan.push(Command::RemoveTrack { track: 999 }).is_err());
    let outcomes = plan.commit(&mut ctx).unwrap();
    assert_eq!(outcomes[0].created, vec![t]);
    assert_eq!(outcomes[1].created, vec![d]);
    assert!(ctx.session.undo(&Actor::agent("test"), Source::Mcp));
    assert!(ctx.session.project().tracks.is_empty());
}
