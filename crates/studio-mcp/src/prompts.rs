//! MCP prompts: ready-made instructions for whole jobs ("make a track", "mix check"), listed by
//! `prompts/list` and filled in by `prompts/get`. Add one by listing it in [`all`].

use crate::theory::rhythm::DRUMS;
use serde_json::Value;

pub struct PromptArg {
    pub name: &'static str,
    pub description: &'static str,
    pub required: bool,
}

pub struct Prompt {
    pub name: &'static str,
    pub description: &'static str,
    pub arguments: &'static [PromptArg],
    /// The prompt text for these arguments (an object of strings).
    pub render: fn(&Value) -> Result<String, String>,
}

pub fn all() -> Vec<Prompt> {
    vec![
        Prompt {
            name: "make_a_track",
            description: "Produce a complete track from an empty or existing project: tempo, drums, bass, chords, lead, arrangement, mix, then check the render.",
            arguments: &[
                PromptArg { name: "genre", description: "e.g. house, techno, synthwave, lofi, dnb, hiphop, trap", required: true },
                PromptArg { name: "mood", description: "e.g. dark, euphoric, melancholic, playful", required: false },
                PromptArg { name: "key", description: "e.g. \"A minor\", \"F# dorian\"; chosen to suit the genre and mood if absent", required: false },
                PromptArg { name: "bars", description: "Length in bars, default 16", required: false },
                PromptArg { name: "tempo", description: "BPM; the genre's usual tempo if absent", required: false },
            ],
            render: make_a_track,
        },
        Prompt {
            name: "mix_check",
            description: "Listen-without-ears review of the current mix: levels, clipping, loudness, frequency balance, masking, stereo; then fix what is clearly wrong and report.",
            arguments: &[
                PromptArg { name: "target_lufs", description: "Integrated loudness to aim for, default -14 (streaming)", required: false },
                PromptArg { name: "fix", description: "\"yes\" (default) to apply fixes, \"no\" to only report", required: false },
            ],
            render: mix_check,
        },
        Prompt {
            name: "continue_track",
            description: "Extend the current project in the style the human has set up: read it and their recent actions, then add the next section.",
            arguments: &[
                PromptArg { name: "section", description: "What to add: e.g. \"breakdown\", \"drop\", \"outro\", \"8 more bars\"", required: false },
            ],
            render: continue_track,
        },
    ]
}

fn arg<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn make_a_track(args: &Value) -> Result<String, String> {
    let genre = arg(args, "genre").ok_or("make_a_track needs a `genre`")?;
    let bars: u32 = match arg(args, "bars") {
        None => 16,
        Some(b) => b
            .parse()
            .ok()
            .filter(|b| (1..=512).contains(b))
            .ok_or_else(|| format!("`bars` is a whole number of bars (1..512), got {b:?}"))?,
    };
    let pattern = DRUMS.iter().find(|d| {
        d.genre.eq_ignore_ascii_case(genre)
            || d.aliases.iter().any(|a| a.eq_ignore_ascii_case(genre))
    });
    let tempo = match (arg(args, "tempo"), pattern) {
        (Some(t), _) => format!("{t} BPM"),
        (None, Some(p)) => format!("{} BPM (usual for {})", p.bpm, p.genre),
        (None, None) => "a tempo that suits the genre".to_string(),
    };
    let drums = match pattern {
        Some(p) => format!("write_drums with genre \"{}\"", p.genre),
        None => format!(
            "write_drums with the closest genre ({}), or a grid of your own with add_notes",
            DRUMS.iter().map(|d| d.genre).collect::<Vec<_>>().join(", ")
        ),
    };
    let mood = arg(args, "mood").map_or(String::new(), |m| format!(", {m}"));
    let key = arg(args, "key").map_or_else(
        || "a key that suits the genre and mood (state which and why)".to_string(),
        |k| k.to_string(),
    );
    Ok(format!(
        "Make a complete {genre}{mood} track of {bars} bars in nervess-studio, using only its MCP tools.

1. Orient: describe_project (and read_actions or taste_profile if the human has worked here, so the result fits their taste). Set the name and the tempo ({tempo}) with set_song.
2. Pick sounds: find_devices / list_presets for drums, bass, chords and lead instruments; prefer presets that suit {genre}{mood}.
3. Write the parts, each with create_track (instrument + preset) then a writer, in {key}:
   - Drums: {drums}, a 4-bar loop with a fill on its last bar.
   - Chords: progression_info to choose a progression, then write_chords with a rhythm that suits the genre.
   - Bass: write_bassline over the same progression, a style that locks with the kick.
   - Lead / hook: write_arpeggio, or a melody with add_notes in compact note text, kept in key (fit_to_scale if unsure).
   Write each part as a loop of 1 to 4 bars first, then lay out the {bars} bars with arrange: sections such as intro, build, main, ending, where not every part plays every section. humanize what should not sound robotic.
4. Mix: set volumes and pans with mix (drums and bass centred, chords and lead spread), an effect or two where they help (reverb or delay on the lead, a limiter on the master).
5. Check without ears: render_and_analyze (peak below -1 dBFS, no clipped samples, loudness about -14 LUFS), analyze_mix (every track audible, no band dominating), describe_project (the arrangement reads as intended). Fix and re-check until it is right.
6. Report the key, tempo, progression, sounds, structure by bar, and the final loudness and peak. Everything you did is undoable."
    ))
}

