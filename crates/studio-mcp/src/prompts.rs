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
            name: "mix_against_reference",
            description: "Bring the mix closer to a reference track: compare loudness, tonal balance, width and dynamics with compare_to_reference, fix the biggest differences in small undoable steps, tame resonances, and re-compare.",
            arguments: &[
                PromptArg { name: "path", description: "The reference WAV: absolute, under the data directory, or a name from list_references", required: true },
                PromptArg { name: "section", description: "Which part to compare, e.g. \"chorus\" (a marker) or \"bars 17-24\"; the whole song if absent", required: false },
            ],
            render: mix_against_reference,
        },
        Prompt {
            name: "continue_track",
            description: "Extend the current project in the style the human has set up: read it and their recent actions, then add the next section.",
            arguments: &[
                PromptArg { name: "section", description: "What to add: e.g. \"breakdown\", \"drop\", \"outro\", \"8 more bars\"", required: false },
            ],
            render: continue_track,
        },
        Prompt {
            name: "remix_this",
            description: "Remix the current project into another style: keep its hook and harmony, change tempo, groove, sounds and arrangement, on new tracks so the original stays intact.",
            arguments: &[
                PromptArg { name: "style", description: "Target genre or feel, e.g. house, dnb, lofi, \"half-time\", \"stripped back\"", required: true },
                PromptArg { name: "keep", description: "What must survive, e.g. \"the lead hook\", \"the chords\"; the hook and the progression if absent", required: false },
                PromptArg { name: "tempo", description: "BPM; the style's usual tempo if absent", required: false },
            ],
            render: remix_this,
        },
        Prompt {
            name: "sound_design",
            description: "Design one sound from a description (\"warm detuned pad\", \"808 that cuts through\"): pick an instrument and preset, shape its parameters and effects, and check it by rendering the track alone.",
            arguments: &[
                PromptArg { name: "sound", description: "The sound in words, e.g. \"glassy FM bell\", \"gritty reese bass\"", required: true },
                PromptArg { name: "track", description: "An existing track to shape (name or id); a new track if absent", required: false },
            ],
            render: sound_design,
        },
        Prompt {
            name: "tweak_sound",
            description: "Change how a track sounds in words (\"warmer and a bit wider\", \"drier\", \"punchier kick\"): audition the change with apply_adjective, apply it in one undo step, check it by measurement and go further with another device where the mapping runs out.",
            arguments: &[
                PromptArg { name: "track", description: "The track (name or id), or \"master\"", required: true },
                PromptArg { name: "change", description: "The change in words, e.g. \"warmer and a bit wider\", \"much more space\", \"cleaner\"", required: true },
            ],
            render: tweak_sound,
        },
        Prompt {
            name: "answer_inbox",
            description: "Work through the requests the human left in the agent inbox: do each one in undoable steps, check it, and reply with inbox_done.",
            arguments: &[
                PromptArg { name: "limit", description: "How many requests to handle at most, oldest first; all open ones if absent", required: false },
            ],
            render: answer_inbox,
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

1. Orient: describe_project, and get_taste if the human has worked here (a few lines: their tempo, key, sounds, mix and what they pinned, which holds over anything else), so the result fits their taste. Set the name and the tempo ({tempo}) with set_song.
2. Pick sounds: find_devices / list_presets for drums, bass, chords and lead instruments; prefer presets that suit {genre}{mood}.
3. Write the parts, each with create_track (instrument + preset, or apply_taste: true to start from the instrument, level and settings the human uses for that part) then a writer, in {key}:
   - Drums: {drums}, a 4-bar loop with a fill on its last bar.
   - Chords: progression_info to choose a progression, then write_chords with a rhythm that suits the genre.
   - Bass: write_bassline over the same progression, a style that locks with the kick.
   - Lead / hook: write_melody over the same progression (try a few seeds and contours; keep the best), write_arpeggio, or your own line with add_notes in compact note text, kept in key (fit_to_scale if unsure). Develop it with melodic_transform (sequence, vary, invert_diatonic) and thicken it with harmonize.
   - Percussion on top: write_euclid layers (tresillo, cinquillo, E(5,16)...) where the genre wants syncopation.
   Write each part as a loop of 1 to 4 bars first, then lay out the {bars} bars with arrange: sections such as intro, build, main, ending, where not every part plays every section. apply_groove (an mpc_ swing, or from_clip the drums) so the parts share a feel; humanize what should not sound robotic.
4. Mix: set volumes and pans with mix (drums and bass centred, chords and lead spread), an effect or two where they help (reverb or delay on the lead, a limiter on the master).
5. Check without ears: render_and_analyze (peak below -1 dBFS, no clipped samples, loudness about -14 LUFS), analyze_mix (every track audible, no band dominating), describe_project (the arrangement reads as intended). Fix and re-check until it is right.
6. Report the key, tempo, progression, sounds, structure by bar, and the final loudness and peak. Everything you did is undoable."
    ))
}

