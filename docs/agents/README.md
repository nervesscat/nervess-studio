# Agent guide

For AI agents making music in nervess-studio over MCP. The studio is a DAW: tracks with
instruments and effect chains, clips of notes, a mixer and a master bus. You edit it with tools,
the human edits it in the UI, and both of you are recorded in one action log, so every edit you
make is undoable by the human and visible to them.

| Page | For |
| --- | --- |
| [making-a-track.md](making-a-track.md) | A whole session, tool call by tool call: tempo, tracks, chords, bass, drums, effects, mix, render, iterate, undo |
| [taste.md](taste.md) | Reading the action log and the taste profile, so what you make fits the human |
| [render-and-measure.md](render-and-measure.md) | You cannot hear: how to render and measure, what the numbers mean, the change-render-measure loop |
| [`../manual/mcp/README.md`](../manual/mcp/README.md) | The generated reference: every tool's full description and input schema |

## The fast path: a whole song in one call

`compose_song` writes a complete arrangement for a genre as ONE undo step: section markers,
Drums, Bass, Chords, Lead and FX tracks on presets chosen for the genre, each section's parts
following its `energy` (fills into louder sections, crashes, snare risers, a hook that comes back
varied) and a Space reverb return. Start there, then change what you would change by hand:

```json
{ "name": "compose_song", "arguments": { "genre": "synthwave", "key": "F# minor", "tempo": 96 } }
{ "name": "list_clips", "arguments": { "track": "Chords" } }
{ "name": "analyze_mix", "arguments": {} }
{ "name": "master_chain", "arguments": { "style": "streaming" } }
```

Every clip is named after its section, so `list_clips` shows which clip plays which section;
give its id as `clip` to a `write_*` tool to rewrite that part there. `sections` takes your own
form (`[{"name": "Verse", "bars": 8, "energy": 0.5}, ...]`), `parts` limits the tracks made, and
`seed` changes the hook. For control over every part, build the song up yourself as in
[making-a-track.md](making-a-track.md).

## Connecting

The studio process is `nervess-studio` (the `studio-server` crate; from a checkout,
`cargo run -p studio-server`). It speaks MCP two ways.

**Streamable HTTP** (the usual way, shared with the UI): `POST http://127.0.0.1:7340/mcp` with
one JSON-RPC message per request, answered with a JSON reply (`202 Accepted` for
notifications). `GET /mcp` is not supported (no server-sent stream). The reply to `initialize`
carries an `mcp-session-id` header: send it back on every later request, so the action log
records your edits under the name you gave in `clientInfo.name` (without it you are logged as
`mcp`). A session id the studio does not know (one kept from before it restarted) gets
`404 Not Found`: initialize again. The port is `--port` (default 7340, which the desktop app also takes when it is free); the server listens on 127.0.0.1 only. A running studio's real address is in `studio.lock` in its data dir (`pid <n> on http://127.0.0.1:<port>`, valid while the file is locked).

For Claude Code there is a ready plugin in [`agent/claude/`](../../agent/claude/) (an `.mcp.json` and a
skill that teaches the workflow, with `/compose`, `/mix-review`, `/remix`, `/sound` and `/inbox`):
`claude --plugin-dir agent/claude`. For your own agent, [`agent/examples/`](../../agent/examples/)
has small MCP clients in Python and TypeScript, a song built end to end with render-and-fix, and
an inbox answerer; `studio-e2e` runs them against a real server.

A typical client entry (the exact shape depends on your MCP client):

```json
{ "mcpServers": { "nervess-studio": { "type": "http", "url": "http://127.0.0.1:7340/mcp" } } }
```

**stdio**: `nervess-studio --stdio` reads one JSON-RPC message per line on stdin and writes one
reply per line on stdout, until stdin closes. When a studio is already running in the data dir
(the desktop app, or `nervess-studio`), it relays to that studio's `/mcp` (found through
`studio.lock`, and found again if the studio restarts), so you edit the project the human has
open. Otherwise it runs *instead of* the HTTP server: its own session (an empty project, or
`--project <file>`) that no UI sees, for headless work.

### In Claude Code and Claude Desktop

