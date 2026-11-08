//! Agent sessions as regression tests: each `tests/sessions/<genre>.jsonl` is the transcript of
//! an agent making a whole song through MCP tools only (sections, drums, bass, chords, lead,
//! fx, mix, master, export), measured with the analysis tools. A session replays here through
//! `studio_mcp::handle`, the way a client sends it, and must:
//!
//! - succeed call by call (or fail where a line says `"error"`, with that text),
//! - meet each `{"expect": {...}}` line about the reply before it (a path such as
//!   `master.loudness_lufs` or `sections.length`, equal to a value or within `[low, high]`),
//! - end in the same project as last time: a readable summary of it is kept next to the
//!   session as `<genre>.summary`, and the test fails when it changes (rerun with
//!   `NERVESS_BLESS=1` to accept a change you meant),
//! - rebuild to that same project from the action log alone (`studio_log::Replay`).
//!
//! A line starting with `#` is a comment.

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use studio_core::{Actor, ClipContent, Project, Session};
use studio_mcp::{handle, Ctx};

fn sessions_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/sessions")
}

/// The value at a dotted path: object keys, list indices, and `length` of a list.
fn at<'a>(v: &'a Value, path: &str) -> Option<Value> {
    let mut cur: &'a Value = v;
    let parts: Vec<&str> = path.split('.').collect();
    for (i, k) in parts.iter().enumerate() {
        if *k == "length" && i == parts.len() - 1 {
            return cur.as_array().map(|a| json!(a.len()));
        }
        cur = match cur {
            Value::Array(a) => a.get(k.parse::<usize>().ok()?)?,
            Value::Object(o) => o.get(*k)?,
            _ => return None,
        };
    }
    Some(cur.clone())
}

fn check(expect: &Value, reply: &Value, line: usize) -> Result<(), String> {
    for (path, want) in expect.as_object().ok_or("expect is an object")? {
        let got = at(reply, path).ok_or_else(|| format!("line {line}: no {path} in the reply"))?;
        let ok = match want.as_array() {
            Some(r) if r.len() == 2 && r[0].is_number() && r[1].is_number() => got
                .as_f64()
                .is_some_and(|g| g >= r[0].as_f64().unwrap() && g <= r[1].as_f64().unwrap()),
            _ => match (want.as_f64(), got.as_f64()) {
                (Some(w), Some(g)) => (w - g).abs() < 1e-9,
                _ => &got == want,
            },
        };
        if !ok {
            return Err(format!("line {line}: {path} is {got}, expected {want}"));
        }
    }
    Ok(())
}

/// What a song is, in a form a reviewer can read in a diff: tempo, sections, and per track
/// its kind, devices, fader, clips, notes and a checksum of the notes. With `measured`, also
/// what tools set from what they heard (pans from place_in_stereo): those move whenever a
/// device's sound does, so the kept summary leaves them out and only the log replay, in the
/// same build, compares them.
fn summary(p: &Project, measured: bool) -> String {
    let mut out = format!(
        "{} | {} BPM | {}/{}\n",
        p.name, p.tempo_bpm, p.time_signature.0, p.time_signature.1
    );
    let markers: Vec<String> = p
        .markers
        .iter()
        .map(|m| format!("{}@{}", m.name, m.beat))
        .collect();
    out.push_str(&format!("sections: {}\n", markers.join(" ")));
    out.push_str(&format!(
        "master: {} @ {} dB\n",
        p.master
            .effects
            .iter()
            .map(|d| d.kind.as_str())
            .collect::<Vec<_>>()
            .join(" > "),
        p.master.volume_db
    ));
    for t in &p.tracks {
        let clips: Vec<_> = p.clips.iter().filter(|c| c.track == t.id).collect();
        let (mut notes, mut sum) = (0usize, 0u64);
        for c in &clips {
            if let ClipContent::Midi { notes: ns } = &c.content {
                notes += ns.len();
                for n in ns {
                    sum = sum.wrapping_mul(31).wrapping_add(
                        n.pitch as u64
                            ^ ((c.start + n.start) * 960.0).round() as u64
                            ^ ((n.velocity * 127.0).round() as u64) << 20,
                    );
                }
            }
        }
        out.push_str(&format!(
            "{:?} {:?} inst={} fx=[{}] vol={}{} sends={} clips={} notes={} sum={:x}\n",
            t.name,
            t.kind,
            t.instrument.as_ref().map_or("-", |d| d.kind.as_str()),
            t.bus
                .effects
                .iter()
                .map(|d| d.kind.as_str())
                .collect::<Vec<_>>()
                .join(","),
            t.bus.volume_db,
            if measured {
                format!(" pan={}", t.bus.pan)
            } else {
                String::new()
            },
            t.sends.len(),
            clips.len(),
            notes,
            sum
        ));
    }
    out
}

