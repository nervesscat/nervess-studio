//! Arranging a song over MCP against a running studio: sections laid out with markers, a pattern
//! repeated as linked clips and edited once, a section duplicated (its linked copies stay
//! linked), a meter change written to the MIDI export, a track kept as a track template and
//! added back, and undo through all of it.

mod common;

use common::{Mcp, Server};
use serde_json::{json, Value};

fn clips_named<'a>(p: &'a Value, name: &str) -> Vec<&'a Value> {
    p["clips"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["name"] == name)
        .collect()
}

fn pitches(c: &Value) -> Vec<u64> {
    c["content"]["notes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["pitch"].as_u64().unwrap())
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_agent_arranges_a_song_with_linked_patterns_sections_meter_and_track_templates() {
    let s = Server::start("mcp-arrange").await;
    let (mut mcp, _) = Mcp::connect(&s, "e2e-arranger").await;

    // A one-bar bass pattern, repeated as linked copies over four bars.
    mcp.ok(
        "create_track",
        json!({ "name": "Bass", "instrument": "synth.basic", "notes": "C2:2 G2:2", "clip_name": "Riff" }),
    )
    .await;
    let riff = clips_named(&s.project().await, "Riff")[0]["id"]
        .as_u64()
        .unwrap();
    let v = mcp
        .ok("duplicate_linked", json!({ "clip": riff, "times": 3 }))
        .await;
    assert_eq!(v["end"], "5.1", "{v}");
    mcp.ok(
        "set_sections",
        json!({ "sections": [{ "name": "Verse", "bar": 1 }, { "name": "Chorus", "bar": 3 }] }),
    )
    .await;

    // One edit through the last copy moves the whole pattern.
    let p = s.project().await;
    let copies = clips_named(&p, "Riff");
    assert_eq!(copies.len(), 4);
    let link = &copies[0]["link"];
    assert!(
        link.is_u64() && copies.iter().all(|c| &c["link"] == link),
        "all linked"
    );
    let last = copies
        .iter()
        .max_by(|a, b| {
            a["start"]
                .as_f64()
                .partial_cmp(&b["start"].as_f64())
                .unwrap()
        })
        .unwrap();
    mcp.ok(
        "transform_notes",
        json!({ "clip": last["id"], "transpose": 5 }),
    )
    .await;
    let p = s.project().await;
    assert!(
        clips_named(&p, "Riff")
            .iter()
            .all(|c| pitches(c) == [41, 48]),
        "every copy moved"
    );

    // Repeating the chorus repeats its patterns, still linked.
    mcp.ok("duplicate_section", json!({ "section": "Chorus" }))
        .await;
    let p = s.project().await;
    let all = clips_named(&p, "Riff");
    assert_eq!(all.len(), 6);
    assert!(all.iter().all(|c| &c["link"] == link));
    let names: Vec<&str> = p["markers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Verse", "Chorus", "Chorus"]);

    // A 7/8 bar from bar 4 lands in the MIDI file's conductor track.
    mcp.ok(
        "set_meter_map",
        json!({ "changes": [{ "bar": 4, "time_signature": [7, 8] }] }),
    )
    .await;
    let out = mcp
        .ok("export_midi", json!({ "path": "arranged.mid" }))
        .await;
    let bytes = std::fs::read(out["path"].as_str().unwrap()).unwrap();
    // FF 58 04 nn dd: a time signature meta event; 7/8 is numerator 7, denominator 2^3.
    assert!(
        bytes.windows(5).any(|w| w == [0xFF, 0x58, 0x04, 7, 3]),
        "7/8 in the file"
    );

    // Keep the bass as a track template and add it back as a second track.
    mcp.ok(
        "save_track_preset",
        json!({ "track": "Bass", "name": "Riff Bass", "keep_clips": true }),
    )
    .await;
    let v = mcp
        .ok(
            "add_track_from_preset",
            json!({ "preset": "Riff Bass", "at": "9.1" }),
        )
        .await;
    let added = v["track"].as_u64().unwrap();
    let p = s.project().await;
    let theirs: Vec<&Value> = p["clips"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["track"] == added)
        .collect();
    assert_eq!(theirs.len(), 6, "the template's clips came along");
    assert!(
        theirs
            .iter()
            .all(|c| c.get("link").is_none_or(Value::is_null)),
        "a template's clips are its own"
    );

    // Undo walks back the added track, the meter change and the duplicated chorus.
    for _ in 0..3 {
        mcp.ok("undo", json!({})).await;
    }
    let p = s.project().await;
    assert_eq!(p["tracks"].as_array().unwrap().len(), 1);
    assert_eq!(clips_named(&p, "Riff").len(), 4);
    assert!(p
        .get("meter_changes")
        .is_none_or(|m| m.as_array().is_none_or(|a| a.is_empty())));
    s.stop().await;
}