fn mix_check(args: &Value) -> Result<String, String> {
    let target = match arg(args, "target_lufs") {
        None => -14.0,
        Some(t) => t
            .parse::<f64>()
            .ok()
            .filter(|t| (-40.0..=0.0).contains(t))
            .ok_or_else(|| format!("`target_lufs` is a number from -40 to 0, got {t:?}"))?,
    };
    let fix = match arg(args, "fix").unwrap_or("yes") {
        "yes" | "true" => true,
        "no" | "false" => false,
        f => return Err(format!("`fix` is \"yes\" or \"no\", got {f:?}")),
    };
    let act = if fix {
        "Fix what is clearly wrong with small, separate, undoable steps (mix, set_params, add_effect), re-measuring after each, and leave matters of taste alone unless the human's actions (read_actions, taste_profile) show a preference."
    } else {
        "Do not change anything: report only."
    };
    Ok(format!(
        "Check the mix of the current project in nervess-studio. You cannot hear, so measure:

1. describe_project for what plays where, and analyze_mix for the integrated loudness, true peak, frequency bands and each track's level per section.
2. render_and_analyze: any clipped samples or a peak above -1 dBFS is a problem; the target loudness is {target} LUFS integrated.
3. spectrum on tracks that share a range (bass and kick below 150 Hz; chords, lead and vocals 300 Hz to 5 kHz) to find masking; a track far below the others is lost, one far above dominates.
4. Look at stereo: correlation near 1 is mono-ish, below 0 is phasey; low end should be centred.
5. {act}
6. Report per issue: what you measured, what it means, and what you changed (with before and after numbers) or recommend."
    ))
}

fn continue_track(args: &Value) -> Result<String, String> {
    let section = arg(args, "section").unwrap_or("the next section");
    Ok(format!(
        "Continue the current project in nervess-studio with {section}.

1. describe_project with detail \"full\" to read the parts, key, progression and arrangement; read_actions and taste_profile to see what the human chose, kept and undid.
2. Write {section} after the last bar (or where the human's markers say), reusing the project's sounds, key and progression; vary it the way the genre does (drop elements for a breakdown, add energy for a drop). duplicate_clip and transform_notes are cheaper than rewriting.
3. Keep the mix consistent: render_and_analyze and analyze_mix on the new bars versus the existing ones (from_beats, seconds); fix level jumps.
4. Say what you added, bar by bar."
    ))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    #[test]
    fn prompts_list_and_render() {
        let mut s = Studio::new();
        let list = s.rpc("prompts/list", json!({}));
        let names: Vec<&str> = list["result"]["prompts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["name"].as_str().unwrap())
            .collect();
        assert!(names.contains(&"make_a_track") && names.contains(&"mix_check"));

        let r = s.rpc(
            "prompts/get",
            json!({ "name": "make_a_track", "arguments": { "genre": "house", "bars": "16" } }),
        );
        let text = r["result"]["messages"][0]["content"]["text"]
            .as_str()
            .unwrap();
        assert!(
            text.contains("16 bars") && text.contains("genre \"house\""),
            "{text}"
        );
        // Every tool the prompt names exists.
        let tools = s.rpc("tools/list", json!({}));
        let tools: Vec<String> = tools["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_string())
            .collect();
        for word in [
            "describe_project",
            "write_drums",
            "write_chords",
            "write_bassline",
            "analyze_mix",
            "render_and_analyze",
            "find_devices",
            "mix",
        ] {
            assert!(tools.iter().any(|t| t == word), "{word} is not a tool");
        }

        let missing = s.rpc(
            "prompts/get",
            json!({ "name": "make_a_track", "arguments": {} }),
        );
        assert!(missing["error"].is_object());
        let bad = s.rpc(
            "prompts/get",
            json!({ "name": "mix_check", "arguments": { "target_lufs": "loud" } }),
        );
        assert!(bad["error"].is_object());
        let ok = s.rpc(
            "prompts/get",
            json!({ "name": "mix_check", "arguments": { "fix": "no" } }),
        );
        assert!(ok["result"]["messages"][0]["content"]["text"]
            .as_str()
            .unwrap()
            .contains("report only"));
    }
}
