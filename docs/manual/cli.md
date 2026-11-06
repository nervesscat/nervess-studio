# The `nervess` command line

`nervess` works on project files without a running studio: make and edit projects, render and
measure them, convert MIDI, check and compare files. It is the `studio-cli` crate:

```sh
cargo install --path crates/studio-cli      # puts `nervess` on your PATH
cargo run -p studio-cli -- --help           # or run it from the checkout
```

Results go to stdout as JSON (most commands also take `--format md` for a readable table);
messages and errors go to stderr, and a failure exits with status 1. Every edit goes through
the same commands as the UI and the agents, so what `nervess` does is undoable once the project
is opened in the studio, and can be logged to an action log (`--log`). Saving a project keeps
the previous version in a `Backup/` folder next to it (`song [2026-11-06 181820].nervess`).

The full list of options is in `nervess <command> --help` and in
[`crates/studio-cli/README.md`](../../crates/studio-cli/README.md).

## A song from the shell

```sh
nervess new song.nervess --name "Night Drive" --tempo 100

# Any MCP tool runs on a file, no server needed (see the MCP reference for the arguments):
nervess call song.nervess write_drums '{"genre": "synthwave", "bars": 4}'
nervess call song.nervess write_chords '{"track": "Pad", "instrument": "poly", "preset": "Lush Strings", "key": "A minor", "progression": "i bVI bIII bVII"}'
nervess call song.nervess set_sections '{"sections": [{"name": "Intro", "bar": 1}, {"name": "Main", "bar": 3}]}'

nervess info song.nervess --format md       # tempo, length, tracks, devices, clips
nervess render song.nervess -o song.wav --lufs -14
nervess analyze song.wav --format md        # LUFS, loudness range, true peak, PLR, spectrum
```

`nervess info --format md` answers:

```
# Night Drive

100 BPM, 4/4, 16.0 beats (9.6 s)

| Id | Track | Kind | Instrument | Effects | Clips | Vol | Pan |
|---|---|---|---|---|---|---|---|
| 1 | Drums | Instrument | synth.drums | - | 1 | 0 dB | 0 |
| 65 | Pad | Instrument | synth.poly | - | 1 | 0 dB | 0 |
```

`nervess tools [query]` lists the tools `call` takes, with their arguments; `--batch calls.json`
runs a list of `{"tool": ..., "arguments": {...}}` in one go.

## Scripts of commands

`nervess run` applies raw `studio_core::Command`s (the same JSON the studio's `execute` takes)
as one undo step and saves. Ids that earlier commands create are written `"$N"` (the first id
command `N`, counted from 0, created) or `"$N.M"` (its `M`th), so a script needs no ids in
advance:

```json
[
  {"type": "set_tempo", "bpm": 104},
  {"type": "add_track", "name": "Bass", "kind": "instrument"},
  {"type": "set_instrument", "track": "$1", "kind": "synth.mono"},
  {"type": "add_midi_clip", "track": "$1", "start": 0, "length": 16},
  {"type": "add_notes", "clip": "$3", "notes": [{"pitch": 33, "start": 0, "length": 4}, {"pitch": 29, "start": 4, "length": 4}]}
]
```

```sh
nervess run song.nervess bass.json --dry-run    # check, report the ids it would create, save nothing
nervess run song.nervess bass.json --log actions.jsonl
```

A command that fails fails the whole run, and nothing is saved. `--new` starts from an empty
project when the file does not exist; `-` reads the commands from stdin.

## Rendering

```sh
nervess render song.nervess                              # song.wav next to the project, 32-bit float
nervess render song.nervess -o song.flac --stems         # mix + "song stems/01 Drums.flac", ...
nervess render song.nervess --section Main               # one section: a marker to the next
nervess render song.nervess --loop --bits 16 --rate 44100
nervess render song.nervess --lufs -14 --ceiling -1      # gain to -14 LUFS, true peak under -1 dBTP
```

`--track Bass` limits the stems, `--no-mix` writes only stems, `--stems-dry-master` takes the
master chain off the stems, `--normalize -1` normalises each file's peak, and `--from`/`--to`
(beats) and `--tail` (seconds) set the range. The reply lists each file with its length, peak,
RMS, loudness and clipped samples.

## MIDI, checks and history

```sh
nervess export-midi song.nervess -o song.mid
nervess midi song.mid -o from-midi.nervess --instrument synth.fm4   # or --into existing.nervess
nervess validate song.nervess --format md   # song.nervess: ok (3 tracks, 3 clips, 75 notes; 0 errors, 0 warnings)
nervess diff before.nervess song.nervess    # exits 1 when they differ
nervess replay actions.jsonl -o replayed.nervess --until-seq 120
```

`diff` reads like this:

```
~ project: tempo_bpm: 100.0 -> 104.0
+ track 80 (Bass): Instrument track with synth.mono
+ clip 82 (Pattern): MIDI clip on track 80 at beat 0 (2 notes)
```

`validate` checks device kinds, parameter ranges, ids and references (clips, sends, groups,
sidechains), notes and audio files; `--strict` fails on warnings too. `replay` rebuilds the
project an [action log](action-log.md) describes, up to a seq or a time, following undo and redo.

## Devices, presets and MCP

```sh
nervess devices "tape echo" --format md     # matching instruments and effects
nervess devices --role effect --params      # every effect with every parameter
nervess presets bass --role instrument
nervess mcp --no-audio                       # MCP on stdin/stdout, as `nervess-studio --stdio`
nervess completions bash > ~/.local/share/bash-completion/completions/nervess
nervess man ./man                            # man pages
```
