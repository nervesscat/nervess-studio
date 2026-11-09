# `nervess`: the studio from the command line

`cargo install --path crates/studio-cli` (or `cargo run -p studio-cli --`). Results go to stdout
as JSON (most commands also take `--format md`); messages and errors go to stderr, and a
failure exits with 1.

| Command | What it does |
|---|---|
| `nervess new song.nervess [--name N] [--tempo 128] [--template House]` | A project file: empty, or from a built-in genre starter or a saved template. |
| `nervess recover [--save N [-o file]] [--discard N] [--data DIR]` | The unsaved work a studio left (after a crash, or a quit without saving): lists it; `--save` writes one to its file (or `-o`), `--discard` deletes one. For when the studio itself will not start. |
| `nervess templates [--genre G]` | The templates `new --template` starts from. |
| `nervess run song.nervess cmds.json [--new] [--dry-run] [-o out] [--agent name] [--log actions.jsonl]` | Runs `studio_core::Command`s (a JSON array, `{"commands": [...]}`, one command, or JSON lines; `-` reads stdin) as one undo step, then saves. `"$N"` is the first id command `N` created, `"$N.M"` its `M`th. A failing command fails the whole run and saves nothing; `--keep-going` runs each as its own step instead, reports each result and exits 1 if any failed. |
| `nervess render song.nervess [more.nervess ...] [-o mix.flac \| --out-dir renders/] [--watch] [--lufs -14 [--ceiling -1]] [--section Chorus \| --loop \| --split-sections] [--bits 16\|24\|32f] [--rate 48000] [--from B] [--to B] [--tail S] [--stems] [--no-mix] [--track Bass] [--stems-dry-master] [--normalize -1]` | Mix and stems to WAV or FLAC (by extension or `--format`). Stems go to `<out> stems/NN <track>.<ext>`. |
| `nervess play song.nervess [--from B] [--to B] [--section Chorus] [--loop] [--seconds S]` | Plays on the default audio device with a position and peak line; stops at the end or loops. |
| `nervess render … [--title T] [--artist A] [--album B] [--comment C] [--no-tags]` | Tags every file it writes: FLAC Vorbis comments (TITLE, ARTIST, ALBUM, COMMENT, BPM, TRACKNUMBER for sections) and a WAV LIST/INFO chunk; stems are titled "<title> - <track>". The artist defaults to the project's own (project info). |
| `nervess analyze mix.wav [stems/] [--lufs -14 [--tolerance 1]] [--max-true-peak -1] [--no-clip] [--sections] [--envelope]` | Integrated, momentary-max and short-term-max loudness, loudness range, sample and true peak, PLR, RMS, clipping, stereo correlation, a six-band spectrum. Takes WAV, FLAC, folders of them, or a project (rendered first); several files give a table with `--format md`. The checks make it a delivery gate: any failure exits 1. `--sections` measures each marker section of a project against the song; `--envelope` adds short-term loudness per second; `--tracks` measures each track alone against the mix. |
| `nervess convert in.wav out.flac [--rate 44100] [--bits 16] [--gain dB] [--normalize dBFS] [--mono] [--trim [-60]]` | Audio files between WAV and FLAC, bit depths (TPDF dither to 16) and sample rates (windowed-sinc resampler); `--trim` cuts silence from both ends with short fades. |
| `nervess tempo loop.wav [more.wav stems/ song.nervess] [--min 70] [--max 180]` | The tempo of audio, from the audio: BPM, confidence, alternatives (half/double) and the length in bars. |
| `nervess compare a.wav b.wav` | B against A: loudness, true peak, range, width and tonal balance per band, with the differences that matter in plain sentences. |
| `nervess image mix.wav [-o wave.png] [--spectrogram] [--width 1600] [--height 400]` | A PNG waveform (per channel, peak and RMS, clipping in red) or log-frequency spectrogram of a WAV, FLAC or project. |
| `nervess stems stems/ -o song.nervess [--tempo 120] [--name N]` | A folder of stems (WAV or FLAC) into a new project: one audio track per file, numbering dropped from the names, FLAC decoded to WAV next to the project. |
| `nervess devices [query] [--role instrument\|effect] [--params \| --kinds]` | The device catalogue, from the devices' own `DeviceInfo`. |
| `nervess ls [folder] [--uses fx.hall] [--depth 4]` | The projects under a folder: name, tempo, length, tracks and devices used, filtered by a device kind or namespace; unreadable files listed. |
| `nervess preset dx "E.Piano"` | One preset in full: every parameter in its unit, marked where it moves from the default. |
| `nervess presets [query] [--role ...] [--tag bass]` | Factory presets with their full parameter values; `--tag` (repeatable) finds them by what they are, across devices. |
| `nervess export-midi song.nervess [-o song.mid] [--track Bass] [--split]` | The project's MIDI clips to a standard MIDI file: all of them, chosen tracks, or one file per track. |
| `nervess midi in.mid [--info] [-o song.nervess] [--into existing.nervess] [--instrument synth.fm4] [--drums synth.drums] [--at B]` | A standard MIDI file to a project; `--info` only shows its parts (notes, pitch range, instrument), tempo and length. |
| `nervess validate a.nervess b.nervess [--strict]` | Device kinds, parameter ranges, ids, references (clips, sends, groups, sidechains), notes, audio files. Exits 1 on errors (or warnings, with `--strict`). `--fix [-o out]` repairs what commands can (parameters clamped, clips on missing tracks and stray sends removed) as one undo step and saves. |
| `nervess diff a.nervess b.nervess [--format json] [--stat]` | What changed, by id: project settings, tracks, devices and parameters, mixer, clips, notes, markers. Exits 1 when they differ. |
| `nervess collect song.nervess -o folder/ [--allow-missing]` | The project and every audio file it plays in one folder: files copied to `samples/` (same names numbered) and the clips relinked with the `relink_audio` command. |
| `nervess replay actions.jsonl -o song.nervess [--until-seq N] [--until-ms T] [--last-session] [--rotated]` | Rebuilds the project an action log describes, up to a point (undo and redo followed), and reports steps, undone steps and drift. |
| `nervess log show|sessions|taste actions.jsonl [--actor agent] [--agent name] [--type set_param] [--event play] [--limit N]` | Reads an action log: filtered entries as lines or JSON, its sessions as a table, and the taste profile agents learn from. |
| `nervess info song.nervess` | Tempo, length, tracks, devices and clips at a glance, with the sections (bar, length, start time) and totals. |
| `nervess call song.nervess create_track '{"instrument": "fm4", "notes": "C4:1 E4:1"}' [--new] [--dry-run] [--batch calls.json]` | Runs any of the studio's MCP tools on a project file, without a server, and saves it when the tool changed it. |
| `nervess tools [query] [--format md \| --names]` | The MCP tools with their argument schemas. |
| `nervess completions bash|zsh|fish|powershell`, `nervess man [dir]` | Shell completions on stdout; man pages (`nervess.1` and one per subcommand). |
| `nervess serve [--port 7340] [--project song.nervess] [--data dir] [--ui dir] [--no-audio]` | The studio server (HTTP API, live updates, MCP over HTTP), the same as `nervess-studio`. |
| `nervess doctor [--no-audio] [--format json]` | What this install sees: version, data folder and action log, audio output, plugin folders, the UI build, devices and MCP tools, with problems listed. |
| `nervess mcp-config [--for json\|claude] [--install] [--name N] [--no-audio] [--data dir]` | How to register `nervess mcp` with an MCP client: an `mcpServers` entry, or a `claude mcp add` line, with this binary's full path. `--install` runs that `claude mcp add --scope user` itself (every project sees the studio), or says what to run when the `claude` CLI is not on PATH. |
| `nervess mcp [--data dir] [--project file] [--no-audio]` | The MCP server on stdin/stdout, the same as `nervess-studio --stdio`. |

Example: a script an agent can write without knowing ids in advance.

```json
[
  {"type": "add_track", "name": "Bass", "kind": "instrument"},
  {"type": "set_instrument", "track": "$0", "kind": "synth.mono"},
  {"type": "add_midi_clip", "track": "$0", "start": 0, "length": 4},
  {"type": "add_notes", "clip": "$2", "notes": [{"pitch": 36, "start": 0, "length": 1}]}
]
```
