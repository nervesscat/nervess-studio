# The studio protocol

What the UI (`ui/src/api/client.ts`) and other clients talk to. One process serves it all on
`127.0.0.1` (port 7340 by default, or any free port with `--port 0`; the desktop app takes 7340
when it is free, else a free port, and `--port <n>` pins it). While it runs, `studio.lock` in
the data dir is locked and holds `pid <n> on http://<addr>`, which is how a client finds it:

- the HTTP API under `/api`, JSON in and out;
- live updates on the WebSocket `/ws`;
- MCP (streamable HTTP, JSON replies) at `/mcp`, or over stdin/stdout with `--stdio`;
- the built UI (`ui/dist`) at `/`.

Every edit goes through `studio_core::Command`s, so it can be undone and is in the action log.
Things that are not edits but say something about taste (play, stop, auditions, renders,
saves) are logged as events. Errors answer `{error: "..."}` with a 4xx/5xx status:
400 malformed request, 404 missing file or track, 409 conflict (save without a path),
422 a command or file the studio rejects.
That holds for every failure under `/api`, including bodies that are not JSON (400) or not
the route's shape (422), unknown routes (404), methods a route does not take (405, with
`Allow`), bodies over the size limit (413) and a handler that fails unexpectedly (500).

`tests/protocol.rs` and `tests/live.rs` exercise all of this over real sockets.

`GET /api/health` answers `{ok: true, version, uptime_secs}`, without the token (for
supervisors and load balancers). `GET /api/server` answers what the process is: `{version, addr, auth, allowed_origins,
max_body_mb, config_file, data_dir, log_dir, log_level, plugin_paths, autosave_secs,
started_at, uptime_secs, pid, os, arch}` (never the token). `POST /api/server/log-level
{level}` changes the server log's level until the next start (`error` … `trace`; 400 for
another word) and answers `{level}`.

## Access (`src/security.rs`)

- **Token**: with `auth_token` / `auth_token_file` (config file), `--token`, `--token-file` or
  `NERVESS_STUDIO_TOKEN`, every request
  (API, `/ws`, `/mcp`, the UI) carries it as `Authorization: Bearer <token>`, `?token=<token>`
  or the `nervess_token` cookie (set by any request carrying `?token=`). Otherwise 401 with
  `WWW-Authenticate`. Binding beyond localhost (`--bind 0.0.0.0`) refuses to start without one.
- **Host**: without a token only `localhost`, `*.localhost` and loopback `Host`s are answered
  (403 otherwise), against DNS rebinding.
- **Origin / CORS**: a request with an `Origin` other than the studio's own, a loopback one or
  one in `allowed_origins` / `--allow-origin` gets 403. Allowed origins get
  `Access-Control-Allow-Origin` (with credentials, exposing `mcp-session-id`); preflights
  are answered with 204 before the token check.
- **Throttling**: 10 wrong or missing tokens from one IP within a minute get 429 with
  `Retry-After` until the minute has passed (wrong attempts are logged as warnings).
- **Headers**: answers carry `X-Content-Type-Options: nosniff`, `X-Frame-Options: DENY`,
  `Referrer-Policy: no-referrer`, and API answers `Cache-Control: no-store` (unless the route
  set its own). A page (not `/api`, `/ws`, `/mcp`) opened with `?token=` answers 303 to the same
  URL without the token, with the cookie set.
- **Body size**: bodies over `max_body_mb` / `--max-body-mb` (64 MB) get 413; sample uploads
  keep their own limit.

## Project and edits

