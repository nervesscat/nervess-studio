//! End to end: an agent makes a 16-bar track through the MCP server alone, the way a client
//! would (JSON-RPC through `studio_mcp::handle`), then listens to it with the analysis tools.

use serde_json::{json, Value};
use std::path::PathBuf;
use studio_core::{Actor, Project, Session};
use studio_mcp::{handle, Ctx};

const BPM: f64 = 124.0;
const BARS: f64 = 16.0;

/// A scripted MCP client over an in-process studio. Keeps a compact log of every exchange and
/// prints it when the test fails.
struct Client {
    session: Session,
    actor: Actor,
    data_dir: PathBuf,
    next_id: u64,
    log: Vec<String>,
}

impl Client {
    /// A fresh studio; `tag` keeps the data dirs of tests running at once apart.
    fn new(tag: &str) -> Self {
        let data_dir =
            std::env::temp_dir().join(format!("studio-mcp-e2e-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data_dir);
        // As the server does: every action goes to the log in the data dir.
        let log = studio_log::ActionLog::open(data_dir.join("actions.jsonl")).expect("action log");
        Self {
            session: Session::new(Project::default()).with_sink(Box::new(log)),
            actor: Actor::agent("unnamed"),
            data_dir,
            next_id: 1,
            log: Vec::new(),
        }
    }

    fn send(&mut self, msg: Value) -> Option<Value> {
        let mut ctx = Ctx::new(&mut self.session, self.actor.clone(), self.data_dir.clone());
        let reply = handle(&mut ctx, &msg);
        self.actor = ctx.actor;
        reply
    }

    /// A JSON-RPC request; panics on a protocol error. Returns `result`.
    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        let reply = self
            .send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))
            .unwrap_or_else(|| panic!("request {method} got no reply"));
        assert_eq!(reply["jsonrpc"], "2.0");
        assert_eq!(reply["id"], id);
        if let Some(e) = reply.get("error") {
            self.log.push(format!("{method} -> PROTOCOL ERROR {e}"));
            panic!("{method}: protocol error {e}");
        }
        reply["result"].clone()
    }

    fn notify(&mut self, method: &str) {
        let reply = self.send(json!({ "jsonrpc": "2.0", "method": method }));
        assert!(reply.is_none(), "notification {method} got a reply");
        self.log.push(format!("{method} (notification)"));
    }

    /// Calls a tool that must succeed; returns its `structuredContent`.
    fn call(&mut self, tool: &str, args: Value) -> Value {
        let r = self.request("tools/call", json!({ "name": tool, "arguments": args }));
        let text = r["content"][0]["text"].as_str().unwrap_or("").to_string();
        if r["isError"] == json!(true) {
            self.log
                .push(format!("{tool} {} -> ERROR {text}", short(&args)));
            panic!("{tool} failed: {text}");
        }
        assert_eq!(r["content"][0]["type"], "text", "{tool}: text content");
        let v = r["structuredContent"].clone();
        self.log
            .push(format!("{tool} {} -> {}", short(&args), short(&v)));
        v
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("--- MCP session log ---");
            for l in &self.log {
                eprintln!("{l}");
            }
        }
        let _ = std::fs::remove_dir_all(&self.data_dir);
    }
}

fn short(v: &Value) -> String {
    let s = v.to_string();
    if s.chars().count() > 240 {
        format!("{}...", s.chars().take(240).collect::<String>())
    } else {
        s
    }
}

fn num(v: &Value, what: &str) -> f64 {
    v.as_f64()
        .unwrap_or_else(|| panic!("{what} is not a number: {v}"))
}

fn id(v: &Value, what: &str) -> u64 {
    v.as_u64()
        .unwrap_or_else(|| panic!("{what} is not an id: {v}"))
}

/// The device kinds `list_devices` offers, with their full entries.
fn kind<'a>(devices: &'a [Value], k: &str) -> &'a Value {
    devices
        .iter()
        .find(|d| d["kind"] == k)
        .unwrap_or_else(|| panic!("list_devices has no {k}"))
}

/// The name (not id) of a device's parameter, as list_devices describes it.
fn param_name(device: &Value, param_id: &str) -> String {
    device["params"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == param_id)
        .and_then(|p| p["name"].as_str())
        .unwrap_or_else(|| panic!("{} has no param {param_id}", device["kind"]))
        .to_string()
}