fn run(name: &str) {
    let path = sessions_dir().join(format!("{name}.jsonl"));
    let text = std::fs::read_to_string(&path).unwrap();
    let data_dir =
        std::env::temp_dir().join(format!("studio-session-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data_dir);
    let log_path = data_dir.join("actions.jsonl");
    let log = studio_log::ActionLog::open(&log_path).expect("action log");
    let mut session = Session::new(Project::default()).with_sink(Box::new(log));
    let mut actor = Actor::agent("session-test");
    let mut last = Value::Null;
    let mut id = 1u64;
    let send = |session: &mut Session, actor: &mut Actor, msg: Value| {
        let mut ctx = Ctx::new(session, actor.clone(), data_dir.clone());
        let r = handle(&mut ctx, &msg);
        *actor = ctx.actor;
        r
    };
    send(
        &mut session,
        &mut actor,
        json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize",
            "params": { "protocolVersion": "2025-06-18", "capabilities": {},
                "clientInfo": { "name": "session-test", "version": "1" } } }),
    );
    let mut transcript = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let n = i + 1;
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let step: Value = serde_json::from_str(line).unwrap_or_else(|e| panic!("{name}:{n}: {e}"));
        if let Some(e) = step.get("expect") {
            if let Err(msg) = check(e, &last, n) {
                panic!("{name}: {msg}\n{}", transcript.join("\n"));
            }
            continue;
        }
        let tool = step["name"]
            .as_str()
            .unwrap_or_else(|| panic!("{name}:{n}: no name"));
        let reply = send(
            &mut session,
            &mut actor,
            json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call",
                "params": { "name": tool, "arguments": step.get("arguments").cloned().unwrap_or(json!({})) } }),
        )
        .expect("a reply");
        id += 1;
        let r = &reply["result"];
        let failed = r["isError"] == json!(true) || reply.get("error").is_some();
        let said = r["content"][0]["text"].as_str().unwrap_or("").to_string();
        transcript.push(format!(
            "{n} {tool} -> {}",
            said.chars().take(200).collect::<String>()
        ));
        match step.get("error").and_then(Value::as_str) {
            Some(want) => assert!(
                failed && said.contains(want),
                "{name}:{n}: {tool} should fail with {want:?}, got {said}"
            ),
            None => assert!(
                !failed,
                "{name}:{n}: {tool} failed: {said}\n{}",
                transcript.join("\n")
            ),
        }
        last = r["structuredContent"].clone();
    }

    let got = summary(session.project(), false);
    // The action log alone rebuilds the same song.
    let mut replay = studio_log::replay::Replay::new();
    for e in studio_log::read_all(&log_path).unwrap() {
        replay.feed(&e);
    }
    assert_eq!(replay.drift(), 0, "{name}: the log replays without drift");
    assert_eq!(
        summary(replay.project(), true),
        summary(session.project(), true),
        "{name}: the action log rebuilds the same project"
    );
    let _ = std::fs::remove_dir_all(&data_dir);

    let keep = sessions_dir().join(format!("{name}.summary"));
    let bless = std::env::var_os("NERVESS_BLESS").is_some();
    match std::fs::read_to_string(&keep) {
        Ok(want) if !bless => assert_eq!(
            want, got,
            "{name}: the session now makes a different song; if that is intended, rerun with NERVESS_BLESS=1"
        ),
        _ => std::fs::write(&keep, &got).unwrap(),
    }
}

macro_rules! sessions {
    ($($genre:ident),*) => {
        $(
            #[test]
            fn $genre() {
                run(stringify!($genre));
            }
        )*

        #[test]
        fn every_session_file_has_a_test() {
            let listed = [$(stringify!($genre)),*];
            for e in std::fs::read_dir(sessions_dir()).unwrap() {
                let p = e.unwrap().path();
                if p.extension().is_some_and(|x| x == "jsonl") {
                    let stem = p.file_stem().unwrap().to_string_lossy().to_string();
                    assert!(listed.contains(&stem.as_str()), "add {stem} to sessions! in genre_sessions.rs");
                }
            }
        }
    };
}

sessions!(house, hiphop, dnb, synthwave, rock, lofi, techno, trap, funk);
