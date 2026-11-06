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
| `studio-host` | Plugin hosting: CLAP and VST3 scan (with a cache), load, activate, notes, parameters, saved plugin state. Hosted devices register as `clap:<id>` / `vst3:<id>`. |
| `studio-files` | Project documents (save/open with a format version, autosave, recent projects), MIDI import/export, WAV bounce, sample import. |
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

## Running

- Studio: `cargo run -p studio-server` (port 7340, data in `~/.local/share/nervess-studio`).
- UI: `cd ui && pnpm dev` (proxies `/api`, `/ws`, `/mcp` to the studio).
- MCP for an agent: HTTP at `http://127.0.0.1:7340/mcp`, or stdio:
  `nervess-studio --stdio` (or `nervess mcp`).
- Without the studio: `nervess render song.nervess`, `nervess call song.nervess <tool> '<args>'`
  and the other `nervess` commands work on project files directly.
- Desktop app (`src-tauri/`, not in the root workspace): a Tauri window that runs the studio
  server in-process and loads the UI from it, with native menus and `.nervess` file
  associations. Building and packaging for Linux and Windows: `docs/BUILDING.md`.

More depth, and how to add a synth, effect, MCP tool, command or panel: [`developer/`](developer/README.md).