#[test]
fn an_agent_makes_a_16_bar_track() {
    let mut c = Client::new("track");

    // Handshake, as a client does it.
    let init = c.request(
        "initialize",
        json!({
            "protocolVersion": studio_mcp::PROTOCOL_VERSION,
            "capabilities": {},
            "clientInfo": { "name": "e2e-agent", "version": "1.0" },
        }),
    );
    assert_eq!(init["protocolVersion"], studio_mcp::PROTOCOL_VERSION);
    assert!(init["capabilities"]["tools"].is_object());
    assert!(!init["instructions"].as_str().unwrap_or("").is_empty());
    c.notify("notifications/initialized");
    let tools = c.request("tools/list", json!({}));
    let names: Vec<&str> = tools["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| {
            assert!(t["inputSchema"].is_object());
            t["name"].as_str().unwrap()
        })
        .collect();
    for t in [
        "list_devices",
        "execute",
        "write_drums",
        "write_bassline",
        "write_chords",
        "add_clip",
        "add_notes",
        "apply_preset",
        "set_params",
        "mix",
        "add_effect",
        "render_and_analyze",
        "analyze_mix",
        "undo",
    ] {
        assert!(names.contains(&t), "tools/list has no {t}");
    }

    // Pick real devices from the catalogue.
    let devices = c.call("list_devices", json!({}));
    let devices = devices["devices"]
        .as_array()
        .expect("list_devices returns devices")
        .clone();
    let drums = kind(&devices, "synth.drums");
    let bass = kind(&devices, "synth.mono");
    let pad = kind(&devices, "synth.poly");
    let lead = kind(&devices, "synth.mono");
    let delay = kind(&devices, "fx.delay");
    kind(&devices, "fx.limiter");
    assert!(num(&pad["presets"], "poly presets") > 0.0);
    let presets = c.call("list_presets", json!({ "kind": "synth.poly" }));
    let has = |n: &str| presets.to_string().contains(n);
    assert!(has("Warm Keys") && has("Sweep Pad"), "{presets}");

    c.call(
        "execute",
        json!({ "commands": [
            { "type": "set_project_name", "name": "E2E Night Drive" },
            { "type": "set_tempo", "bpm": BPM },
        ] }),
    );

    // Drums: 16 bars of house on the drum machine.
    let d = c.call(
        "write_drums",
        json!({ "genre": "house", "bars": 16, "track": "Drums", "instrument": drums["kind"], "preset": "909 House" }),
    );
    assert_eq!(d["created_track"], "Drums");
    assert_eq!(d["instrument"]["kind"], "synth.drums");
    assert_eq!(d["grid"]["kick"], "x...x...x...x...");

    // Bass, chords and lead from one progression: 4 bars, repeated 4 times.
    let prog = json!({ "key": "A minor", "progression": "i VI III VII", "start": 0, "repeat": 4 });
    let mut args = prog.clone();
    args.as_object_mut().unwrap().extend(
        json!({ "track": "Bass", "instrument": bass["kind"], "preset": "Classic Moog Bass", "style": "octave" })
            .as_object()
            .unwrap()
            .clone(),
    );
    let b = c.call("write_bassline", args);
    assert_eq!(b["chords"], json!(["Am", "F", "C", "G"]));
    assert_eq!(b["created_track"], "Bass");

    let mut args = prog.clone();
    args.as_object_mut().unwrap().extend(
        json!({ "track": "Chords", "instrument": pad["kind"], "rhythm": "offbeats", "voicing": "open", "octave": 4 })
            .as_object()
            .unwrap()
            .clone(),
    );
    let ch = c.call("write_chords", args);
    let pad_device = id(&ch["instrument"]["device"], "pad device");
    c.call(
        "apply_preset",
        json!({ "device": pad_device, "preset": "Warm Keys" }),
    );

    // Lead: a mono synth, a 16-bar clip from note text, then a second phrase with add_notes.
    let l = c.call(
        "create_track",
        json!({ "name": "Lead", "instrument": lead["kind"], "preset": "Lucky Lead" }),
    );
    let lead_track = id(&l["track"], "lead track");
    let lead_device = id(&l["instrument"]["device"], "lead device");
    let clip = c.call(
        "add_clip",
        json!({
            "track": lead_track, "start": "1.1", "length": "16 bars", "name": "Hook",
            "notes": "r:2 E5:1/8 C5 A4:1 r:4 G4:1/8 A4 C5:1 B4:1/8 G4 r:4 E5:1/8 D5 C5:1 A4:2",
        }),
    );
    let lead_clip = id(&clip["clip"], "lead clip");
    assert_eq!(num(&clip["length"], "lead clip length"), BARS * 4.0);
    c.call(
        "add_notes",
        json!({ "clip": lead_clip, "at": "9.1", "notes": "A4:1/8*4 C5:1/8*4 E5:1 D5:1 C5:2 r:8 G5:1/8 E5 D5:1 C5:4", "grow": false }),
    );
    let notes = c.call("get_notes", json!({ "clip": lead_clip }));
    assert!(
        notes["text"].as_str().is_some_and(|t| t.contains("G5")),
        "{notes}"
    );

    // Shape the lead by parameter name, as list_devices names them.
    let drive = param_name(lead, "drive");
    c.call(
        "set_params",
        json!({ "device": lead_device, "params": { drive: "20%" } }),
    );

    // Mix, then effects: a synced delay on the lead and a limiter on the master.
    c.call(
        "mix",
        json!({ "tracks": [
            { "track": "Drums", "volume_db": -6.0 },
            { "track": "Bass", "volume_db": -9.0 },
            { "track": "Chords", "volume_db": -14.0, "pan": -0.2 },
            { "track": "Lead", "volume_db": -11.0, "pan": 0.15 },
        ], "master_volume_db": -3.0 }),
    );
    let fb = param_name(delay, "feedback");
    let mix_name = param_name(delay, "mix");
    c.call(
        "add_effect",
        json!({ "track": "Lead", "effect": "delay", "params": { "Division": "1/8.", fb: 0.35, mix_name: "25%" } }),
    );
    let lim = c.call(
        "add_effect",
        json!({ "track": "master", "effect": "fx.limiter", "params": { "Ceiling": "-1dB" } }),
    );
    let limiter = id(&lim["device"], "limiter device");

    // The arrangement: four tracks, each covering the 16 bars.
    let tracks = c.call("list_tracks", json!({}));
    let tracks = tracks["tracks"].as_array().unwrap().clone();
    assert_eq!(tracks.len(), 4);
    let project = c.call("get_project", json!({}));
    let clips = project["clips"]
        .as_array()
        .unwrap_or_else(|| panic!("get_project has no clips list: {}", short(&project)));
    for t in &tracks {
        let end = clips
            .iter()
            .filter(|c| c["track"] == t["id"])
            .map(|c| num(&c["start"], "clip start") + num(&c["length"], "clip length"))
            .fold(0.0, f64::max);
        assert_eq!(end, BARS * 4.0, "{} ends at beat {end}", t["name"]);
    }
    assert_eq!(project["tempo_bpm"], BPM);

    // Listen: the whole song.
    let song_seconds = BARS * 4.0 * 60.0 / BPM;
    let r = c.call("render_and_analyze", json!({ "envelope": "bar" }));
    let seconds = num(&r["seconds"], "seconds");
    let peak = num(&r["peak_db"], "peak_db");
    let rms = num(&r["rms_db"], "rms_db");
    let lufs = num(&r["loudness_lufs"], "loudness_lufs");
    eprintln!(
        "render: {seconds:.1} s, peak {peak:.1} dBFS, rms {rms:.1} dB, {lufs:.1} LUFS, clipped {}",
        r["clipped_samples"]
    );
    assert!(seconds >= song_seconds, "{seconds} s < {song_seconds} s");
    assert!(peak < 0.0, "peak {peak} dBFS");
    assert_eq!(r["clipped_samples"], 0);
    assert!(lufs > -40.0, "loudness {lufs} LUFS");
    assert!(rms > -40.0, "rms {rms} dB");
    // Every bar of the song makes sound (the envelope also covers the tail).
    let env = r["rms_envelope_db"].as_array().unwrap();
    assert!(env.len() >= BARS as usize, "{} envelope bars", env.len());
    for (i, e) in env.iter().take(BARS as usize).enumerate() {
        assert!(num(e, "envelope") > -50.0, "bar {} is silent: {e}", i + 1);
    }

    // Per track: each one is audible on its own.
    let m = c.call("analyze_mix", json!({}));
    assert_eq!(num(&m["master"]["clipped_samples"], "clipped"), 0.0);
    let per = m["tracks"].as_array().unwrap();
    assert_eq!(per.len(), 4);
    for t in per {
        let (p, r) = (num(&t["peak_db"], "peak"), num(&t["rms_db"], "rms"));
        eprintln!(
            "  {:<7} peak {p:>6.1} dB  rms {r:>6.1} dB  {}",
            t["name"].as_str().unwrap(),
            t["dominant"]
        );
        assert!(r > -45.0 && p > -30.0, "{} is too quiet: {t}", t["name"]);
        assert!(p < 0.0, "{} peaks at {p}", t["name"]);
    }
    let low = |n: &str| {
        let t = per.iter().find(|t| t["name"] == n).unwrap();
        t["dominant"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b == "sub" || b == "bass")
    };
    assert!(low("Bass"), "the bass sits low");
    // No markers: 8-bar sections (the render tail may add a short third one).
    let sections = m["sections"].as_array().unwrap();
    assert_eq!(sections[0]["name"], "bars 1-8");
    assert_eq!(sections[1]["name"], "bars 9-16");
    for s in &sections[..2] {
        assert!(num(&s["loudness_lufs"], "section loudness") > -40.0, "{s}");
    }

    // Undo the last edit (the master limiter), and only that.
    let before = c.call("get_mix", json!({}));
    assert_eq!(before["master"]["effects"][0]["id"], limiter);
    let u = c.call("undo", json!({}));
    assert_eq!(u["undone"], true);
    let after = c.call("get_mix", json!({}));
    assert!(after["master"]["effects"].as_array().unwrap().is_empty());
    assert_eq!(after["tracks"][3]["effects"][0]["kind"], "fx.delay");
    assert_eq!(after["master"]["volume_db"], -3.0);
    let r = c.call("redo", json!({}));
    assert_eq!(r["redone"], true);
    let again = c.call("get_mix", json!({}));
    assert_eq!(again["master"]["effects"][0]["kind"], "fx.limiter");

    // The agent's actions are in the log under its client name.
    let actions = c.call("read_actions", json!({ "limit": 5, "actor": "agent" }));
    let actions = actions["actions"].as_array().unwrap();
    assert!(!actions.is_empty());
    assert!(actions.iter().all(|a| a["actor"]["name"] == "e2e-agent"));
}