Start the studio (`cargo run -p studio-server`, or the `nervess-studio` binary), then in Claude
Code:

```sh
# Alongside the human's studio and UI (HTTP):
claude mcp add --transport http nervess-studio http://127.0.0.1:7340/mcp

# Or headless, a studio of its own per Claude Code session (stdio; no server needed first):
claude mcp add nervess-studio -- /path/to/nervess-studio --stdio
```

`claude mcp list` should show `nervess-studio ... ✓ Connected`. Add `--scope project` to write
the entry to the repository's `.mcp.json` instead of your local config. From a checkout, the
binary is `target/debug/nervess-studio` after `cargo build -p studio-server`.

Claude Desktop starts its MCP servers as subprocesses, so it uses stdio. In
`claude_desktop_config.json` (Settings → Developer → Edit Config):

```json
{
  "mcpServers": {
    "nervess-studio": {
      "command": "/path/to/nervess-studio",
      "args": ["--stdio"]
    }
  }
}
```

Use an absolute path to the binary, and restart Claude Desktop after editing. A stdio studio plays
no audio (its transport keeps a playhead only); it renders offline like any other. To share the human's data
(their action log and taste), add `"--data", "<their data dir>"` to `args`.

Other options: `--data <dir>` (default `~/.local/share/nervess-studio` on Linux,
`~/Library/Application Support/nervess-studio` on macOS, `%APPDATA%\nervess-studio` on Windows;
the action log, renders and taste file live there), `--project <file>`.

Protocol version `2025-06-18`. Methods: `initialize`, `ping`, `tools/list`, `tools/call`,
`resources/list`, `resources/read`, `resources/templates/list`, `prompts/list`, `prompts/get`.
A failing tool call returns `isError: true` with a message meant for you ("argument `pan` = 2 is
outside -1..1", "no track named \"Drums\"; tracks: 1 \"Bass\", 3 \"Keys\""): read it and retry.
A successful one returns its result as `structuredContent`, and the same as JSON text.

## What the server tells you first

`initialize` returns these instructions (`crates/studio-mcp/src/guide.rs`):

> nervess-studio is a DAW. Start with describe_project for a readable summary (tracks, sounds,
> mix, which bars play, chords), get_project when you need ids, and list_devices for the
> instruments and effects you can use (with their parameters). Change the project with execute
> (one or more commands, applied as one undoable step). You cannot hear: after changes,
> render_and_analyze gives levels, clipping and the loudness over time, analyze_mix the loudness,
> frequency balance and level of each track and section, and spectrum the bands of one track.
> Every action you take is logged next to the human's, and the human's taste is learnt from it:
> taste_profile says what they keep, undo and like; suggest_from_taste gives concrete starting
> points (instrument, preset, settings, levels, note range) before you add a part or set up a
> device; recent_feedback shows which of your edits they undid or changed; log_feedback records
> what they tell you they like or dislike. The prompts make_a_track and mix_check walk through
> whole jobs; the resources studio://guide/notation and studio://guide/theory list the note text
> syntax and every scale, progression and drum genre.

`execute` takes raw commands with numeric ids. Most of the time the higher-level tools below are
easier: they take names, positions in bars, note text and presets, and each call is still one
undoable step.

## Resources and prompts

Resources (`resources/read`):

| URI | Content |
| --- | --- |
| `studio://project` | The whole project as JSON, with its `revision` (same as `get_project`) |
| `studio://devices` | Every instrument and effect with its parameters (same as `list_devices`) |
| `studio://project/summary` | The project as readable markdown (same as `describe_project`) |
| `studio://taste` | The human's taste profile as markdown (same as `taste_profile`) |
| `studio://actions/recent` | The human's last 50 actions, oldest first (same as `read_actions` with `actor: "human"`) |
| `studio://inbox` | The human's open requests to agents (same as `inbox`) |
| `studio://guide/notation`, `studio://guide/theory` | Note text and step grids; every scale, chord, progression, rhythm and drum genre |

Prompts (`prompts/get`): `make_a_track` (genre, mood, key, bars, tempo), `mix_check`
(target_lufs, fix), `continue_track` (section), `remix_this` (style, keep, tempo),
`sound_design` (sound, track) and `answer_inbox` (limit).

