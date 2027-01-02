# Architecture in depth

[`../ARCHITECTURE.md`](../ARCHITECTURE.md) has the one-page picture. This page goes one level
down: what each crate owns, how they depend on each other, and the paths an edit, a sound and a
log entry take through them.

## Crates and dependencies

From each crate's `Cargo.toml` (`[dependencies]` only; dev-dependencies left out):

| Crate | Depends on (workspace) | Notable external crates |
| --- | --- | --- |
| `studio-core` | none | `serde`, `serde_json`, `thiserror` |
| `studio-device` | none | `serde` |
| `studio-dsp` | none | none |
| `studio-synths` | `studio-device`, `studio-dsp` | |
| `studio-fx` | `studio-device`, `studio-dsp` | |
| `studio-host` | `studio-device` | `clap-sys`, `vst3`, `libloading` |
| `studio-engine` | `studio-core`, `studio-device`, `studio-dsp`, `studio-synths`, `studio-fx`, `studio-host` | `hound`, `rtrb`, `cpal` (optional, feature `realtime`) |
| `studio-log` | `studio-core` | |
| `studio-files` | `studio-core`, `studio-engine` | `hound`, `midly` |
| `studio-mcp` | `studio-core`, `studio-device`, `studio-engine`, `studio-synths`, `studio-fx`, `studio-log` | |
| `studio-server` | `studio-core`, `studio-engine`, `studio-device`, `studio-synths`, `studio-fx`, `studio-log`, `studio-mcp`, `studio-files` | `tokio`, `axum` (binary `nervess-studio`) |
| `studio-bench` | `studio-core`, `studio-device`, `studio-synths`, `studio-fx`, `studio-engine`, `studio-dsp` | `criterion` (dev) |
| `studio-e2e` | none (everything is a dev-dependency: tests only) | `reqwest`, `tokio-tungstenite`, `proptest` |

```
studio-dsp ─┬─► studio-synths ─┐
            └─► studio-fx ─────┤
studio-device ─► studio-host ──┼─► studio-engine ─┬─► studio-files ─┐
studio-core ───────────────────┘                  ├─► studio-mcp ───┼─► studio-server
            └─► studio-log ───────────────────────┴─────────────────┘
```

