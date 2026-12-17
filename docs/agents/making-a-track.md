# Making a track

A worked session, tool call by tool call: an 8-bar synthwave loop in A minor with pad chords, a
bass line, drums, an arpeggio and a lead, then effects, a mix, a render and a round of fixes.
Every argument shape below is taken from the tools' input schemas
(`crates/studio-mcp/src/tools/*.rs`); the full schemas are in the generated reference,
[`../manual/mcp/README.md`](../manual/mcp/README.md).

The ids shown (clip 494 is the lead's clip, 224 the hand-written drum pattern) are the ones
these calls get in a fresh, empty project; in yours, use the ids your calls return. Every
editing call returns the project's new `revision`. Every call on this page and in
[render-and-measure.md](render-and-measure.md) is run in order by a test
(`crates/studio-e2e/tests/docs_examples.rs`), so they stay valid.

## 1. Look before you edit

Find out what is already there, and what the human likes, before adding anything.

```json
{ "name": "list_tracks", "arguments": {} }
```

`list_tracks` gives each track's id, name, kind, instrument, effects, volume, pan, mute, solo
and the bar range of its clips. `get_project` returns the whole project as JSON (tempo, time
signature, every clip with its notes, the master bus), the same as the `studio://project`
resource; it is long once a project has content, so prefer `list_tracks`, `list_clips`,
`get_notes` and `get_mix` for focused reads.

Then read the human's taste (see [taste.md](taste.md)):

```json
{ "name": "taste_profile", "arguments": {} }
{ "name": "recent_feedback", "arguments": { "limit": 10 } }
```

If the profile says they settle around 96 to 104 BPM, keep their pads quiet and undo agents'
reverb-heavy chains, start there rather than from your own defaults.

## 2. Tempo, metre and sections

There is no dedicated tempo tool; use `execute` with raw commands (all of them one undo step).
Markers name the sections that `analyze_mix` measures separately:

```json
{ "name": "execute", "arguments": { "commands": [
  { "type": "set_tempo", "bpm": 100 },
  { "type": "set_time_signature", "numerator": 4, "denominator": 4 },
  { "type": "add_marker", "beat": 0, "name": "Intro" },
  { "type": "add_marker", "beat": 16, "name": "Main" }
] } }
```

The reply lists each command's `outcome` (`created` ids) and the new `revision`. A rejected
command rejects the whole batch: nothing changes, and the error says why ("tempo 1 outside
20..999").

## 3. Choose sounds

```json
{ "name": "find_devices", "arguments": { "query": "warm pad", "role": "instrument" } }
```

The best matches first, each with its kind, name, category, description, preset count and the
presets whose name or tags match. Then the presets of a kind:

```json
{ "name": "list_presets", "arguments": { "kind": "synth.poly" } }
{ "name": "list_presets", "arguments": { "kind": "synth.mono", "query": "bass" } }
```

`list_devices` (`{"role": "effect", "brief": true}` for a short list) gives every device with
its parameters: ids, ranges, defaults, units and choice labels. Before choosing, also look at
`taste_for_device` for the kinds you are considering.

## 4. Chords

The music tools write a whole part in one call. Give a `track` that does not exist yet plus an
`instrument` (and `preset`), and the track is created; give an existing track and a new clip goes
after its last clip; give `clip` to replace a clip's notes. Without `instrument`, a new track has
no instrument and stays silent.

```json
{ "name": "write_chords", "arguments": {
  "track": "Pad", "instrument": "poly", "preset": "Lush Strings",
  "key": "A minor", "progression": "i bVI bIII bVII",
  "rhythm": "sustain", "voicing": "open", "repeat": 2
} }
```

One chord per bar (`beats_per_chord` defaults to one bar), voice-led, written as a 4-bar clip
placed twice back to back. The reply has the `track`, `created_track`, the `instrument` it put
there (`device`, `kind`, `preset`), the `clip`, the chord names (`Am F C G`), `start`, `length`
and the `copies`.

Progressions can be roman numerals (`"ii7 V7 Imaj7"`, `"V/V"`), degrees (`"1 5 6 4"`), chord
symbols (`"Am F C G7/B"`) or a name (`"synthwave"` is `i bVI bIII bVII`; others include `pop`,
`axis`, `andalusian`, `epic_minor`, `jazz_251`, `blues`, `lofi`, `house`); `"I:2bars"` gives one
chord its own length. Check one before writing it:

```json
{ "name": "progression_info", "arguments": { "key": "A minor", "progression": "synthwave", "voicing": "open" } }
```

`scale_info` (`{"key": "A minor"}`) lists the scale, its diatonic triads and sevenths, and every
scale, named progression, chord rhythm, bass style, arp mode and drum genre the tools know.

## 5. Bass

```json
{ "name": "write_bassline", "arguments": {
  "track": "Bass", "instrument": "mono", "preset": "Classic Moog Bass",
  "key": "A minor", "progression": "i bVI bIII bVII",
  "style": "octave", "octave": 2, "repeat": 2
} }
```

Styles: `root`, `pulse`, `offbeat`, `octave`, `root_fifth`, `walking`, `arp`, `funk`, `808`.
Roots sit in `octave` (default 2: A2 is MIDI 45).

## 6. Drums

```json
{ "name": "write_drums", "arguments": { "genre": "synthwave", "bars": 8, "preset": "808 Classic" } }
```

A new track called Drums with the drum machine (`synth.drums`), a genre pattern with a fill on
the last bar of every `phrase` (default 4 bars), and the genre's swing. The reply includes the
`grid` it wrote (one row per drum) and the genre's `typical_bpm`. Genres: house, techno, hiphop,
trap, dnb, breakbeat, rock, disco, funk, reggaeton, garage, lofi, synthwave, dubstep, afrobeats.

For a pattern of your own, give step rows:

```json
{ "name": "add_clip", "arguments": {
  "track": "Drums", "start": "1.1",
  "grid": { "kick": "x...x...x...x...", "snare": "....x.......x...", "hat": "x.x.x.x.x.x.xoxX" },
  "repeat": 8
} }
```

## 7. Arpeggio and lead

```json
{ "name": "write_arpeggio", "arguments": {
  "track": "Arp", "instrument": "poly", "preset": "Glass Pluck",
  "key": "A minor", "progression": "i bVI bIII bVII",
  "mode": "updown", "rate": "1/16", "octaves": 2, "octave": 4, "gate": 0.6, "repeat": 2
} }
```

A melody is easiest as note text (see the syntax in [README.md](README.md#time-and-notes)).
`create_track` makes the track, its instrument, its strip settings and a first clip in one step:

```json
{ "name": "create_track", "arguments": {
  "name": "Lead", "instrument": "mono", "preset": "Lucky Lead",
  "notes": "E5:1 D5:0.5 C5:0.5 B4:1 G4:1 | A4:3 r:1 | C5:1 B4:0.5 A4:0.5 G4:1 E4:1 | A4:4",
  "start": "5.1", "volume_db": -8, "pan": 0.1
} }
```

The clip's length defaults to the notes rounded up to whole bars (here 4 bars, from bar 5).
If notes run past a clip's end, the reply carries a `warning`.

Read notes back as the same text, and change them in place:

```json
{ "name": "get_notes", "arguments": { "clip": 494 } }
{ "name": "transform_notes", "arguments": { "clip": 494, "pitch_min": "C5", "velocity_scale": 0.85 } }
{ "name": "humanize", "arguments": { "clip": 494, "timing": 0.01, "velocity": 0.06, "seed": 7 } }
{ "name": "quantize", "arguments": { "clip": 224, "grid": "1/16", "swing": 0.2 } }
{ "name": "fit_to_scale", "arguments": { "clip": 494, "key": "A minor" } }
```

`transform_notes` also transposes (`transpose` semitones, `octave`), shifts, sets or scales
lengths, makes notes `legato`, or `reverse`s them, for all notes or those matching `pitch`,
`pitch_min`/`pitch_max` and `from`/`to`. `transpose_in_key` moves by scale degrees
(`{"clip": 494, "key": "A minor", "steps": 2}` is a diatonic third up). `list_clips`
(`{"track": "Lead", "notes": true}`) lists clips with their notes as text.

## 8. Effects

`add_effect` takes a track (id or name) or `"master"`, an effect by kind, short name or search
words, and optionally a preset, parameters and a 1-based position:

```json
{ "name": "add_effect", "arguments": { "track": "Pad", "effect": "chorus", "preset": "Juno I+II" } }
{ "name": "add_effect", "arguments": { "track": "Lead", "effect": "delay", "preset": "Dotted Eighth", "params": { "mix": "25%" } } }
{ "name": "add_effect", "arguments": { "track": "Bass", "effect": "compressor", "preset": "Bass Control" } }
{ "name": "add_effect", "arguments": { "track": "master", "effect": "eq", "preset": "Master Polish" } }
{ "name": "add_effect", "arguments": { "track": "master", "effect": "limiter", "preset": "Streaming -1 dB" } }
```

Each returns the new `device` id, where it sits (`at`) and its name ("BBD Chorus", "Delay",
"Compressor", "Parametric EQ", "Limiter"), which is how device paths find it later.

Read and tweak a device by path:

```json
{ "name": "get_device", "arguments": { "device": "Bass", "changed_only": true } }
{ "name": "set_params", "arguments": { "device": "Bass", "params": { "cutoff": "450Hz", "emphasis": 0.35 } } }
{ "name": "set_params", "arguments": { "device": "Lead/Delay", "params": { "feedback": 0.3, "division": "1/8." } } }
{ "name": "apply_preset", "arguments": { "device": "master/Limiter", "preset": "Transparent" } }
{ "name": "edit_device", "arguments": { "device": "Pad/1", "bypass": true } }
```

`set_params` keys are parameter ids or names; values are numbers in the parameter's unit, or
strings: a choice label, `"on"`/`"off"`, a percentage of the range (`"25%"`), or a number with
a unit (`"-6dB"`, `"2.5kHz"`, `"120ms"`, `"0.5s"`, `"+7st"`). Out-of-range values are rejected
with the range. `apply_preset` resets every parameter to its default before applying the preset.
`edit_device` bypasses, moves (`position`) or removes (`remove: true`) a device.

### In words

When you know the sound you want but not the knob, say it. `apply_adjective` moves each
device along its own musical mapping: a synth's filter and envelopes, an FM synth's
modulators, a reverb's mix and decay, an EQ's bands. On a track it moves every enabled device
of the chain, as one undo step:

```json
{ "name": "apply_adjective", "arguments": { "device": "Bass", "adjective": "warmer" } }
{ "name": "apply_adjective", "arguments": { "track": "Pad", "adjective": "a bit darker and much wider" } }
{ "name": "apply_adjective", "arguments": { "track": "Lead", "adjective": "more space", "dry_run": true } }
{ "name": "list_adjectives", "arguments": { "device": "Pad/BBD Chorus" } }
```

The words are brighter, darker, warmer, punchier, wider, more_space, dirtier and softer, with
synonyms ("airy", "fatter", "roomier", "gritty", "gentler") and degrees ("a bit" is half a
step, "much" two, "less" the other way). `amount` scales the whole phrase. The reply lists
each parameter's old and new value; `at_limit` means another step would change nothing, and
when nothing on the track responds to the word, the `hint` names an effect to add.

## 9. Mix

```json
{ "name": "get_mix", "arguments": {} }
{ "name": "mix", "arguments": {
  "tracks": [
    { "track": "Drums", "volume_db": -4 },
    { "track": "Bass", "volume_db": -6 },
    { "track": "Pad", "volume_db": -13 },
    { "track": "Arp", "volume_db": -15, "pan": -0.3 },
    { "track": "Lead", "volume_db": -8, "pan": 0.1 }
  ],
  "master_volume_db": 0
} }
```

`get_mix` shows every strip with its chain and whether it is `audible` (mute and solo applied).
`mix` sets many strips in one undo step; `unsolo_all: true` clears every solo first.
`update_track` changes one track (name, color, index, volume, pan, mute, solo, armed, or a new
`instrument` with `preset`).

## 10. Render and measure

You cannot hear, so measure (see [render-and-measure.md](render-and-measure.md) for what the
numbers mean):

```json
{ "name": "analyze_mix", "arguments": {} }
```

The master's peak, RMS, integrated loudness (LUFS), clipping, stereo correlation and six-band
balance; each track alone with its peak, RMS and dominant bands; and each section (Intro, Main)
with its own levels. Suppose it reports:

- master `loudness_lufs` -17.5, `peak_db` -1.0, `clipped_samples` 0;
- master bands: `low_mid` within 2 dB of `bass`;
- tracks: Pad's dominant bands `["low_mid", "bass"]`, Bass's `["bass", "sub"]`.

The pad is crowding the bass. Cut it and look again:

```json
{ "name": "add_effect", "arguments": { "track": "Pad", "effect": "eq", "preset": "Mud Cut", "position": 1 } }
{ "name": "spectrum", "arguments": { "track": "Pad" } }
{ "name": "analyze_mix", "arguments": { "tracks": false } }
```

To check one part of the song, render a range: `{"from_beats": 16, "seconds": 9.6}` is bars 5
to 8 at 100 BPM (a bar is 2.4 s). `render_and_analyze` gives the loudness over time:

```json
{ "name": "render_and_analyze", "arguments": { "envelope": "bar" } }
```

One RMS value per bar shows whether the arrangement builds or sags. With `"write_wav": true` it
also writes a WAV into the data folder's `renders/` and returns its path, for the human to play.

## 11. Iterate, and undo

Change one thing, render, measure, keep or revert. Each tool call is one undo step:

```json
{ "name": "undo", "arguments": {} }
```

returns `{"undone": true}` and takes back your own last call (the whole `write_chords`, the whole
`mix`). `redo` brings it back. `undo` takes back your own newest step: if the human or another
agent edited since your last call, it is refused with the step's label and who made it. Pass
`force: true` only when you mean to take back theirs; `undo_history` lists the steps and who made
each. If the human may have edited, check `read_actions` (`{"limit": 5}`) first, or fix forward
with another edit instead.

When the human tells you what they think ("the lead is too bright", "love that bass"), record it
in their words so later sessions know:

```json
{ "name": "log_feedback", "arguments": { "text": "the lead is too bright", "about": "Lead", "sentiment": "dislike" } }
```

## Recap of the session

| Step | Tool |
| --- | --- |
| Look | `list_tracks`, `get_project`, `taste_profile`, `recent_feedback` |
| Tempo, metre, markers | `execute` (`set_tempo`, `set_time_signature`, `add_marker`) |
| Sounds | `find_devices`, `list_presets`, `list_devices`, `taste_for_device` |
| Parts | `write_chords`, `write_bassline`, `write_drums`, `write_arpeggio`, `create_track`, `add_clip` |
| Notes | `get_notes`, `transform_notes`, `humanize`, `quantize`, `fit_to_scale`, `transpose_in_key` |
| Effects | `add_effect`, `get_device`, `set_params`, `apply_preset`, `edit_device` |
| Mix | `get_mix`, `mix`, `update_track` |
| Movement | `automate_ramp`, `automate_lfo`, `set_automation`, `list_automation` |
| Listen | `analyze_mix`, `spectrum`, `render_and_analyze` |
| Iterate | `undo`, `redo`, `log_feedback` |