## The tools at a glance

| Area | Tools |
| --- | --- |
| Project | `get_project`, `execute`, `undo`, `redo`, `describe_project` |
| Tracks | `create_track`, `list_tracks`, `update_track`, `remove_track` |
| Clips and sections | `add_clip`, `edit_clip`, `duplicate_clip`, `remove_clips`, `list_clips`, `set_sections`, `list_sections` |
| Notes | `get_notes`, `add_notes`, `set_notes`, `remove_notes`, `transform_notes` |
| Music | `scale_info`, `progression_info`, `write_chords`, `write_bassline`, `write_arpeggio`, `write_drums`, `humanize`, `quantize`, `fit_to_scale`, `transpose_in_key` |
| Arrangement | `set_song`, `arrange` |
| Devices | `list_devices`, `find_devices`, `list_presets`, `get_device`, `set_params`, `apply_preset`, `add_effect`, `edit_device`, `set_device_data`, `load_dx_sysex` |
| Sound macros | `apply_adjective`, `list_adjectives` |
| Plugins | `list_plugins`, `rescan_plugins`, `block_plugin`, `unblock_plugin` |
| User presets | `list_user_presets`, `save_preset`, `apply_user_preset`, `rename_preset`, `delete_preset`, `favourite_preset`, `list_chain_presets`, `save_chain_preset`, `apply_chain_preset`, `list_templates`, `save_template`, `new_from_template` |
| Mixer | `get_mix`, `mix` |
| Automation | `list_automation`, `set_automation`, `add_automation_points`, `clear_automation`, `enable_automation`, `automate_lfo`, `automate_ramp` |
| Transport and live | `transport_status`, `play`, `stop`, `seek`, `get_meters`, `get_cpu`, `audition` |
| Listening | `render_and_analyze`, `analyze_mix`, `spectrum`, `render_track`, `key_hint`, `snapshot_render`, `compare_renders` |
| Files | `save_project`, `open_project`, `new_project`, `list_projects`, `import_midi`, `export_midi`, `bounce`, `import_sample` |
| Taste and the log | `read_actions`, `query_actions`, `list_sessions`, `taste_profile`, `taste_for_device`, `recent_feedback`, `log_feedback`, `logging`, `forget_actions`, `replay_log`, `suggest_from_taste` |
| Inbox | `inbox`, `inbox_done` |

List tools answer objects with a named list: `list_devices` → `{"devices": [...]}`,
`list_adjectives` → `{"adjectives": [...]}`, `inbox` → `{"requests": [...]}`.

There is no dedicated tempo tool: set the tempo with
`execute {"commands": [{"type": "set_tempo", "bpm": 92}]}`. The same goes for the time signature,
the loop region and markers (`set_time_signature`, `set_loop_region`, `add_marker`...), which
the `execute` description lists with their fields.

`undo` and `redo` act on the session's single history. An MCP `undo`/`redo` takes the newest
step only when it is the caller's: the human's or another agent's newest step is refused with the
step's label and who made it, unless `force: true` is passed (`undo_history` shows who made each
step). The human's Ctrl+Z in the UI still takes back the newest step, whoever made it.

## The agent inbox

The human can post requests to agents from the UI's *Agent inbox* panel ("make the bass darker",
"add a breakdown at bar 33"), optionally about one track. `inbox` answers
`{"requests": [...]}` with the open ones (`include_handled` for the rest); do what one asks,
then `inbox_done {id, reply}` with a short
reply, which the UI shows next to the request. Requests and replies are taste events in the
action log (`agent_request`, `agent_request_handled`), so the inbox survives restarts; while logging is paused
nothing can be posted or marked handled.

## Naming things

**Tracks** and **clips** are given by id (a number) or by name (a string, case-insensitive).
An ambiguous name is an error that lists the candidates' ids. A string of digits is read as an
id. New tracks get unique names (`"Bass"`, then `"Bass 2"`).

**Devices** take an id or a path (`DEVICE_DOC` in `crates/studio-mcp/src/tools/devices.rs`,
`resolve::device`):

