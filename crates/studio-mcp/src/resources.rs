//! MCP resources: read-only views an agent can pull into its context (`resources/list`,
//! `resources/read`). Add one by listing it in [`all`].

use crate::theory::{chord, lines, progression, rhythm, scale};
use crate::Ctx;
use serde_json::json;

pub struct Resource {
    pub uri: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub mime_type: &'static str,
    pub read: fn(&mut Ctx) -> Result<String, String>,
}

pub fn all() -> Vec<Resource> {
    vec![
        Resource {
            uri: "studio://project",
            name: "project",
            description: "The whole project as JSON (same as get_project).",
            mime_type: "application/json",
            read: |ctx| {
                let mut v =
                    serde_json::to_value(ctx.session.project()).map_err(|e| e.to_string())?;
                v["revision"] = json!(ctx.session.revision());
                serde_json::to_string_pretty(&v).map_err(|e| e.to_string())
            },
        },
        Resource {
            uri: "studio://devices",
            name: "devices",
            description:
                "Every instrument and effect with its parameters, as JSON (same as list_devices).",
            mime_type: "application/json",
            read: |_| {
                // The same object list_devices answers: `devices`.
                serde_json::to_string_pretty(&json!({ "devices": studio_engine::device_infos() }))
                    .map_err(|e| e.to_string())
            },
        },
        Resource {
            uri: "studio://project/summary",
            name: "project summary",
            description: "The project as readable markdown: tracks, sounds, mix, which bars play, chords per bar (same as describe_project).",
            mime_type: "text/markdown",
            read: |ctx| Ok(crate::tools::describe::describe(ctx.session.project(), false, None)),
        },
        Resource {
            uri: "studio://taste",
            name: "taste profile",
            description: "What the human's action log says they like, as markdown: tempos, keys, devices, presets, parameter ranges, what they keep and undo (same as taste_profile).",
            mime_type: "text/markdown",
            read: |ctx| {
                let c = studio_log::corrections::Corrections::load(&crate::tools::taste::log_path(ctx));
                Ok(studio_log::taste_md::to_markdown_corrected(&crate::tools::taste::profile(ctx), &c))
            },
        },
        Resource {
            uri: "studio://taste/brief",
            name: "taste brief",
            description: "The human's taste in a few lines, one keyed fact each with its evidence count and confidence, their pins and forgets applied (same as get_taste).",
            mime_type: "text/plain",
            read: |ctx| Ok(studio_log::brief::to_text(&crate::tools::taste_brief::current_brief(ctx))),
        },
        Resource {
            uri: "studio://taste/profile",
            name: "taste profile, as data",
            description: "The taste profile as JSON (same as taste_profile with format json): devices, settled parameters, presets, tempos, keys, note ranges, mix habits, agent edit acceptance.",
            mime_type: "application/json",
            read: |ctx| {
                serde_json::to_string_pretty(&crate::tools::taste::profile(ctx))
                    .map_err(|e| e.to_string())
            },
        },
        Resource {
            uri: "studio://actions/recent",
            name: "recent human actions",
            description: "The human's last 50 actions from the action log, oldest first, as JSON (same as read_actions with actor \"human\"): what they just did, so you can follow on from it.",
            mime_type: "application/json",
            read: |ctx| {
                let human: Vec<_> = crate::tools::taste::log_entries(ctx)
                    .into_iter()
                    .filter(|e| e.actor.kind == studio_core::ActorKind::Human)
                    .collect();
                let start = human.len().saturating_sub(RECENT_ACTIONS);
                // The same object read_actions answers: `actions`.
                serde_json::to_string_pretty(&json!({ "actions": &human[start..] }))
                    .map_err(|e| e.to_string())
            },
        },
        Resource {
            uri: "studio://inbox",
            name: "agent inbox",
            description: "The requests the human posted to agents that are still open, oldest first, as JSON (same as the inbox tool): do them, then mark each with inbox_done.",
            mime_type: "application/json",
            read: |ctx| {
                let open: Vec<_> = studio_log::inbox::read(&crate::tools::taste::log_path(ctx))
                    .into_iter()
                    .filter(|r| r.handled.is_none())
                    .collect();
                // The same object the inbox tool answers: `requests`.
                serde_json::to_string_pretty(&json!({ "requests": open })).map_err(|e| e.to_string())
            },
        },
        Resource {
            uri: "studio://guide/notation",
            name: "note text and step grids",
            description: "The compact note text (\"C4:1/8 E4 G4 | [C4 E4 G4]:2\") and step grid (\"x...x...\") syntax that add_notes, set_notes and the writers accept.",
            mime_type: "text/markdown",
            read: |_| Ok(NOTATION.to_string()),
        },
        Resource {
            uri: "studio://guide/theory",
            name: "theory reference",
            description: "Every scale, chord symbol, named progression, chord rhythm, bass style, arpeggio mode, drum genre, euclidean pattern, melody contour and groove the music tools know.",
            mime_type: "text/markdown",
            read: |_| Ok(theory_reference()),
        },
    ]
}

