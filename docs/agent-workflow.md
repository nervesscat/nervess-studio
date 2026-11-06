# Agent workflow: what works best

Short notes from making the songs in `demos/` through the MCP only. The longer guides are in
[`agents/`](agents/README.md); this page is the order of work and the habits that saved the
most calls.

## The loop

1. **Look first.** `describe_project`, then `taste_profile` and `recent_feedback`. Start from the
   human's tempo, keys and sounds, not your defaults.
2. **Tempo and sections in one batch.** `execute` with `set_tempo` and one `add_marker` per
   section. Markers are what `analyze_mix` reports per section, so set them before writing parts.
3. **Write parts with the music tools, one section at a time.** `write_chords`, `write_bassline`,
   `write_arpeggio` and `write_drums` take a key, a progression in roman numerals, a start
   (`"bar.beat"`) and `repeat`, and create the track on first use (`track`, `instrument`,
   `preset`). Melodies go in as note text (`"A4:1.5 C5:0.5 r:1"`) or as
   `[{pitch, start, length, velocity}]` when accents matter (an acid line, a drum fill).
4. **Edit before you copy.** `repeat` and `duplicate_clip` give every copy the same name, and
   name-based edits then need ids. Shape the clip (`transform_notes`, `humanize`) first, or give
   each `add_clip` its own `name`.
5. **Sound design with `set_params` in units.** `"+4dB"`, `"350Hz"`, `0.8`: the tool converts.
   `list_presets` and `find_devices` (search words such as `"acid bass"`) are faster than reading
   parameter lists.
6. **Effects, then space on returns.** Insert effects with `add_effect`; reverbs on a return track
   (`create_track {kind: "return"}`) fed by `set_send` keep the dry tracks clear and give one
   reverb fader.
7. **Master chain last:** `fx.tape` (glue) then `fx.limiter` (a `-1 dB` ceiling preset).
8. **Mix in one call.** `mix {tracks: [{track, volume_db, pan}]}`.
9. **Judge with numbers, then fix and judge again.** `analyze_mix {tracks: true}` gives master
   peak, LUFS, clipped samples, stereo correlation, bands and per-track and per-section levels.
   Aim for no clipped samples, −16 to −12 LUFS, correlation between 0.2 and 0.9, and no
   section much quieter than you meant. `spectrum` and `render_track` look at one part;
   `snapshot_render` + `compare_renders` show whether a change helped.

## Habits

- **Measure every preset.** Preset levels differ by up to 20 dB; set faders from `analyze_mix`,
  not from the preset name.
- **Leave headroom on the tracks.** Start instruments around −8 to −12 dB; chords of several
  voices sum loud, and the limiter should catch peaks, not do the mixing.
- **High-pass everything that is not bass or kick** (`fx.eq` with `lc_on`), 150–300 Hz for pads,
  stabs and arps. It is the cheapest way to a clean low end.
- **Batch raw commands.** One `execute` with many commands is one undo step and one revision.
- **Read the errors.** They name the valid values ("try one of …") and the ids to use when a name
  is ambiguous.
- **Save with `save_project`**, and keep a script of the calls: the demo scripts in
  `demos/scripts/` rebuild every song from a fresh project, which makes it easy to try a change
  across the whole song.
