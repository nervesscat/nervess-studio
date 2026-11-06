# Getting started

## Install

| Need | For | Notes |
| --- | --- | --- |
| Rust (stable) | the studio | via [rustup](https://rustup.rs). |
| `libasound2-dev pkg-config` (Linux) | ALSA headers | Only the optional `realtime` feature of `studio-engine` links ALSA, and the studio does not enable it yet; CI installs them, so do the same to build every crate. |
| Node.js and pnpm | the UI | CI uses Node 24; the pnpm version is pinned in `ui/package.json` (`packageManager`). |

```sh
# Debian / Ubuntu
sudo apt-get install -y libasound2-dev pkg-config
```

## Run the studio

From the repository root:

```sh
cargo run -p studio-server            # binary: nervess-studio
```

It prints one line, e.g.
`nervess-studio on http://127.0.0.1:7340 (MCP at /mcp, data in ~/.local/share/nervess-studio, UI not built)`.
It listens on 127.0.0.1 only. Stop it with Ctrl+C (or SIGTERM): unsaved changes are autosaved
first.

Pass flags after `--`, e.g. `cargo run -p studio-server -- --project song.nervess`.

| Flag | Default | Meaning |
| --- | --- | --- |
| `--port <n>` | `7340` | Port to listen on (`0` picks a free one). |
| `--data <dir>` | platform data dir | The [data dir](#the-data-dir). |
| `--project <file>` | none (empty "Untitled" project) | Open this project file at start; it is added to recent projects. |
| `--ui <dir>` | see below | Directory of the built UI. |
| `--stdio` | off | Serve MCP on stdin/stdout instead of HTTP (see [Agents](mcp.md)). |
| `--no-audio` | off | Play on a silent clock instead of the audio device (also `NERVESS_STUDIO_NO_AUDIO=1`). |

Unknown arguments are reported and ignored.

### The data dir

`--data`, else `$XDG_DATA_HOME/nervess-studio` or `~/.local/share/nervess-studio` on Linux,
`~/Library/Application Support/nervess-studio` on macOS, `%APPDATA%\nervess-studio` on Windows.

| Path | Contents |
| --- | --- |
| `actions.jsonl` | The [action log](action-log.md): every edit and event, one JSON line each. |
| `projects/` | Where relative project, MIDI and WAV paths go. |
| `autosave/` | Autosaves (`<name>.nervess`). |
| `recent.json` | Recent projects (up to 10). |
| `samples/` | Imported WAV files. |
| `bounces/` | WAV bounces made without a path (from the HTTP API). |

## Open the UI

**Built UI, served by the studio** (one process, one URL):

```sh
cd ui && pnpm install && pnpm build   # writes ui/dist
cargo run -p studio-server            # then open http://127.0.0.1:7340
```

The studio looks for the UI in `--ui <dir>`, then `$NERVESS_UI_DIR`, then `ui/dist` under the
working directory, then `ui/dist` of the checkout it was built from. Without one, `/` answers 404
and the startup line says `UI not built`.

**Dev server** (hot reload, while working on the UI):

```sh
cd ui && pnpm install && pnpm dev     # Vite, usually http://localhost:5173
```

It proxies `/api`, `/ws` and `/mcp` to `http://127.0.0.1:7340`; set `STUDIO_URL` to point it at
another studio.

The status bar at the bottom says **Connected** once the UI reaches the studio, and
**Offline: reconnecting…** while it retries (every second).

## A first sound, end to end

The studio does not play audio live yet (see [Transport](transport.md#playback)). You hear your
work by bouncing it to a WAV file.

1. **Add an instrument.** In the [Browser](browser.md) (left), double-click an instrument, e.g.
   *Poly*. With no instrument track selected it creates a new track named after it.
   (Or drag it onto the playlist; or click **+ Track** in the playlist, then **+ Instrument** in the
   device rack.)
2. **Make a clip.** Double-click the new track's lane in the [Playlist](playlist.md): a one-bar
   MIDI clip appears at the bar you clicked.
3. **Open it.** Double-click the clip (or select it and press Enter): the
   [Piano roll](piano-roll.md) opens under the playlist.
4. **Draw notes.** With the draw tool (B), click in the grid to add a note, drag to set its
   length. Pick a chord in the **Chord** menu to stamp chords instead.
5. **Shape the sound.** Press F6 for the [Device rack](device-rack.md): turn knobs or step
   through presets with ‹ ›.
6. **Bounce.** File → **Export audio (WAV)…** (Ctrl+Shift+E) → **Export**. The dialog lists each
   file written with its length, peak and RMS. A relative file name is saved under
   `<data dir>/projects/`.
7. **Listen** to the WAV in any player.
8. **Save.** Ctrl+S asks for a name the first time; the project goes to
   `<data dir>/projects/<name>.nervess`.

Everything you did is in the [Action log](action-log.md) (right), and Ctrl+Z undoes it step by
step.

Next: [The window](window.md) · [Keyboard shortcuts](shortcuts.md) · [Connect an agent](mcp.md)