fn mix_against_reference(args: &Value) -> Result<String, String> {
    let path = arg(args, "path").ok_or("`path` (the reference WAV) is required")?;
    let section = match arg(args, "section") {
        Some(s) => format!(
            "Compare the same part of both: find where \"{s}\" is in the project (describe_project lists markers and bars) and pass its from_beats/seconds, and pick the matching stretch of the reference with ref_from_seconds/ref_seconds."
        ),
        None => "Compare the whole song unless a section clearly matters more (a chorus against the reference's chorus is a fairer test than a whole song with a quiet intro).".to_string(),
    };
    Ok(format!(
        "Mix the current nervess-studio project toward the reference {path:?}. You cannot hear, so measure:

1. compare_to_reference with path {path:?}. {section} Read `differences` and the ranked `suggestions`.
2. Loudness first: level-match before judging tone (louder always seems better). Follow the loudness suggestion with mix (master_volume_db) or the master limiter (set_params), then compare again.
3. Tone: work through the tonal suggestions biggest first. Prefer fixing the tracks the suggestion names (their faders, an EQ on them with add_effect/set_params) over a master EQ when one or two tracks carry the band; use at most a few dB per move.
4. find_resonances on the master and on the tracks named in tonal suggestions; tame_resonances on any harsh, boxy or muddy ring that stands out by more than about 5 dB.
5. Width and dynamics: act on those suggestions only when they are large (more than about 3 dB), and keep the low end centred.
6. compare_to_reference again after each step and keep a change only if its difference shrank; undo it otherwise.
7. Report what you changed, the differences before and after, and what is left that is a matter of taste (the human may want to keep it)."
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

fn remix_this(args: &Value) -> Result<String, String> {
    let style = arg(args, "style").ok_or("remix_this needs a `style`")?;
    let keep = arg(args, "keep").unwrap_or("the main hook and the chord progression");
    let pattern = DRUMS.iter().find(|d| {
        d.genre.eq_ignore_ascii_case(style)
            || d.aliases.iter().any(|a| a.eq_ignore_ascii_case(style))
    });
    let tempo = match (arg(args, "tempo"), pattern) {
        (Some(t), _) => format!("{t} BPM"),
        (None, Some(p)) => format!("{} BPM (usual for {})", p.bpm, p.genre),
        (None, None) => "a tempo that suits the style".to_string(),
    };
    let drums = match pattern {
        Some(p) => format!("write_drums with genre \"{}\"", p.genre),
        None => {
            "write_drums with the closest genre, or a grid of your own with add_notes".to_string()
        }
    };
    Ok(format!(
        "Remix the current project in nervess-studio as {style}, keeping {keep}.

1. Inspect: describe_project with detail \"full\" (parts, key, progression, arrangement) and get_notes on the parts that carry {keep}. taste_profile and read_actions for what the human likes.
2. Plan in a few lines: what survives ({keep}), what changes (tempo {tempo}, groove, sounds, structure), and the new structure by bar. Say it before editing.
3. Do not overwrite the original: mute its tracks with mix and build the remix on new tracks (create_track with names like \"Remix Drums\"), so the human can compare and undo. Set the tempo with execute (set_tempo) together with any marker changes in one call.
4. Rebuild: {drums}; carry {keep} over with get_notes then add_notes on the new tracks, transformed to the new groove (transform_notes, apply_groove, transpose_in_key, melodic_transform); name_chords tells you the original's harmony; new chords and bass only if the style needs them (write_chords, write_bassline over the same progression).
5. Check without ears: render_and_analyze and analyze_mix; snapshot_render before the mix pass and compare_renders after. Peak below -1 dBFS, no clipping, every new track audible.
6. Report what you kept, what you changed and why, the structure by bar, and how to go back (unmute the original tracks, or undo)."
    ))
}

fn sound_design(args: &Value) -> Result<String, String> {
    let sound = arg(args, "sound").ok_or("sound_design needs a `sound`")?;
    let target = match arg(args, "track") {
        Some(t) => format!("the track {t:?} (keep its notes; change its instrument only if it cannot get there)"),
        None => "a new track with a short test phrase that shows the sound off (a held chord for a pad, a riff for a bass or lead)".to_string(),
    };
    Ok(format!(
        "Design this sound in nervess-studio: {sound}. Work on {target}.

1. Choose the source: find_devices and list_presets with words from the description; taste_for_device on the candidates, since the human's usual parameter ranges are a better start than the defaults (add_effect with apply_taste: true starts an effect there). Pick the instrument whose architecture fits (FM for bells and metallic tones, analog subtractive for warm pads and basses, sampler or drum machine for acoustic hits) and the closest preset.
2. Read the device with get_device: every parameter with its range and unit. Shape the sound with set_params in a few grouped moves (oscillators, filter and envelope, modulation), not one parameter at a time; for words in the description (\"warm\", \"bright\", \"wide\", \"punchy\"), apply_adjective moves the device along its own musical mapping and can listen before and after.
3. Add effects only where the description asks for them (add_effect: chorus or unison for width, saturation for grit, reverb or delay for space), and keep the dry sound strong.
4. Check without ears: render_track on this track alone; spectrum for where its energy sits (a bass should be strong below 150 Hz, a bell bright above 2 kHz, a pad wide and soft in attack); snapshot_render before a change and compare_renders after it to see what each move did. Adjust until the numbers match the description.
5. Report the device, preset, the parameters you changed (from and to), the effects, and what the measurements say about the sound. If the human gives feedback, record it with log_feedback."
    ))
}

fn tweak_sound(args: &Value) -> Result<String, String> {
    let track = arg(args, "track").ok_or("tweak_sound needs a `track`")?;
    let change = arg(args, "change").ok_or("tweak_sound needs a `change`")?;
    Ok(format!(
        "Make the track {track:?} sound {change} in nervess-studio.

1. Look: list_adjectives with each device of the track (describe_project or get_mix lists them) shows what each word would move, its steps_left and position. macro_taste shows the words and amounts the human usually keeps; prefer those.
2. Audition: apply_adjective {{\"track\": {track:?}, \"adjective\": {change:?}, \"dry_run\": true, \"listen\": true}}. `heard` gives the measured change in level, brightness, width, tail and bands. If a word moved nothing or went the wrong way, rephrase it (\"a bit\", \"much\", a synonym) or target one device with `device`.
3. Apply: the same call without dry_run, as one undo step. If a device reports at_limit, or the hint says nothing answers, add the effect it names (add_effect) and apply the word again.
4. Check: listen again (dry_run with amount 0.25, or render_track) and keep the level within about 1 dB of where it was unless the change asked for louder; set_params or mix to compensate.
5. Report each device and parameter that moved (from and to), the measured change, and that one undo takes it back. If the human says how it turned out, record it with log_feedback."
    ))
}

fn answer_inbox(args: &Value) -> Result<String, String> {
    let scope = match arg(args, "limit") {
        None => "every open request".to_string(),
        Some(n) => {
            let n: u32 = n
                .parse()
                .ok()
                .filter(|n| *n >= 1)
                .ok_or_else(|| format!("`limit` is a whole number from 1, got {n:?}"))?;
            format!(
                "the oldest {n} open request{}",
                if n == 1 { "" } else { "s" }
            )
        }
    };
    Ok(format!(
        "Answer the human's agent inbox in nervess-studio: {scope}.

1. inbox lists the open requests, oldest first: {{id, text, track?}}. describe_project for the project they are about; read_actions for what the human did just before posting.
2. For each request, in order: work out what it asks (a request about one track carries its id in `track`), do it in few undoable steps with the high-level tools or a batched execute, and when it changes the sound check it with render_and_analyze (or render_track for one track), snapshot_render before and compare_renders after.
3. Then inbox_done with the request's id and a reply of one or two sentences: what you changed, with numbers where they help (\"Bass cutoff 2.4 kHz -> 900 Hz, its 1-4 kHz band 6 dB down\"). If you cannot do it, or it is ambiguous, say why and what you need in the reply instead of guessing; leave it open only if you have not looked at it.
4. Never mark a request done that you did not do, and never undo the human's own edits to make room for it.
5. Finish with a list: each request, what you did, your reply."
    ))
}

#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    #[test]
    fn remix_and_sound_design_render_and_name_real_tools() {
        let mut s = Studio::new();
        let tools = s.rpc("tools/list", json!({}));
        let names: Vec<String> = tools["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_string())
            .collect();
        for (name, args) in [
            ("remix_this", json!({ "style": "dnb" })),
            (
                "remix_this",
                json!({ "style": "half-time", "keep": "the chords", "tempo": "70" }),
            ),
            ("sound_design", json!({ "sound": "glassy FM bell" })),
            ("sound_design", json!({ "sound": "reese", "track": "Bass" })),
            (
                "tweak_sound",
                json!({ "track": "Pad", "change": "warmer and a bit wider" }),
            ),
        ] {
            let got = s.rpc("prompts/get", json!({ "name": name, "arguments": args }));
            let text = got["result"]["messages"][0]["content"]["text"]
                .as_str()
                .unwrap_or_else(|| panic!("{name}: {got}"));
            for tool in [
                "describe_project",
                "render_track",
                "render_and_analyze",
                "get_device",
                "set_params",
                "write_drums",
                "compare_renders",
                "taste_for_device",
                "log_feedback",
                "get_notes",
                "apply_adjective",
                "list_adjectives",
                "macro_taste",
                "add_effect",
            ] {
                if text.contains(tool) {
                    assert!(
                        names.iter().any(|n| n == tool),
                        "{name} names unknown tool {tool}"
                    );
                }
            }
        }
        let dnb = s.rpc(
            "prompts/get",
            json!({ "name": "remix_this", "arguments": { "style": "dnb" } }),
        );
        assert!(dnb.to_string().contains("BPM (usual for"), "{dnb}");
        for name in ["remix_this", "sound_design", "tweak_sound"] {
            let err = s.rpc("prompts/get", json!({ "name": name, "arguments": {} }));
            assert!(
                err.get("error").is_some(),
                "{name} without its argument: {err}"
            );
        }
    }

    #[test]
    fn answer_inbox_renders_and_checks_limit() {
        let mut s = Studio::new();
        let all = s.rpc(
            "prompts/get",
            json!({ "name": "answer_inbox", "arguments": {} }),
        );
        let text = all["result"]["messages"][0]["content"]["text"]
            .as_str()
            .unwrap();
        assert!(
            text.contains("every open request") && text.contains("inbox_done"),
            "{text}"
        );
        let one = s.rpc(
            "prompts/get",
            json!({ "name": "answer_inbox", "arguments": { "limit": "1" } }),
        );
        assert!(one.to_string().contains("oldest 1 open request."), "{one}");
        let bad = s.rpc(
            "prompts/get",
            json!({ "name": "answer_inbox", "arguments": { "limit": "0" } }),
        );
        assert!(bad["error"].is_object(), "{bad}");
    }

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
            "write_melody",
            "write_euclid",
            "melodic_transform",
            "harmonize",
            "apply_groove",
            "name_chords",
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
        let r = s.rpc(
            "prompts/get",
            json!({ "name": "mix_against_reference", "arguments": { "path": "ref.wav", "section": "chorus" } }),
        );
        let text = r["result"]["messages"][0]["content"]["text"]
            .as_str()
            .unwrap();
        assert!(
            text.contains("compare_to_reference") && text.contains("\"chorus\""),
            "{text}"
        );
        let none = s.rpc(
            "prompts/get",
            json!({ "name": "mix_against_reference", "arguments": {} }),
        );
        assert!(none["error"].is_object());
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