| Request | Answer |
| --- | --- |
| `GET /api/project` | the project, plus `revision`, `can_undo`, `can_redo`, `file: {path, dirty}` |
| `POST /api/commands {commands: [Command]}` | `{outcomes: [{created: [id]}]}`; the batch is one undo step, all or nothing |
| `POST /api/undo`, `POST /api/redo` | `{undone}` / `{redone}` (booleans) |
| `GET /api/devices` | every device type (`DeviceInfo`) with `presets: [{name, tags, params}]` |
| `GET /api/actions?limit=200` | the latest action-log entries |
| `POST /api/render {from_beats?, seconds?}` | an offline render's analysis (peak, RMS, LUFS, spectrum) |
| `POST /api/event {what, detail?}` | `{ok}`; logs a taste event (`what`: 1 to 64 characters) |
| `GET /api/adjectives?device=` | `[{id, label, description, available?, steps_left?, position?}]`: the semantic macros (brighter, warmer, more_space...); with a device, whether each would move anything on it, how many steps it has left and where the device sits along it (0..1) |
| `POST /api/adjective {device \| track \| master: true, adjective, amount?, to?, children?, dry_run?}` | `{adjective, changes: [{param, name, unit, from, to}], devices: [{device, changes, at_limit}], sends: [{to, from_db, to_db}]}`; one undo step over every enabled device it reaches (on a track, more space also moves its sends to reverb and delay returns, 2 dB a step); `adjective` may be a phrase (\"a bit brighter and much wider\"); amount -3..3, default 1; `to` (0..1) moves one adjective to that position along its axis instead; `children` on a group track also reaches the tracks inside |

## Transport and live playing

The transport drives the realtime engine. On a machine with no audio device, or with
`--no-audio` / `NERVESS_STUDIO_NO_AUDIO=1`, the engine runs on a silent clock instead: the
playhead, loop and meters behave the same, nothing is heard.

| Request | Answer |
| --- | --- |
| `POST /api/transport {action: "play"\|"stop"\|"toggle"\|"seek"\|"panic", beats?}` | `{playing, position_beats}`; `seek` needs `beats`; `panic` silences every note and tail |
| `GET /api/transport` | `{playing, position_beats}` |
| `POST /api/audition {track, pitch, velocity?, on}` | `{ok}`; plays (`on: true`) or releases a note on the track's instrument now |
| `POST /api/wheels {track, bend?, mod_wheel?}` | `{ok}`; moves the track instrument's pitch wheel (`bend` -1..1, held until moved again) and/or mod wheel (`mod_wheel` 0..1) |
| `GET /api/audio` | `{host, device, sample_rate, channels, fallback, realtime, cpu_load, xruns, stalled, block_frames, output_latency_ms, buffer_size}`; `device` is null on the silent clock; `realtime` is how the audio thread is scheduled, `{realtime, policy, priority, via, error?}`; `output_latency_ms` is render-to-speaker time as the device reports it (null until it has); `buffer_size` null for the device's default; `block_frames` is the frames per callback (the buffer size), 0 before the first |
| `GET /api/audio/devices` (`?host=`) | `{devices: [name], device, buffer_size, hosts, host, sample_rate, details}`: the output devices there are now, and the device, buffer size, audio API and sample rate asked for (`--audio-device`, `--buffer-size`, `--audio-host`, `--sample-rate`, the config file or the last reopen; null: the defaults); `hosts` are the audio APIs `{id, available, default}` (`alsa`, `jack`: JACK or PipeWire's JACK); `details` each device's `{name, default, sample_rates, default_sample_rate, buffer_range}`; `?host=jack` lists another API's devices without switching |
| `GET /api/status/disk` | `{path, free_bytes, total_bytes}`: room on the drive holding the projects folder (the status bar); the byte counts are null where the platform does not say |
| `POST /api/audio {action: "reopen", silent?, device?, buffer_size?}` | closes the output and opens it again (the device asked for as it is now, or the silent clock with `silent: true`), keeping position and playback; `device` picks an output by name (`""`: the default; a missing one falls back to the default), `buffer_size` a buffer in frames (0: the device's default), both logged as `audio_output`; `host` an audio API (`""`: the platform's; an unavailable one falls back to it) and `sample_rate` in Hz (0: the device's; one it does not support falls back to its default), logged as `audio_backend`; with `remember: true` they are also written to `[audio]` in the config file (comments and other keys kept) for the next start; answers as `GET` |

When a playing device stops calling back (unplugged, taken by another program) the studio
reopens the output by itself, on the new default device or the silent clock.

## WebSocket `/ws`

Server to client only, one JSON object per text message:

- `{type: "project", project}` on connect and after every change (any client's: the UI, an
  agent over MCP, a file opened). `project` is what `GET /api/project` answers.
- `{type: "transport", playing, position_beats}` on connect, after every transport request,
  and about 30 times a second while playing.
- `{type: "meters", tracks: {"<track id>": [l, r]}, master: [l, r]}`: linear peaks
  (1.0 = 0 dBFS) with a falling ballistic, about 20 times a second while anything sounds
  (playback, auditioned notes, effect tails), then one all-zero frame. With them,
  `cpu: {devices: {"<device id>": share}, tracks: {"<track id>": share}, master: share}`:
  what each device, track and the master chain costs the audio thread, as a share of the
  block's deadline (0.031 = 3.1%), smoothed over about 0.3 s; shares under 0.05% are left out.
- Clients only ping and close; a client message over 64 KB closes the socket.
- `{type: "shutdown"}` when the studio stops (after it autosaved unsaved changes); the socket
  closes right after. The studio lets requests in flight finish for up to 5 s, then closes
  what is still open, autosaves again and logs `session_end`. Over stdio, Ctrl-C/SIGTERM or
  the end of stdin do the same autosave and `session_end`.

## Files

Relative paths resolve inside `<data>/projects`; absolute paths are used as given.

| Request | Answer |
| --- | --- |
| `GET /api/files/current` | `{path, name, dirty, revision, autosaved_at, projects_dir, recovery}` (`autosaved_at`: unix seconds of the last autosave of the unsaved changes, or null); `recovery` is a newer autosave of this project or null |
| `GET /api/files/recent`, `GET /api/files/autosaves` | `[{path, name, at}]`, newest first |
| `POST /api/files/recent/forget {path?}` | the recent list after taking `path` off it (the file stays), or after clearing it without `path` |
| `GET /api/files/backups` | the open project's backups, `[{path, name, at}]` newest first: each save keeps the version it replaces in `Backup/` next to the file (the last 10); open one with `POST /api/files/open` |
| `GET /api/files/versions` | the open project's previous versions with what each holds, `[{path, at, summary}]` newest first (`summary`: `{name, tempo_bpm, time_signature, tracks, clips, length_beats, duration_secs, thumbnail}`, null when unreadable) |
| `POST /api/files/versions/restore {path}` | opens that previous version as unsaved changes to the open file (unsaved changes are autosaved first); the file status; 404 for anything but a version of the open file |
| `GET /api/start` | the start page: `{recent: [{path, name, at, summary}]}` (`summary` as for versions; null for an unreadable file) |
| `GET /api/files/browse?dir=` | a folder for the Open and Save dialogs: `{dir, parent, entries: [{name, path, kind: "folder" or "project", bytes, modified}], places: [{name, path}]}`; default the projects folder |
| `POST /api/files/folder {path}` | makes the folder (and its parents); its listing |
| `POST /api/files/new {name?}` | the file status; unsaved changes are autosaved first |
| `POST /api/files/open {path}` | the file status |
| `POST /api/files/recover` | opens the newer autosave, keeping the file it belongs to, unsaved |
| `POST /api/files/save` | the file status; 409 when the project has no path yet |
| `GET /api/files/unsaved` | `{crashed, items}`: `crashed` is `{pid, started}` of a last session that did not stop cleanly (until dismissed) or null; `items` the autosaves newer than their file (or never saved), `[{autosave, source, name, at, saved_at, tracks, clips}]` newest first |
| `POST /api/files/unsaved/open {autosave}` | opens that autosave as unsaved changes to its `source` file; the file status |
| `POST /api/files/unsaved/discard {autosave?}` | deletes that autosave (all of them without `autosave`); the unsaved list |
| `POST /api/files/unsaved/dismiss` | forgets the crash, keeping the autosaves; the unsaved list |
| `GET /api/files/autosave-settings`, `POST` the same | `{enabled, interval_secs, idle_secs, backups_keep}`: autosave at most every `interval_secs` and `idle_secs` after the last edit (0: interval only); each save keeps `backups_keep` previous versions (0-100, 0: none); a POST changes any of them and keeps them for later sessions |
| `GET /api/files/autosave-settings`, `POST` the same | `{enabled, interval_secs, idle_secs}`: autosave at most every `interval_secs` and `idle_secs` after the last edit (0: interval only); a POST changes any of them and keeps them for later sessions |
| `POST /api/files/save-copy {path}` | writes the project to another file, leaving the open file and the unsaved mark as they were; `{path}`; 409 for the project's own file |
| `POST /api/files/revert` | opens the project's file again, dropping the changes since the last save (autosaved first); the file status; 409 while it has no file |
| `POST /api/files/save-as {path}` | the file status (`.nervess` is added when missing) |

## Audio files (media)

| Request | Answer |
| --- | --- |
| `GET /api/media` | `{base, files, missing}`: every audio file the clips and frozen tracks play, `[{source, path, exists, bytes, uses, tracks}]`, the folder relative sources resolve in and how many are missing |
| `POST /api/media/search {folders?}` | looks for the missing files by name (or the same stem with another audio extension) in `folders` and below (default: the project's folder and the one above, `<data>/projects`, `<data>/samples`, `~/Music`); `{folders, found: [{source, candidates}]}` |
| `POST /api/media/consolidate {dry_run?}` | copies every audio file from outside the project's folder into `<folder>/Audio` (distinct names) and relinks the clips to the copies, one undo step; `{copies, in_pool, missing, bytes, applied}`; 409 while the project has no file |
| `GET /api/media/unused` | `[{path, bytes}]`: files in the project's `Audio/` that neither it nor any kept version plays |
| `POST /api/media/unused/remove {paths}` | deletes those files (only those); `{freed}` bytes |
| `POST /api/media/relink {links: [{from, to}]}` | points every clip playing `from` at the file `to` (relative to the project's folder when inside it), one undo step; like `GET` |

## Import and export

| Request | Answer |
| --- | --- |
| `POST /api/import/midi` with the file as the body (`?at=&instrument=&drum_instrument=&set_tempo=`), or JSON `{path, ...}` | `{outcomes, tracks, notes, tempo_bpm, length_beats, path}`; one undo step |
| `POST /api/export/midi {path?, tracks?}` | the `.mid` file itself (`audio/midi`), or `{path}` when a path is given |
| `POST /api/import/audio` with a WAV as the body (`?name=&track=&start=&add_track=`), or JSON `{path, track?, start?, add_track?}` | `{path, seconds, sample_rate, channels, bits_per_sample}`, plus `outcomes` when placed as a clip |
| `GET /api/samples/peaks?path=&per_second=` | a sample file's waveform peaks (100 buckets a second by default, 1 to 1000); relative paths resolve next to the project's file first; cached until the file changes |
| `POST /api/export/wav {path?, mix?, stems?, tracks?, from_beats?, to_beats?, tail_seconds?, sample_rate?, bit_depth?: "16"\|"24"\|"32f", normalize_db?, master_fx?}` | `{files: [{path, track, name, analysis}]}`: the mix and/or one stem per track |

## MCP at `/mcp`

`POST /mcp` with one JSON-RPC message. `initialize` answers an `mcp-session-id` header; send
it back on later requests so the action log names the agent (its `clientInfo.name`).
Notifications answer 202. `tools/list` lists the tools; `tools/call` answers
`{content: [{type: "text", text}], structuredContent}`, with `isError: true` for a failed call.
The same tools run over stdin/stdout with `nervess-studio --stdio`; when a studio already holds
the data dir's `studio.lock` with an HTTP address, that command relays each line to its `/mcp`
instead (initialize, and again after a restart, then the call).
Inside the studio (HTTP and stdio) the transport tools (`play`, `stop`, `seek`,
`transport_status`) and the live tools drive the running engine: `get_meters` reads the
meters (peak and RMS in dBFS per track and master, and whether the master clipped since the
last call), `get_cpu` names the heaviest devices and tracks (percent of the audio deadline),
`audition {track, pitches, velocity?, seconds?}` plays notes for the human to hear
(HTTP only: over stdio there is no audio output). Both are logged as the agent's events.