/// How many actions `studio://actions/recent` returns.
const RECENT_ACTIONS: usize = 50;

const NOTATION: &str = "# Note text

Tokens separated by spaces or commas; `|` reads as a bar line (ignored, for readability).

- `C4`, `F#3`, `Bb2`, a MIDI number `60`, or a drum name (`kick`, `snare`, `clap`, `hat`, `open_hat`, `tom`...): one note at the cursor; the cursor then advances by the length.
- `:len` sets the length (and the step): beats (`0.5`) or a note value (`1/8`, dotted `1/8.`, triplet `1/8t`). Lengths are sticky: later tokens reuse it. Starts at 1 beat.
- `@vel`: velocity 0..1 (`@0.6`) or MIDI 1..127 (`@100`); not sticky, default 0.8.
- `*n`: repeat the token n times (`C2:1/8*8`).
- `[C4 E4 G4]` or `C4+E4+G4`: a chord, all notes at the cursor.
- `r` or `_`: a rest. `-` or `~`: a tie, extends the previous note or chord.
- `beats=` prefix: place the token at that beat of the clip (`2.5=C4:0.5`) instead of the cursor.

Example, one bar of 4/4: `C4:1/8 E4 G4 C5 [C4 E4 G4]:1/2`.

# Step grids

One character per step (default a 16th): `x` hit, `X` accent, `o` ghost, `1`-`9` velocity in ninths, `.` rest, `-` or `_` tie (holds the previous hit). Spaces and `|` are ignored. Several drums at once: `{\"kick\": \"x...x...x...x...\", \"hat\": \"..x...x...x...x.\"}`.

# Positions and lengths

Positions are beats from the song start (0 = bar 1 beat 1) or `\"bar.beat\"` strings, 1-based (`\"5.1\"` is bar 5). Lengths are beats or `\"2 bars\"`.
";