Two things follow from the graph. `studio-core` knows nothing about audio, and `studio-device`
knows nothing about projects: a device is just a parameter set that renders. Everything that
joins the two (instantiating devices for a project's tracks) lives in `studio-engine`.

The workspace `Cargo.toml` turns on `serde_json`'s `float_roundtrip`, so a beat or parameter
written to JSON reads back bit-exact (projects, commands and the action log all go through
JSON). Dev builds have `debug = 0` and every dependency at `opt-level = 2`; tests build at
`opt-level = 1` because DSP is unusably slow unoptimised.

## The edit flow (`studio-core`)

`studio-core` holds the project model (`model.rs`), the commands (`command.rs`) and the session
(`session.rs`).

**Model.** `Project` has `name`, `tempo_bpm`, `time_signature`, `tracks: Vec<Track>`,
`clips: Vec<Clip>`, `master: Bus`, `loop_region`, `markers` and `next_id`. Every track, clip,
note, device and marker has an `Id` (`u64`) from `Project::alloc_id`, never reused. Time is
`Beats` (`f64`, quarter notes). A `Track` has an optional instrument `Device` and a `Bus`
(`volume_db`, `pan`, `effects: Vec<Device>`). A `Device` is `{id, kind, name, params:
BTreeMap<String, f32>, data: BTreeMap<String, String>, bypass}`: only the parameters that were
set are stored; everything else is the device's default.

**Commands.** `Command` is a serde enum tagged by `type` in snake case, so the same value is the
UI's request body, the MCP `execute` tool's input and the action log's record:

```rust
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Command {
    SetTempo { bpm: f64 },
    AddTrack { name: String, kind: TrackKind, color: Option<String>, index: Option<usize> },
    SetParam { device: Id, param: String, value: f32 },
    AddNotes { clip: Id, notes: Vec<NoteSpec> },
    // ...
}
```

`apply(&mut Project, &Command) -> Result<Outcome, CommandError>` is the one function that
changes a project. It validates (tempo 20..999, finite values, pitch ≤ 127, velocity 0..1,
`start >= 0 && length > 0`) and returns an `Outcome { created: Vec<Id> }` with the ids it
allocated. `apply` is deterministic: the same command on the same project allocates the same
ids, which the MCP `Plan` and the log replay both rely on.

**Session.** `Session` owns the project, the undo and redo stacks and an optional
`ActionSink`:

- `execute(actor, source, command)` clones the project, applies the command to the clone, and
  swaps it in on success. On error nothing changes, but an `Action::Rejected` is still logged.
- `execute_batch(actor, source, commands)` applies all of them to one clone, stops at the first
  error (logging it as rejected) and swaps in only if all succeeded: one undo step. Each command
  is then logged as its own `Action::Command`.
- `undo` / `redo` swap whole project snapshots (the undo history keeps up to 500 in `execute`).
- `note_event(actor, source, what, detail)` logs an `Action::Event` without changing anything.
- `load(project)` replaces the project (new/open) and clears history.
- `revision()` is bumped on every change, so clients can tell whether their copy is current.

`Actor` is `{kind: ActorKind::Human | Agent, name}` (`Actor::human()`, `Actor::agent(name)`);
`Source` is `Ui`, `Mcp`, `Api` or `Script`. The sink is any `ActionSink`:

```rust
pub trait ActionSink: Send {
    fn record(&mut self, actor: &Actor, source: Source, action: &Action, project: &Project);
}
```

`studio_log::ActionLog` is the real sink; tests use `Vec<(Actor, Source, Action)>`, which
implements it too.

## The action log (`studio-log`)

`ActionLog::open(path)` appends one JSON line per action to `actions.jsonl` in the data dir. An
`Entry` is the `Action` flattened together with `seq` (from 1, continued across restarts),
`at_ms`, `actor`, `source`, and the project's `name` and `tempo_bpm` at the time. The log
rotates past `DEFAULT_CAP_BYTES` (32 MiB) to `actions.1.jsonl` .. `actions.3.jsonl`
(`ROTATED_KEPT`). `read_all(path)` reads one file, `read_all_rotated(path)` all of them, oldest
first.

On top of the raw entries:

- **`query`**: a `Filter` (actor kind and name, source, action names, command types by serde
  tag, event kinds, time window, `DeviceRef` by id or kind or namespace, project, limit) and
  `query(entries, &filter)`; `sessions(entries, gap_ms)` splits the log into `SessionSpan`s at
  idle gaps (`DEFAULT_SESSION_GAP_MS`, 30 minutes).
- **`replay`**: `Replay` re-applies each logged command with `studio_core::apply` to a shadow
  project, so every entry can be read in context (what kind a device id was, what value a
  parameter had before). It resets on events carrying a full project (`SNAPSHOT_EVENTS`:
  `session_start`, `project_loaded`) and counts commands it could not reproduce as `drift`.
- **`taste`**: `TasteProfile::build(entries)` replays the log once and learns device lives
  (kept, removed, undone; where parameters settled), the final state of each project (tempos,
  keys, note ranges, mix), and the fate of every agent edit (`Fate::Kept`, `Adjusted`,
  `Reverted`, `Undone`, `Withdrawn`). `agent_edit_fates` gives the per-step list. Evidence is
  weighted by `Recency` (half-life `RECENCY_HALF_LIFE_MS`, 30 days).
- **`taste_md`**: `to_markdown(&profile)`, `device_markdown`, `role_markdown`: the same as short
  text an agent reads at the start of a session.

The server logs `session_start` (with the full project) when it opens and `session_end` when it
shuts down, and `Studio::load` logs `project_loaded`, so a replay always starts from a known
state.

## The engine (`studio-engine`)

`device_infos()` lists every device the engine can instantiate: `studio_synths::infos()`, then
`studio_fx::infos()`, then `studio_host::infos()` (scanned plugins). `device_info(kind)` finds one.

**Renderer and Syncer** (`renderer.rs`). The work is split so the audio thread never allocates:

- `Syncer::prepare(&project) -> Prepared` runs off the audio thread. It diffs the project
  against what the renderer already holds, creates new device instances (`studio_synths::create`,
  `studio_fx::create`, or `studio_host::create_instrument` / `create_effect` for `clap:`/`vst3:`
  kinds), pre-sizes everything, and lists only the parameter changes.
- `Renderer::apply(prepared) -> Garbage` (audio thread) moves kept devices into the prepared
  maps, applies parameter changes and the tempo, and swaps the project snapshot. What it let go
  of comes back as `Garbage`, to be dropped off the audio thread.
- `Renderer::render_block(start_beats, left, right)` renders up to `BLOCK` (256) frames with
  sample-accurate note on/off, per-track chains, constant-power pan, mute/solo, the master
  chain and per-track and master `Level`s. `render_idle` runs devices with the transport
  stopped (tails, live notes). Every block holds a `studio_dsp::FlushDenormals` guard.

**Offline render** (`lib.rs`). `render(&project, sample_rate, from_beats, seconds) -> Stereo`
drives the same renderer block by block. `seconds: None` renders to the end of the last clip plus
a two-second tail; lengths are capped at `MAX_RENDER_SECONDS` (an hour). `wav::write` /
`wav::read` move `Stereo` to and from 32-bit float WAV.

**Realtime** (`realtime.rs`). `channel(sample_rate)` returns a connected `Controller` (control
side) and `Processor` (audio side) that talk over lock-free `rtrb` rings: the controller sends
`Prepared` updates and transport messages (play, stop, seek, panic, live notes), the processor
applies them between blocks and sends `Garbage` back. `Controller::poll` drops returned garbage.
Transport position, CPU load, xruns and meters are atomics read through a `Monitor`
(`transport() -> TransportState`, `meters()`). `Processor::process(out, channels)` is what an
audio callback calls. `output.rs` (feature `realtime`, cpal) wraps it as `AudioEngine::start()`.

**Meters** (`meters.rs`). `Meters` is lock-free per-track and master peak/RMS with a meter
ballistic (instant attack, exponential fall), read as a `MeterFrame` or `MeterLevels`.

**Analysis** (`analysis.rs`). What agents use in place of ears: `analyze(&Stereo) -> Analysis`
(peak, RMS, clipped samples, an RMS envelope per 100 ms, stereo correlation, integrated
loudness), `spectrum_bands` over the six `BANDS`, `dominant_bands`, `loudness_lufs`
(BS.1770-4, gated). See [`../agents/render-and-measure.md`](../agents/render-and-measure.md).

## The server (`studio-server`)

The `nervess-studio` binary (`main.rs`) is `run(&Options::from_args(..), |_| {}, shutdown_signal())`.
Options: `--port <n>` (default 7340; 0 picks a free port), `--data <dir>` (default
`default_data_dir()`: `$XDG_DATA_HOME/nervess-studio` or `~/.local/share/nervess-studio` on
Linux, `~/Library/Application Support/nervess-studio` on macOS, `%APPDATA%\nervess-studio` on
Windows), `--project <file>`, `--ui <dir>`, `--stdio`.

- `open_studio` opens the data dir and `ActionLog`, loads `--project` if given, and logs
  `session_start`. `start` binds 127.0.0.1, spawns the transport ticker and the autosave loop
  (every 60 s when dirty) and serves `routes::app`. `Running::shutdown` autosaves and logs
  `session_end`.
- `state.rs`: `AppState` holds `Arc<Mutex<Studio>>` (the `Session`, data dir, MCP client names,
  file path and saved/autosaved revisions) plus the transport and two broadcast channels:
  `changes` (a new revision: each socket then sends the whole project) and `live` (transport and
  meter messages). Routes call `st.changed()` after any edit.
- `routes/`: one module per area, each with a `router()`, merged in `routes::app`:
  `project` (`/api/project`, `/api/commands`, `/api/undo`, `/api/redo`, `/api/devices`,
  `/api/actions`, `/api/render`, `/api/event`), `transport` (`/api/transport`), `files`
  (`/api/files/{current,recent,autosaves,new,open,recover,save,save-as}`), `midi`
  (`/api/import/midi`, `/api/export/midi`), `samples` (`/api/import/audio`), `bounce`
  (`/api/export/wav`), `ws` (`/ws`), `mcp` (`/mcp`) and `ui` (serves `ui/dist` as the fallback).
  Failures answer `{error}` via `routes::error`. UI edits arrive at `/api/commands` and run as
  `execute_batch(&Actor::human(), Source::Ui, ..)`; requests in a row with the same `gesture`
  join one undo step (the UI's `oneStep()`, for an edit that needs the ids it just created).
- `routes/ws.rs`: on connect a socket gets `{type:"project", project}` and the transport state,
  then the project again after every change, plus `{type:"transport"}` and `{type:"meters"}`
  as they come.
- `transport.rs`: play/stop/seek/panic, driving `studio-engine`'s realtime `Controller`; the
  playhead and meters the sockets stream are read back from its monitor. With no audio device
  (or `--no-audio`) a clock thread runs the same processor at real-time pace and discards the
  samples. Every project change syncs the engine. Play/stop changes are logged as `play`/`stop`
  events.
- `routes/mcp.rs`: MCP over streamable HTTP at `POST /mcp`. Each `initialize` gets an
  `mcp-session-id` header; later requests with it are logged under that client's name.
- `stdio.rs`: MCP on stdin/stdout, one JSON-RPC message per line, for `--stdio`. This runs
  instead of the HTTP server, with its own session.

## MCP (`studio-mcp`)

Transport-agnostic: `handle(&mut Ctx, &Value) -> Option<Value>` takes one JSON-RPC message and
returns the reply (`None` for notifications). `Ctx` is `{session: &mut Session, actor: Actor,
data_dir: PathBuf}`; `initialize` sets `ctx.actor` to `Actor::agent(clientInfo.name)` and returns
`guide::INSTRUCTIONS`. Methods: `initialize`, `ping`, `tools/list`, `tools/call`,
`resources/list`, `resources/templates/list`, `resources/read`, `prompts/list`, `prompts/get`.

- `Tool { name, description, input_schema: fn() -> Value, call: ToolFn }` with
  `ToolFn = fn(&mut Ctx, &Value) -> Result<Value, String>`. A tool's `Ok` value is returned as
  `structuredContent` plus pretty JSON text; `Err` as text with `isError: true`.
- `tools/`: one module per area (`project`, `describe`, `tracks`, `clips`, `notes`, `music`,
  `devices`, `mixer`, `render`, `analysis`, `log`, `taste`), each with `pub fn tools() ->
  Vec<Tool>`, collected by `tools::all()`.
- `resources.rs`: `Resource { uri, name, description, mime_type, read }`; `studio://project` and
  `studio://devices`. `prompts.rs`: `Prompt { name, description, arguments, render }`;
  `prompts::all()` is empty for now.
- `args.rs`: argument readers with errors an agent can act on (`f64`, `opt_f64`, `str`,
  `opt_str`, `opt_bool`, `bool_or`, `opt`, `req`, `in_range`...).
- `resolve.rs`: tracks, clips and devices by id or name (`track_arg`, `clip_arg`,
  `device_arg`), including device paths like `"Bass/Delay"` and `"master/Limiter"`.
- `plan.rs`: `Plan` builds several commands into one undo step, applying each to a scratch copy
  so created ids are known before commit; `run(ctx, commands)` and `reply(ctx, value)` (adds the
  new `revision`).
- `catalog.rs`: device search (`resolve_kind`, `search`, `presets`, `preset`, `preset_params`).
- `notation.rs`, `pitch.rs`, `theory/`: note text and step grids, note names, scales, chords,
  progressions, rhythms, bass lines and arpeggios.
- `testing.rs` (tests only): `Studio`, a fresh session driven through `handle` like a client.

See [adding-an-mcp-tool.md](adding-an-mcp-tool.md) and the agent guide in
[`../agents/`](../agents/README.md).

## Files (`studio-files`)

No HTTP here; the server's routes call into it.

- `project`: documents as `{"format": "nervess-studio", "version": N, "project": {...}}`
  (`save`, `open`, `to_json`, `from_json`, migrating older versions and refusing newer ones),
  autosave (`autosave`, `autosaves`, `recovery`) and recent projects (`recent`, `add_recent`).
- `midi`: `import` returns the `Command`s that add a MIDI file's tracks, clips and notes (built
  against a scratch copy so the ids line up when run as one `execute_batch`); `export` writes
  the project or some tracks.
- `samples`: WAV files copied into `<data>/samples`, named by content (`import`, `probe`).
- `bounce`: the mix or per-track stems to WAV through the offline renderer.
- `write_atomic` writes files without leaving half-written ones.

## Plugin hosting (`studio-host`)

CLAP, VST3 and LV2 plugins as studio devices. `scan` finds `.clap` files, `.vst3` bundles and
`.lv2` bundles on the per-OS `search_paths` and describes the plugins in them, with a cache keyed
by file modification time (`load_or_scan`). Every plugin becomes a kind `clap:<plugin id>`,
`vst3:<class id>` or `lv2:<plugin URI>`
(`parse_kind`, `is_hosted_kind`) with a `DeviceInfo` built from its `PluginDesc` by `leak_info`
(leaked once per kind, since device infos are `&'static`). `infos()`, `info(kind)`,
`plugins()`, `rescan()` and `load_error(kind)` serve the engine; `create_instrument` /
`create_effect` load and activate one. `state`: a plugin's opaque state is kept base64-encoded
in the device's `data` under `STATE_KEY` (`"plugin_state"`) and `CONTROLLER_STATE_KEY`, so it
is saved, undone and replayed like any edit (via `Instrument::take_data` / `set_data`). The
`clap` and `vst3` modules each have a `fake` plugin so tests run without plugin files, and two
in-tree plugin crates are real shared libraries the tests build and load: `studio-clap-test`
(gain with latency and tail; a sine with per-note modulation, note expressions and the
thread pool) and `studio-lv2-test` (a bundle: gain with an enumeration, latency and sidechain;
a sine whose pitches come from the worker and whose transposition is state).

`lv2` needs no lilv: `lv2/ttl.rs` is a small Turtle reader (indexed by subject and object, so
32 MB bundles read in about a second) and `lv2.rs` turns a bundle into plugin descriptions,
ports, params (by port symbol) and presets (`pset:Preset`, plus user presets from the user's
LV2 folder, `lv2/user_presets.rs`). Instances get urid map/unmap, options, bounded block length
and a worker (`lv2/worker.rs`: lock-free rings to the control side's idle); MIDI goes into the
first MIDI atom input, state through `state:interface` with URIs as keys. A plugin requiring
anything else is left out of the scan with the reason.

## The UI (`ui/`)

React 19, TypeScript, Vite, zustand. It talks to the studio only through `/api` and `/ws`
(`pnpm dev` proxies `/api`, `/ws` and `/mcp` to `STUDIO_URL`, default `http://127.0.0.1:7340`).

- `src/api/types.ts` mirrors `studio-core` and `studio-device`: `Project`, `Track`, `Bus`,
  `Device`, `Clip`, `ClipContent`, `Note`, `NoteSpec`, `Marker`, `ParamInfo`, `DeviceInfo`,
  `Unit`, `ActionEntry`, and the server's message types. `Command` is deliberately loose:
  `{ type: string; [field: string]: unknown }`.
- `src/api/client.ts`: `api` (`project`, `execute`, `undo`, `redo`, `devices`, `actions`,
  `transport`, `event`, `files.*`, `importMidi`, `importAudio`, `exportMidi`, `exportWav`) and
  `subscribe(handlers)`, the `/ws` connection with reconnect. Meter frames bypass React state:
  they land in the `meters` object for widgets to read from `requestAnimationFrame`.
- `src/store.ts`: `useStudio`, the zustand store: the project (replaced whole on every `project`
  message), devices, selection (`selectedTrack`, `selectedClip`, `selectedDevice`,
  `selectedClips`), transport, layout (`UiState`, persisted in localStorage), and actions.
  `run(...commands)` is how panels edit (one undo step; the new project arrives over the
  socket); `note(what, detail)` logs a taste event.
- `src/layout/`: `Shell` (transport, browser, playlist over the bottom editor tabs, action log,
  status bar), `BottomArea` with its `TABS`, `SidePane`, `Splitter`, `CommandPalette`,
  `HelpOverlay`, layout presets.
- `src/shortcuts/`: one registry (`registerShortcuts`, `useShortcuts`), scoped by the
  `data-scope` of the focused area.
- `src/panels/<Panel>/`: `Transport`, `Browser`, `Playlist`, `PianoRoll`, `Mixer`, `DeviceRack`,
  `ActionLog`. `src/components/`: shared widgets (`Knob`, `Fader`, `ParamControl`, `Meter`...).

See [adding-a-panel.md](adding-a-panel.md).
