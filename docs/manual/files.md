# Files

Everything the studio reads and writes lives on the machine running the studio. Relative paths
(in dialogs and in the HTTP API) are resolved against `<data dir>/projects/`; absolute paths
are used as they are. See [the data dir](getting-started.md#the-data-dir).

## Projects

A project file (`.nervess`) is JSON:
`{"format": "nervess-studio", "version": 1, "saved_with": "nervess-studio 0.1.0", "project": {…}}`
(`saved_with`: the build that wrote it). Files from older versions are migrated when opened; a
file written by a newer build is refused rather than half-read, and the message says which
build wrote it. Saves
are atomic (written to a temporary file, then renamed). `.nervess` is added when a name has no
extension.

| Action | UI | What happens |
| --- | --- | --- |
| New | File → New project (Ctrl+N or Ctrl+Alt+N; browsers often keep Ctrl+N) | With unsaved changes it asks whether to save them first, as opening another song does; then an empty *Untitled* project (120 BPM, 4/4) replaces it. |
| Open | File → Open… (Ctrl+O) | Dialog with **Recent** and **Autosaves** (click to pick, double-click to open) and a **Path** field. |
| Open recent | File menu, **Recent** (last 8) | Unsaved changes of the current project can be saved first; without saving they stay in its autosave. |
| Save | File → Save (Ctrl+S) | Writes to the project's file; with no file yet, opens Save as. |
| Save as | File → Save as… (Ctrl+Shift+S) | A name (saved in the projects folder) or a full path. |
| Rename | Double-click the name in the transport bar | Changes the project name (an undoable edit), not the file name. |
| Open at start | `--project <file>` | See [Getting started](getting-started.md#run-the-studio). |

Opening or creating a project clears undo history. Ctrl+O, Ctrl+S and Ctrl+Shift+S work even
while typing in a text field. The window title and the transport bar show `●` while there are
unsaved changes.

**Recent projects**: the last 10 opened or saved, newest first; files that no longer exist are
left out (`<data dir>/recent.json`).

### Autosave and recovery

- Every 60 seconds, if the project changed since the last save and the last autosave, it is
  written to `<data dir>/autosave/<file name or project name>.nervess`.
- The current project is also autosaved before New or Open replaces it, and when the studio
  shuts down.
- `GET /api/files/current` reports a `recovery` entry when an autosave is newer than the saved
  file, and `POST /api/files/recover` loads it (marked unsaved). The UI has no recover button
  yet; to recover by hand, open the autosave from the **Autosaves** list in the Open dialog,
  then **Save as** to put it back where it belongs (otherwise Save writes into the autosave
  folder).

## MIDI import

UI: File → **Import MIDI, audio or DAWproject…** (Ctrl+I) picks `.mid`/`.midi` files (and WAVs), placed
at the bar under the playhead; or drop `.mid` files on the playlist, placed at the bar under
the pointer. Each file is one undo step.

- One new instrument track per MIDI track and channel, with its notes as clips.
- Instrument: `synth.poly` (else the first registered synth). Tracks on the General MIDI drum
  channel (10) get `synth.drums`.
- The file's tempo and time signature are taken when importing at beat 0 into a project with no
  clips.
- Logged as normal edits plus a `midi_import` event.

## MIDI export

UI: File → **Export MIDI** downloads `<project>.mid` through the browser.

A standard MIDI file, format 1, 480 ticks per beat: a conductor track with tempo and time
signature, then one track per instrument track with its notes. Notes running past their clip's
end are cut at it.

## Export audio

UI: File → **Export audio…** (Ctrl+Shift+E).

| Option | Choices |
| --- | --- |
| Render | **Mix**, **Stems**, **Mix + stems** or **Sections**. Stems have a track checklist (groups with their tracks indented, returns included); **Default** is every top-level unmuted track and the returns. Stems can go through the master chain and keep the mix's gain so they sum back to it. **Sections** writes one file per marker, each up to the next marker; the range does not apply. |
| Range | **Song** (to the end of the last clip), **Loop** (when a loop region is set) or **Selection** (from/to beats, starting at the selected clips' span), plus a tail in seconds. |
| Format | What the studio can write (`GET /api/export/formats`): bit depth for PCM formats, bitrate for lossy ones; 44.1 to 192 kHz; dither (none, TPDF, noise-shaped) at 16 and 24 bit; stereo or mono. |
| Normalise | Off, peak to a dB level, or loudness to a LUFS target (presets: Spotify −14, Apple −16, broadcast −23) with a true-peak ceiling and an optional limiter. |
| Tags | Title (the project's name), artist, album, ISRC (checked for its `CC-XXX-YY-NNNNN` shape), a cover image path on the studio's machine; more under **More tags…**. |
| File / Folder | A file or folder for a mix, a folder for stems; empty: the studio's default under its data dir. |

The export runs as a job on the studio: the dialog shows its stage, which file of how many,
and a progress bar with **Cancel**. Closing the dialog leaves it running; reopening finds it.
When it is done the dialog shows each file and, for the one picked (the mix first), its
loudness: integrated, short-term and momentary max, loudness range, true and sample peak, peak to
loudness (rest on a figure to see what it says), **Copy path** for the file, a short-term loudness curve, and how each streaming platform would turn it up or down (flagged
when its true peak would go over the platform's ceiling). The last options are remembered;
in another song the folder is kept but not the file name, so one song never replaces the other.

Audio clips render with their offset, gain and fades, resampled to the render's rate.

## Missing audio files

When a song opens and a recording or sample it plays is not where it was, a window lists what is
missing and looks for it by name in the song's folder, the studio's folders and your Music folder.
**Use the file found** takes what it found (one undo step). To look elsewhere, choose a folder and
press **Look here**. Close it and the clip says *File missing*; **Find it…** in the clip editor, or
File → Audio files…, opens the window again.

## Audio import

UI: File → Import MIDI, audio or DAWproject… (Ctrl+I) with `.wav` files, or drop `.wav` files on the
playlist.

- The file is copied into `<data dir>/samples/<name>-<content hash>.wav`; importing the same
  file again reuses the copy. Up to 512 MB; it must be a WAV the studio can read.
- It becomes an audio clip as long as the sample (at the current tempo): on the selected (menu)
  or pointed-at (drop) track if that is an audio track, else on a new audio track named after
  the file. From the menu it starts at the playhead's bar; dropped, at the snap point under the
  pointer.
- Logged as an edit plus an `audio_import` event.

## HTTP endpoints

All under the studio's address (default `http://127.0.0.1:7340`). JSON in and out; failures
answer `{"error": "…"}` with a 4xx/5xx status. Edits made through `/api` are logged as the
human with source `ui`.

| Method, path | Body | Reply |
| --- | --- | --- |
| `GET /api/files/current` | — | `{path, name, dirty, revision, projects_dir, recovery}` |
| `GET /api/files/recent` | — | `[{path, name, at}]`, newest first |
| `GET /api/files/autosaves` | — | `[{path, name, at}]`, newest first |
| `POST /api/files/new` | `{name?}` | file status |
| `POST /api/files/open` | `{path}` | file status (404 if missing, 422 if not a project) |
| `POST /api/files/save` | — | file status; 409 when the project has no file yet |
| `POST /api/files/save-as` | `{path}` | file status |
| `POST /api/files/recover` | — | file status; 404 when there is no newer autosave |
| `POST /api/import/midi` | raw MIDI bytes with query `at`, `instrument`, `drum_instrument`, `set_tempo`; or JSON `{path, …same options}` to read a file on the studio's disk | `{tracks, notes, tempo_bpm, length_beats, path, outcomes}` |
| `POST /api/export/midi` | `{path?, tracks?: [id]}` | without `path`: the `.mid` file as a download; with it: writes it (adds `.mid`) and returns `{path}` |
| `POST /api/export/wav` | `{path?, sample_rate, bit_depth: "16"\|"24"\|"32f", from_beats, to_beats?, tail_seconds, mix, stems, tracks?, master_fx, normalize_db?}` (all optional; defaults 48 kHz, 32-bit float, mix only) | `{files: [{path, track, name, analysis}]}`; without `path`, writes `<data dir>/bounces/<project>.wav` |
| `POST /api/import/audio` | raw WAV bytes with query `name`, `track`, `start`, `add_track`; or JSON `{path, name?, track?, start?, add_track?}` | `{path, seconds, sample_rate, channels, bits_per_sample, outcomes?}`; placed as a clip only with `track` (an audio track) or `add_track: true` |
| `GET /api/project` | — | the project, with `revision`, `can_undo`, `can_redo`, `file` |
| `POST /api/commands` | `{commands: [Command]}` | `{outcomes}`; one undo step; 422 if refused |
| `POST /api/undo`, `/api/redo` | — | `{undone}` / `{redone}` |
| `GET /api/devices` | — | every device's description with its presets |
| `GET /api/actions?limit=n` | — | the last `n` log entries (default 200) |
| `POST /api/render` | `{from_beats?, seconds?}` | level and loudness analysis of an offline render (nothing is written) |
| `POST /api/event` | `{what, detail?}` | logs a taste event |
| `GET /api/transport`, `POST /api/transport` | `{action: "play"\|"stop"\|"toggle"\|"seek", beats?}` | `{playing, position_beats}` |
| `GET /ws` | WebSocket | pushes `project`, `transport` and `meters` messages |
| `POST /mcp` | MCP JSON-RPC | see [Agents](mcp.md) |
