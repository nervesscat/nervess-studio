# Producer notes

Notes from making the demo songs in `demos/` through the MCP, as an agent producer would. Open
items are ordered most important first; each has a repro. Fixed items move to the end with the
change that fixed them.

## Open

### 1. MCP saves and opens bypass the server's file state
`save_project`, `open_project` and `new_project` now exist (they call `studio-files` directly).
The server's own record of the open file is a separate thing: its current path and the
unsaved-changes flag that `/api/files/current` and the UI show. The MCP tools don't update it.
After an agent saves or opens a project over MCP, the UI can still show the old file, or show
the project as unsaved.
- Repro: over MCP, `save_project {"path": "song"}`, then `GET /api/files/current`. The path is
  not the saved file, and `dirty` is still true.
- Suggestion: route the MCP file tools through a host hook that updates the server's file
  state, the same way the HTTP routes do.

### 2. Copies made by `repeat` and `duplicate_clip` share one name, so names stop working
`write_drums ... repeat: 8`, `add_clip ... repeat` and `duplicate_clip` give every copy the
original's name. After that, any name-based edit (`humanize`, `transform_notes`, `set_notes`)
fails with `8 clips are named "Pulse" (ids 201, 208, ...); use an id`. In practice you have to
edit a clip before copying it, or go back to ids.
- Repro: `create_track {"name":"D","instrument":"drums","grid":{"rim":"x..."},"repeat":2,"clip_name":"Pulse"}`,
  then `transform_notes {"clip":"Pulse","velocity_scale":0.5}`.
- Suggestion: let the note tools take `"all clips named X"` (for example `clips: "Pulse*"` or
  `all_named: true`) so a pattern and its copies can be edited together, which is what a
  producer usually wants.

### 3. Return tracks read as silent in `analyze_mix` (fix in review); sends had no MCP tool (fixed)
`create_track {"kind": "return"}` makes a reverb bus, but two things get in the way. First, no
tool sets a send: `mix` takes no sends, so an agent has to find `set_send {track, target,
level_db, pre_fader}` in the source and use raw `execute`. Second, `analyze_mix` measures a return
alone, with every other track muted, which also mutes the sends feeding it. The return reads
−180 dB, so an agent cannot tell how loud its reverb is.
- Repro: `create_track {"name":"Hall","kind":"return"}`, add `fx.hall`,
  `execute [{"type":"set_send","track":<pad>,"target":<hall>,"level_db":-8,"pre_fader":false}]`,
  then `analyze_mix`. The Hall entry shows `peak_db: -180`.
- Suggestion: `mix` entries take `sends: [{to, level_db, pre_fader}]`. `analyze_mix` measures a
  return by what it adds to the mix: the master with and without the return muted, or the return
  with its senders feeding it and their direct outs muted.

### 4. Preset levels vary by 20 dB
The survey below was taken before the chip headroom fix. It played one C-major triad, then single
notes, at the default velocity, through every instrument preset; the table gives peak dBFS as mean
and range. Leads differ by about 10 dB (*P-Funk Lead* against *Sync Lead*), so an agent cannot
trust a preset's level and must measure each track. The Game Boy and 2A03 cases are fixed; the
Organ, Juno and FM4 ones are being handled separately.

| instrument | presets | peak mean | max | min |
| --- | --- | --- | --- | --- |
| synth.gameboy | 15 | +2.1 | +3.7 | −2.0 |
| synth.chip | 17 | −0.7 | +1.4 | −8.4 |
| synth.organ | 13 | −0.7 | +0.3 | −2.1 |
| synth.fm4 | 13 | −3.8 | −2.0 | −6.7 |
| synth.wave | 11 | −4.1 | −2.0 | −7.2 |
| synth.poly | 15 | −5.7 | −0.1 | −13.6 |
| synth.strings | 11 | −6.7 | −3.3 | −16.2 |
| synth.prophet | 13 | −8.0 | −4.6 | −12.9 |
| synth.mono | 14 | −9.3 | −6.7 | −12.9 |
| synth.sid | 13 | −9.7 | −4.9 | −16.5 |
| synth.drums | 11 | −10.5 | −7.4 | −17.0 |

- Suggestion: one target for every preset (for example a triad at velocity 0.8 peaks near
  −12 dBFS), enforced by a registry-wide test.

### 5. No MCP tool for markers (`set_sections` / `list_sections` in review)
Sections drive `analyze_mix` and the arrangement, but markers can only be made through raw
`execute` commands (now documented). An `arrange` or `set_sections` tool that takes
`[{bar, name}]` would make section layout a single call.

### 6. Chord-symbol error lists too few qualities (fix in review)
`progression_info {"progression": "Gmaj7#11"}` fails with `try one of m, 7, maj7, m7, dim, aug,
sus2, sus4, 6, 9, add9, m7b5, dim7`, yet `maj9`, `m9` and `m11` do work. The list should name
everything the parser accepts, and `maj7#11` (the lydian chord) would be welcome.

### 7. Flat keys spelled with sharps (fix in review)
`progression_info {"key": "F major", "progression": "lofi"}` gives C9 as `G4 A#4 C5 D5 E5`.
In F major that is B♭. It does not change the sound, but agents (and people reading the log)
reason in note names.

### 8. Drum-kit band balance needs measuring to see
Closed hats are short, so they barely register in band energy: the hats and snare of every kit
read about 25–30 dB under the kick in `spectrum`, even though the peaks match. That is not a bug,
but an agent judging "too dark" from `spectrum` alone will over-boost hats. `spectrum` could
report a peak or crest value per band as well as RMS.

## Fixed

- **No reverb.** `fx.spring`, `fx.plate` and `fx.hall` have landed. The ambient and synthwave demos
  now use a hall (and a snare plate) on return tracks instead of faking the space with delays.
- **Notes on block boundaries were dropped in offline renders.** At 150 bpm every on-grid note
  sits on a 256-frame block boundary. A rounding error in the block start skipped notes for long
  stretches: a 70-bar render went silent from 89 s to 101 s. Fixed in the renderer's note
  scheduler, with a 70-bar regression test.
- **Game Boy and 2A03 chords clipped at the default gain** (every Game Boy preset reached
  +1.5 to +3.7 dBFS). Fixed with mix headroom and a test per preset.
- **Analysis was too coarse and too verbose.** It gave 1,200+ envelope numbers for a 2-minute
  song, with no per-track levels, spectrum or loudness. Fixed with the `analyze_mix` and
  `spectrum` tools, LUFS, and `render_and_analyze {"envelope": "bar"}`.
- **The marker commands were missing from `execute`'s description**, and the master fader
  coming after the master chain (so a limiter there cannot catch a boost) was not documented.
  `mix {"unsolo_all": true}` also failed when nothing was soloed. All three fixed.