| Path | Means |
| --- | --- |
| `"Bass"` | The instrument of track Bass (`"Bass/instrument"` also works) |
| `"Bass/Delay"` | The effect named Delay on Bass's chain |
| `"Bass/fx.delay"` | The effect of kind `fx.delay` on Bass's chain |
| `"Bass/2"` | The second effect on Bass's chain (positions start at 1) |
| `"master/Limiter"` | An effect on the master chain (unless a track is itself called "master") |

Effects added with `add_effect` are named after the device ("Delay", "Limiter",
"Parametric EQ") unless you pass `name`.

**Device kinds** (`create_track`'s `instrument`, `add_effect`'s `effect`) may be the exact kind
(`"synth.fm4"`), the short name (`"fm4"`), the display name (`"Drum Machine"`) or search words
(`"tape echo"`) when one device matches best; otherwise the error lists the matches.
`find_devices` searches kinds, names, categories, descriptions and preset names and tags.
Hosted plugins appear as `clap:<id>` and `vst3:<id>` kinds next to the built-in `synth.*` and
`fx.*` ones.

## Time and notes

Beats are quarter notes. At the default 120 BPM in 4/4, a bar is 4 beats and 2 seconds.

**Positions** (`start`, `at`) are a number of beats from the start, or a 1-based string:
`"5"` is bar 5, `"5.3"` its third beat, `"5.3.2"` the second sixteenth of that beat, and
`"8 bars"` means after 8 bars. Results report positions back as `"bar.beat"`.

**Lengths** are beats (`0.5`), note values (`"1/8"`, dotted `"1/8."`, triplet `"1/8t"`), or
`"2 bars"`, `"3 beats"`.

**Pitches** (`crates/studio-mcp/src/pitch.rs`): MIDI numbers or names with an octave, C4 = 60
(middle C), A4 = 69; sharps `#`, flats `b` (`F#3`, `Bb2`), octaves -1 to 9. Drum names map to
General MIDI notes: `kick` 36, `rim` 37, `snare` 38, `clap` 39, `low_tom` / `tom` 41, `hat` 42,
`pedal_hat` 44, `mid_tom` 45, `open_hat` 46, `high_tom` 48, `crash` 49, `ride` 51, `tambourine`
54, `cowbell` 56, `shaker` 70 (and short forms like `bd`, `sd`, `hh`, `oh`).

**Note text** (`crates/studio-mcp/src/notation.rs`), accepted wherever a tool takes `notes`
as a string, and what `get_notes` returns. Tokens are separated by spaces, commas or `|` (read as
a bar line):

| Token | Meaning |
| --- | --- |
| `C4`, `F#3`, `60`, `kick` | One note at the cursor; the cursor moves on by the length |
| `:len` | Length (and step): `C4:0.5`, `C4:1/8`. Sticky: later notes reuse it. Starts at 1 beat |
| `@vel` | Velocity, `@0.6` (0..1) or `@100` (MIDI 1..127). Not sticky; default 0.8 |
| `*n` | Repeat: `C2:1/8*8` is eight eighth notes |
| `[C4 E4 G4]` or `C4+E4+G4` | A chord at the cursor |
| `r` or `_` | A rest of the current length |
| `-` or `~` | A tie: extends the previous note or chord |
| `2.5=C4:0.5` | Place the token at beat 2.5 of the clip instead of the cursor |

```
"[A3 C4 E4]:2 [F3 A3 C4]:2 | [C4 E4 G4]:2 [G3 B3 D4]:2"   four chords, two beats each
"A1:1/8*4 r:1/8 A1 C2 E2"                                  a bass figure
```

**Step grids**: one character per step, a 16th by default (`step` changes it): `x` hit, `X`
accent, `o` ghost, `1`-`9` velocity in ninths, `.` rest, `-` or `_` hold the previous hit;
spaces and `|` are ignored. As an object of rows, keys are drum names or pitches:
`{"kick": "x...x...x...x...", "hat": "..x...x...x...x.", "C2": "x..x..x."}`; as one string, with
`pitch`.

Notes may also be given as an array of `{pitch, start, length, velocity?}` objects (starts
relative to the clip; pitch a number or a name).
