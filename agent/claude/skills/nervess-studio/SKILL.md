---
name: nervess-studio
description: Make, edit and mix music in the nervess-studio DAW through its MCP tools. Use when asked to compose a track, write drums, bass, chords or a melody, design a sound, remix or extend a song, or review and fix a mix in nervess-studio.
---

# Working in nervess-studio

nervess-studio is a DAW: tracks with an instrument and an effect chain, clips of notes, a mixer
and a master bus. You edit it with the `nervess-studio` MCP tools; the human edits the same
project in the UI. Every edit either of you makes is one undoable step in one shared history and
one action log, so the human can see, keep or undo anything you do.

You cannot hear. You measure instead: render, analyse, compare. And you have a record of what
the human likes: their action log and taste profile. Use both, every time.

## The loop

1. **Inspect.** `describe_project` (markdown: tracks, sounds, which bars play, chords per bar).
   If the human has worked here, their taste and recent work: the resources `studio://taste`
   and `studio://actions/recent` (or the tools `taste_profile`, `read_actions`,
   `recent_feedback`). Check `inbox` for requests they left for agents. Read the resources
   `studio://guide/notation` and `studio://guide/theory` once if you are unsure of the note
   text or which scales, progressions and drum genres exist.
2. **Plan.** Decide key, tempo, progression, sounds and a structure by bar *before* editing.
   Say the plan in a few lines. Prefer what the taste profile shows (their tempos, keys,
   devices, presets, parameter ranges) over your defaults; when you deviate, say why.
3. **Build in few, large steps.** Use the high-level tools, which take names, bar positions,
   note text and presets: `create_track` (instrument + preset), `write_drums`, `write_chords`,
   `write_bassline`, `write_arpeggio`, `add_notes`, `add_effect`, `set_params`, `mix`. For
   anything else, `execute` takes a list of raw commands and applies them **as one undoable
   step**: batch related changes (tempo + time signature + markers, or a whole mix move) into a
   single `execute` call rather than many small ones. The human undoes your idea in one go.
4. **Render and analyse.** `render_and_analyze` (peak, clipped samples, loudness over time),
   `analyze_mix` (loudness, true peak, bands, each track's level per section), `spectrum` on
   tracks that might mask each other, `render_track` for one part alone. `snapshot_render` before
   and `compare_renders` after a change tells you what it actually did.
5. **Iterate.** When the human talks about the sound in words ("darker", "more space",
   "a bit punchier and wider"), use `apply_adjective` on the device or the whole track: each
   device moves along its own musical mapping in one undo step, and the reply lists every
   parameter that moved. `list_adjectives` with a device shows what each word would move and
   how many steps are left; at `at_limit`, add a device that can go further. Fix what the
   numbers say is wrong (clipping, a peak above -1 dBFS, a lost or
   dominating track, bass and kick fighting below 150 Hz), re-measure after each fix. Stop
   when it measures right; do not fiddle with matters of taste the human has not asked about.
6. **Report.** Key, tempo, progression, sounds, structure by bar, final loudness and peak, and
   what is easy to change. Mention that everything is undoable.

## Respect the human

- `undo` takes back the newest change when it is yours; the human's or another agent's newest
  step is refused unless you pass `force: true` (`undo_history` shows who made each step). Before
  forcing it, check `read_actions` (or the `revision` your last edit returned) so you do not undo
  their work.
- Do not delete or rewrite tracks, clips or devices the human made unless asked; add new tracks
  or new clips next to them instead.
- When the human gives feedback in words, record it with `log_feedback` so later sessions learn
  from it.
- If a tool fails, its error says why ("no track named \"Drums\"; tracks: 1 \"Bass\""): read it
  and retry with the corrected argument.

## The agent inbox

The human posts requests from the UI's Agent inbox panel ("make the bass darker", "add a
breakdown at bar 33"), sometimes about one track. `inbox` lists the open ones, oldest first.
Do what a request asks, then `inbox_done {id, reply}` with one or two sentences on what you
did; the human sees the reply next to the request. If you cannot do it, say why in the reply,
or leave it open for later. Check the inbox at the start of a session and after each task.

## Ready-made jobs

`prompts/list` offers whole-job instructions: `make_a_track`, `mix_check`, `continue_track`,
`remix_this`, `sound_design`, `answer_inbox`. When a request matches one, get it with `prompts/get` and follow
it. The plugin's commands wrap them: `/compose`, `/mix-review`, `/remix`, `/sound`, `/inbox`.

## Quick reference

- Positions: beats from the start, or 1-based strings: `"5"` is bar 5, `"5.3"` its third beat.
  Lengths: beats, `"1/8"`, `"1/8."`, `"1/8t"`, `"2 bars"`.
- Note text: `"[A3 C4 E4]:2 [F3 A3 C4]:2"` (chords, two beats each), `"A1:1/8*4 r A1 C2"`,
  `@0.6` velocity. Step grids: `{"kick": "x...x...x...x...", "hat": "..x...x...x...x."}`.
- Tempo: `execute {"commands": [{"type": "set_tempo", "bpm": 92}]}`.
- Devices by path: `"Bass"` (its instrument), `"Bass/Delay"`, `"Bass/2"`, `"master/Limiter"`.
  Kinds by short name or search words: `"fm4"`, `"tape echo"`; `find_devices` to search.
- Sound in words: `apply_adjective {"track": "Pad", "adjective": "a bit darker and much wider"}`;
  words: brighter, darker, warmer, punchier, wider, more_space, dirtier, softer.

## Connecting

The plugin's `.mcp.json` starts `nervess-studio --stdio`: a private, headless session (empty
project, or `--project <file>`) that the UI does not see. To work *with* a human in the
running studio instead, use the HTTP server: copy `.mcp.http.json` over `.mcp.json`, or
`claude mcp add --transport http nervess-studio http://127.0.0.1:7340/mcp`.