/// The flow the make_a_track prompt suggests: set the song, write 4-bar loops, then lay them out
/// as sections with arrange, and check every section sounds and the structure reads back.
#[test]
fn an_agent_arranges_loops_into_a_song() {
    let mut c = Client::new("arrange");
    c.request(
        "initialize",
        json!({ "clientInfo": { "name": "e2e-arranger" } }),
    );
    c.notify("notifications/initialized");

    let song = c.call("set_song", json!({ "name": "Loop Song", "tempo": 122 }));
    assert_eq!(num(&song["tempo"], "tempo"), 122.0);

    c.call(
        "write_drums",
        json!({ "genre": "house", "bars": 4, "track": "Drums", "instrument": "synth.drums" }),
    );
    let prog = json!({ "key": "A minor", "progression": "i VI III VII", "start": 0 });
    let mut bass = prog.clone();
    bass["track"] = json!("Bass");
    bass["instrument"] = json!("synth.mono");
    bass["style"] = json!("octave");
    c.call("write_bassline", bass);
    let mut chords = prog.clone();
    chords["track"] = json!("Chords");
    chords["instrument"] = json!("synth.poly");
    c.call("write_chords", chords);
    // Three loops at unity sum past full scale; level them as an agent would.
    c.call(
        "mix",
        json!({ "tracks": [
            { "track": "Drums", "volume_db": -6.0 },
            { "track": "Bass", "volume_db": -9.0 },
            { "track": "Chords", "volume_db": -12.0 },
        ] }),
    );

    let a = c.call(
        "arrange",
        json!({ "sections": [
            { "name": "Intro", "bars": 4, "tracks": ["Chords"] },
            { "name": "Groove", "bars": 8, "tracks": "all" },
            { "name": "Outro", "bars": 4, "tracks": ["Drums", { "track": "Chords", "velocity": 0.6 }] }
        ] }),
    );
    assert_eq!(a["song_bars"], "16", "{a}");
    assert_eq!(a["source"]["bars"], "4");
    assert_eq!(a["sections"][2]["start"], "13.1");

    // The summary shows the structure: the bass only plays the middle 8 bars.
    let d = c.call("describe_project", json!({}));
    let text = d["text"].as_str().unwrap();
    assert!(
        text.contains("Sections: Intro @ bar 1, Groove @ bar 5, Outro @ bar 13"),
        "{text}"
    );
    assert!(text.contains("bars: ....|####|####|...."), "{text}");

    // Every section sounds, and the sections follow the markers.
    let m = c.call("analyze_mix", json!({}));
    assert_eq!(num(&m["master"]["clipped_samples"], "clipped"), 0.0);
    let sections = m["sections"].as_array().unwrap();
    let names: Vec<&str> = sections
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    assert_eq!(&names[..3], ["Intro", "Groove", "Outro"], "{m}");
    for s in &sections[..3] {
        assert!(num(&s["loudness_lufs"], "section loudness") > -45.0, "{s}");
    }

    // One undo takes the whole arrangement back to the loops.
    c.call("undo", json!({}));
    let d = c.call("describe_project", json!({}));
    assert!(!d["text"].as_str().unwrap().contains("Sections:"));
}
