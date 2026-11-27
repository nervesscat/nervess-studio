# Architecture

```
            ┌────────────── nervess-studio (studio-server) ──────────────┐
  UI ──HTTP /api, WS /ws──►│  Session (studio-core)  ──►  ActionLog (studio-log)  │
  agents ──MCP /mcp, stdio─►│    project + undo/redo      actions.jsonl            │
                           │        │                                            │
                           │        ▼                                            │
                           │  Renderer (studio-engine) ─► offline WAV / analysis │
                           │    devices: studio-synths, studio-fx (studio-device)│
                           │    plugin hosts (studio-host), realtime (cpal)      │
                           └─────────────────────────────────────────────────────┘
```

## Crates

| Crate | What it is |
| --- | --- |
| `studio-core` | Project model (tracks, clips, notes, devices, buses), `Command` + `apply`, `Session` (atomic execute, batches, undo/redo, action sink). No audio. |
| `studio-device` | The `Instrument` / `Effect` traits and self-description (`DeviceInfo`, `ParamInfo`, `Preset`). |
| `studio-dsp` | DSP building blocks: oscillators, filters, envelopes, ... |
| `studio-synths` | Built-in instruments + `REGISTRY`. |
| `studio-fx` | Built-in effects + `REGISTRY`. |
| `studio-engine` | `Renderer` (device instances, block rendering with sample-accurate notes, mixer, peaks) and `Syncer` (diffs the project off the audio thread into a `Prepared` update the renderer applies without allocating), offline `render`, `analysis`, `wav`. |
| `studio-host` | Plugin hosting: CLAP, VST3 and LV2 scan (with a cache), load, activate, notes, parameters, saved plugin state. Hosted devices register as `clap:<id>` / `vst3:<id>` / `lv2:<uri>`. |
| `studio-files` | Project documents (save/open with a format version, autosave, recent projects), MIDI import/export, WAV bounce, sample import. |
| `studio-io` | Live input and recording: MIDI ports (midir) and audio inputs (cpal) behind traits with fakes, live notes to the armed tracks, MIDI learn, MIDI/audio recording, the metronome and input monitoring (the engine's live hook). |
| `studio-soundbank` | The soundbank library (SF2, SFZ, WAV folders) with licences and attribution, the vetted catalog, safe explicit downloads, the discovery scraper (candidates from public sources, licences classified), and the status of the banks a project links. See [`developer/soundbanks.md`](developer/soundbanks.md). |
| `studio-soundbank-plugin` | `Nervess Soundbank`: one shared library exporting a CLAP and a VST3 instrument that browses the library, downloads a bank on request and plays it through the multisampler. |
| `studio-log` | The action log: JSONL, one entry per action with actor and source. |
| `studio-mcp` | MCP over JSON-RPC: `handle(ctx, msg)`, tools per area under `tools/`. |
| `studio-server` | The `nervess-studio` binary: HTTP API, WebSocket updates, MCP over HTTP and stdio. |
| `studio-cli` | The `nervess` binary: render, `run` commands and `call` MCP tools on project files, analyse, convert, image, validate, diff, replay and read the action log, `mcp` over stdio. Edits go through `Session` like everywhere else. |
| `studio-bench` | Stress project, budget report, criterion benches and a real-time-safety test (see `PERFORMANCE.md`). |
| `studio-e2e` | Cross-cutting tests across crates, e.g. a server smoke test. |
| `ui/` | React + TypeScript + Vite. Talks to the server only through `/api` and `/ws`. |

## Flows

- **Edit**: UI or agent → `Command`(s) → `Session::execute_batch` (applied to a copy, swapped in
  on success, one undo step) → action log → WebSocket broadcast of the new project → UI.
- **Listen (agent)**: `render_and_analyze` renders offline and measures levels and loudness over
  time; agents cannot hear, so analysis is how they check their work.
- **Taste**: the action log keeps who did what. `read_actions` exposes it; planned tools
  summarise it into preferences (devices and presets the human keeps, parameter ranges they
  settle on, agent edits they undo).

## Live input and recording (`studio-io`)

- **`Live`** is the hub the server holds (cheap to clone). It is built from a `LiveConfig`: the
  ports (`MidiInputs`, `AudioInputs`: `system_ports()` gives midir/cpal with the `hardware`
  feature, nothing without; `fake::{FakeMidi, FakeAudio}` in tests), a `NoteSink` (the realtime
  engine's controller), a `Clock` (where the transport is now), device descriptions and the
  folder recordings go in. Call `set_project` after every change.
- **Live never edits the project.** What it wants comes back as commands: a mapped controller
  moved → `LiveEvent::Control { command, gesture }` on its event channel, run with
  `Session::execute_gesture` so a knob sweep is one undo step; MIDI learn caught a CC →
  `LiveEvent::Learned { command }` (an `AddMidiMapping`); a recording stopped →
  `stop_recording()` returns `Recorded { commands, detail }`, run as one batch and logged with
  `note_event("recording", detail)` (mappings and recordings are strong taste signals).
- **Live notes**: hardware notes and the UI's computer keyboard (`Live::note`) play on every armed
  instrument track (else the track the UI last played), straight to the engine; the note-off
  follows the note even if arming changes; an unmapped CC 64 sustains.
- **Recording** (`start_recording` / `tick` every few ms / `stop_recording`): armed instrument
  tracks record MIDI (`MidiRecorder` → `RecordMidi`), armed audio tracks record the selected input
  to a 32-bit float WAV in the recordings folder (`AudioRecording` → `RecordAudio`).
  `RecordSettings`: overdub or replace, quantise-on-record (`Quantize`: grid, strength, ends),
  punch in/out, count-in (the metronome's `count_in_bars`, run with `Controller::play_after`).
  With a loop region every pass becomes a take of one clip (`SelectTake` picks one). Audio is
  timed by counting input frames from the start, at the tempo when recording started.
- **MIDI learn**: `Live::learn(Some(target))`, then the next CC moved maps to it. Ranges follow
  the UI's controls (log for Hz, steps for choices, the fader curve for volumes); buttons flip
  on press.
- **Audio thread**: the input callback runs `InputTap` (picks channels, peaks, feeds rings);
  `Live::audio_hook(sample_rate)` makes the engine's `LiveHook` (`Controller::set_hook`): the
  metronome click (master or a cue pair of outputs, always during a count-in) and input
  monitoring. None of it allocates, locks or blocks; settings travel in atomics.

## Running

- Studio: `cargo run -p studio-server` (port 7340, data in `~/.local/share/nervess-studio`).
- UI: `cd ui && pnpm dev` (proxies `/api`, `/ws`, `/mcp` to the studio).
- MCP for an agent: HTTP at `http://127.0.0.1:7340/mcp`, or stdio:
  `nervess-studio --stdio` (or `nervess mcp`): with a studio already running in the data dir
  (found through the locked `studio.lock`), it relays to it instead of starting another.
  The desktop app takes port 7340 when free, else a free one.
- Without the studio: `nervess render song.nervess`, `nervess call song.nervess <tool> '<args>'`
  and the other `nervess` commands work on project files directly.
- Desktop app (`src-tauri/`, not in the root workspace): a Tauri window that runs the studio
  server in-process and loads the UI from it, with native menus and `.nervess` file
  associations. Building and packaging for Linux and Windows: `docs/BUILDING.md`.

More depth, and how to add a synth, effect, MCP tool, command or panel: [`developer/`](developer/README.md).