fn theory_reference() -> String {
    let mut out = String::from("# Scales\n");
    for s in scale::SCALES {
        let alias = if s.aliases.is_empty() {
            String::new()
        } else {
            format!(" (also {})", s.aliases.join(", "))
        };
        out.push_str(&format!("- {}{alias}: {:?}\n", s.name, s.intervals));
    }
    out.push_str("\nKeys are a tonic and a scale: \"A minor\", \"F# dorian\", \"Bb\" (major).\n\n# Chord symbols\nRoot (C, F#, Bb) plus a suffix, optional `/bass`: ");
    let suffixes: Vec<String> = chord::QUALITIES
        .iter()
        .map(|(s, _)| {
            if s.is_empty() {
                "(major)".to_string()
            } else {
                s.to_string()
            }
        })
        .collect();
    out.push_str(&suffixes.join(" "));
    out.push_str("\n\n# Progressions\nRoman numerals in the key (I ii iii IV V vi vii°, lower case minor, b/# for borrowed roots, 7 maj7 suffixes), scale degrees, or chord symbols; `:len` after a chord sets its length (`I:2bars`). Named:\n");
    for (name, prog, about) in progression::NAMED {
        out.push_str(&format!("- {name}: {prog} ({about})\n"));
    }
    out.push_str("\n# Chord rhythms (write_chords `rhythm`)\n");
    for (name, about) in lines::CHORD_RHYTHMS {
        out.push_str(&format!("- {name}: {about}\n"));
    }
    out.push_str("\n# Bass styles (write_bassline `style`)\n");
    for (name, about) in lines::BASS_STYLES {
        out.push_str(&format!("- {name}: {about}\n"));
    }
    out.push_str(&format!(
        "\n# Arpeggio modes (write_arpeggio `mode`)\n{}\n\n# Drum genres (write_drums `genre`)\n",
        lines::ARP_MODES.join(", ")
    ));
    for d in rhythm::DRUMS {
        out.push_str(&format!(
            "- {} (~{} BPM, swing {}): {}\n",
            d.genre,
            d.bpm,
            d.swing,
            d.rows
                .iter()
                .map(|(n, _)| *n)
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    out.push_str("\n# Euclidean patterns (write_euclid `pattern`)\n");
    for (name, k, n, r, about) in studio_music::euclid::NAMED {
        let grid = studio_music::euclid::grid(&studio_music::euclid::pattern(*k, *n, *r));
        out.push_str(&format!("- {name}: E({k},{n}) {grid} ({about})\n"));
    }
    out.push_str(&format!(
        "\n# Melody contours (write_melody `contour`)\n{}\n\n# Grooves (apply_groove `groove`)\n{}\n",
        studio_music::melody::CONTOURS.join(", "),
        studio_music::groove::NAMED.join(", ")
    ));
    out
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    #[test]
    fn inbox_resource_lists_open_requests() {
        use studio_core::{Actor, Project, Session, Source};
        let mut s = Studio::new();
        let path = s.data_dir.join("actions.jsonl");
        let log = studio_log::ActionLog::open(&path).unwrap();
        s.session = Session::new(Project::default()).with_sink(Box::new(log));
        for text in ["make the bass darker", "add a breakdown"] {
            studio_log::inbox::post(
                &mut s.session,
                &path,
                &Actor::human(),
                Source::Ui,
                text,
                None,
            )
            .unwrap();
        }
        s.ok("inbox_done", json!({ "id": 1, "reply": "Darker." }));
        let read = s.rpc("resources/read", json!({ "uri": "studio://inbox" }));
        let text = read["result"]["contents"][0]["text"].as_str().unwrap();
        let open: serde_json::Value = serde_json::from_str(text).unwrap();
        assert_eq!(open["requests"].as_array().unwrap().len(), 1, "{text}");
        assert_eq!(open["requests"][0]["text"], "add a breakdown");
        let _ = std::fs::remove_dir_all(&s.data_dir);
    }

    #[test]
    fn every_resource_reads() {
        let mut s = Studio::new();
        let list = s.rpc("resources/list", json!({}));
        for r in list["result"]["resources"].as_array().unwrap() {
            let uri = r["uri"].as_str().unwrap();
            let read = s.rpc("resources/read", json!({ "uri": uri }));
            let text = read["result"]["contents"][0]["text"].as_str().unwrap_or("");
            assert!(!text.is_empty(), "{uri}: {read}");
        }
        let theory = s.rpc("resources/read", json!({ "uri": "studio://guide/theory" }));
        let text = theory["result"]["contents"][0]["text"].as_str().unwrap();
        assert!(text.contains("dorian") && text.contains("house"), "{text}");
        assert!(
            text.contains("tresillo: E(3,8) x..x..x.") && text.contains("mpc_66"),
            "{text}"
        );
    }

    #[test]
    fn the_taste_resources_read_the_log() {
        use studio_core::{Actor, Command, Project, Session, Source};
        let mut s = Studio::new();
        let log = studio_log::ActionLog::open(s.data_dir.join("actions.jsonl")).unwrap();
        s.session = Session::new(Project::default()).with_sink(Box::new(log));
        let h = Actor::human();
        let track = Command::AddTrack {
            name: "keys".into(),
            kind: studio_core::TrackKind::Instrument,
            color: None,
            index: None,
        };
        s.session.execute(&h, Source::Ui, track).unwrap();
        s.session
            .execute(&h, Source::Ui, Command::SetTempo { bpm: 87.0 })
            .unwrap();
        let read = |s: &mut Studio, uri: &str| {
            let r = s.rpc("resources/read", json!({ "uri": uri }));
            r["result"]["contents"][0]["text"]
                .as_str()
                .unwrap()
                .to_string()
        };
        let md = read(&mut s, "studio://taste");
        assert!(md.contains("87"), "{md}");
        let v: serde_json::Value =
            serde_json::from_str(&read(&mut s, "studio://taste/profile")).unwrap();
        assert_eq!(v["tempo"]["median"], 87.0, "{v}");
        let _ = std::fs::remove_dir_all(&s.data_dir);
    }
}
