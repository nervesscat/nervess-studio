# Getting started

From nothing to a beat you can hear, then an agent working beside you. Every step names what is
really in the studio today; where something is not there yet, the step says so.

1. [Install](#install): a download, or from source
2. [First run](#first-run): start the studio and open the UI
3. [`make dev` or a release build](#make-dev-or-a-release-build)
4. [Choose the audio device](#choose-the-audio-device)
5. [Connect a MIDI keyboard](#connect-a-midi-keyboard)
6. [Make a first beat](#make-a-first-beat)
7. [Connect Claude Code](#connect-claude-code-mcp)

If something does not work, run `nervess doctor` (see [Command line](cli.md)): it says what the
install sees and what needs attention, and [Troubleshooting](troubleshooting.md) explains each
finding and what to do about it.

## Install

### A download

From the project's releases page:

| Platform | File | How |
| --- | --- | --- |
| Linux | `nervess-studio_<v>_amd64.AppImage` | `chmod +x` it and run it; nothing to install. Without FUSE (WSL, some containers) run it with `--appimage-extract-and-run`. |
| Linux (Debian/Ubuntu) | `nervess-studio_<v>_amd64.deb` | `sudo apt install ./nervess-studio_<v>_amd64.deb`, then *nervess studio* in your launcher; `.nervess` projects open by double-click. |
| Windows | `.msi`, or `…_x64-setup.exe` | The setup `.exe` needs no admin rights. |
| Headless / agents only | `nervess-studio-server_<v>_<os>_x86_64` | The studio, its UI and its MCP server in one binary: run it and open http://127.0.0.1:7340. |

Check a download with `sha256sum -c SHA256SUMS --ignore-missing`. There is no macOS build yet.

### From source

| Need | For | Notes |
| --- | --- | --- |
| Rust stable | the studio | via [rustup](https://rustup.rs) |
| `libasound2-dev libjack-jackd2-dev pkg-config` | Linux audio (ALSA, JACK headers) | `sudo apt-get install -y libasound2-dev libjack-jackd2-dev pkg-config` |
| Node.js 22+ and pnpm | the UI | `corepack enable` gives the pnpm version pinned in `ui/package.json` |
| WebKitGTK | the desktop app on Linux only | see [BUILDING.md](../BUILDING.md) |

Optionally, the command line tool: `cargo install --path crates/studio-cli` gives `nervess`.

## First run

<a id="run-the-studio"></a>

From a release, start the app (or the server binary). From source:

```sh
make dev
```

The studio prints one line, e.g.
`nervess-studio on http://127.0.0.1:7340 (MCP at /mcp, data in ~/.local/share/nervess-studio, …)`,
and the UI opens on http://localhost:5173 (the dev server) or http://127.0.0.1:7340 (a built UI).
The status bar says **Connected** once the UI reaches the studio.

- By default the studio listens on 127.0.0.1 only (`--bind` with `--token` opens it to other
  machines). Stop it with Ctrl+C: unsaved changes are autosaved first.
- It keeps its files in the **data dir**: `~/.local/share/nervess-studio` on Linux,
  `%APPDATA%\nervess-studio` on Windows, or `--data <dir>` ([below](#the-data-dir)).
- The first time, a **welcome** sheet shows the audio output, the demo songs and a five-step
  tour of the window (Help → **Show welcome screen again** brings it back).
- On a blank project the **start page** opens by itself (also File → **Start page…**): recent
  projects with a thumbnail, an empty project, templates by genre, and the demo songs (six
  songs made by an agent, see [demos](../../demos/README.md)). Open a demo and press
  **Space** for a first listen.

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

Flags for the server, after `--` with cargo (`cargo run -p studio-server -- --port 7341`):

| Flag | Default | Meaning |
| --- | --- | --- |
| `--port <n>` | `7340` | Port to listen on (`0` picks a free one). |
| `--data <dir>` | platform data dir | Where projects, autosaves, samples and the action log go. |
| `--project <file>` | an empty project | Open this project at start. |
| `--ui <dir>` | `ui/dist` if built | The built UI to serve at `/`. |
| `--audio-device <name>`, `--buffer-size <frames>` | the system default | The output device and buffer ([below](#choose-the-audio-device)). |
| `--no-audio` | off | Run on a silent clock: the playhead moves, nothing reaches a sound card (also `NERVESS_STUDIO_NO_AUDIO=1`). |
| `--config <file>` | `config.toml` in the config dir | The config file; every flag here has a key there. |
| `--bind <addr>`, `--token <t>` | `127.0.0.1`, none | Listen beyond this machine; that needs an auth token. |
| `--stdio` | off | Serve MCP on stdin/stdout instead of HTTP ([Agents](mcp.md)). |

## `make dev` or a release build

| Command | What you get | Use it for |
| --- | --- | --- |
| `make dev` | The studio (dev profile) plus Vite with hot reload on :5173 | Working on the studio or the UI. The dev profile is optimised enough for real-time audio. |
| `make dev PROFILE=--release` | The same with a fully optimised server | Heavy projects while developing. |
| `make server` | Just the studio on :7340, serving `ui/dist` if it is built | Running it like a user; `make ui-build` first. |
| `make desktop` | The desktop app (debug build) | Trying the Tauri shell. |
| `make single-binary` | `target/release/nervess-studio` with the UI inside | A release build to copy anywhere and run. |
| `make bundle` | AppImage and .deb, or .msi and setup .exe on Windows | Installers, as on the releases page. |

`make help` lists everything. A dev build plays real-time audio fine; prefer a release build
when the CPU gauge in the transport bar stays in the red.

## Choose the audio device

The studio plays on the **system's default output device** unless you name one. The CPU gauge
in the transport bar shows the DSP load against the audio deadline; hover it to see the device
in use, the buffer and any dropouts.

- **Pick it in the studio**: **Audio settings…** in the preferences (Ctrl+,).
- **Name a device and buffer size** in the config file, `config.toml` in
  `~/.config/nervess-studio/` on Linux or `%APPDATA%\nervess-studio\` on Windows (or the file
  `--config` names):

  ```toml
  [audio]
  device = "USB Audio"   # an output device by name; default: the system's
  buffer_size = 256      # frames; default: the profile's (256, or 1024 in Draft)
  ```

  or for one run: `--audio-device "USB Audio" --buffer-size 256`. Flags win over the file.
  Smaller buffers answer faster but need more headroom; raise it if you hear crackles.
- **Switching devices while running**: make the device the system default in your sound
  settings, then **click the CPU gauge**: the studio reopens the output. (A device list in the
  UI is not there yet: see the [roadmap](../ROADMAP.md).)
- With no usable device, the studio runs on a silent clock: the playhead moves and renders
  work, but you hear nothing. `--no-audio` (or `enabled = false` under `[audio]`) asks for that
  on purpose.
- You can always hear a project without a device: File → **Export…**
  (Ctrl+Shift+E), or `nervess render song.nervess -o song.wav`.

## Connect a MIDI keyboard

1. **Use a studio with hardware ports.** MIDI and audio inputs need the `hardware` build
   feature, which no download or `make` target enables yet. From source:

   ```sh
   cargo run -p studio-server --features hardware
   ```

2. **Connect it.** Open the **Input** tab (Alt+6) under the playlist and click your keyboard
   under *MIDI inputs* (click **Rescan** if you plugged it in after the studio started). Its
   light flashes as you play. Unplugged and plugged back in, it reconnects by itself.
3. **Arm a track.** Click ● in an instrument track's header (or its mixer strip) and play: the
   notes sound on that track. **Record** (Shift+R) records them; see [Recording](recording.md).

No keyboard to hand? The **⌨** button in the transport bar turns the computer keyboard into a
piano (A W S E D… from C; Z / X octave, C / V velocity), with any build.

## Make a first beat

1. **New project.** File → **New project** (Ctrl+N), or pick a genre template on the start page.
2. **Tempo.** Click the tempo in the transport bar and type, e.g., `92`, or tap **T** in time.
3. **Drums.** In the [Browser](browser.md) (left), double-click **Drum Machine** under
   instruments: a new track appears with it. Press **F6** for the [Device rack](device-rack.md):
   the drum machine shows a step grid, one row per sound. Click **New pattern** if the grid offers
   it, then click steps: kick on 1, 5, 9, 13; snare on 5 and 13; closed hats on every other
   step. Drag along a row to draw or wipe several. Shift-click a step to accent it. Click a sound's name to hear it; the ✕ beside it clears
   its steps on this bar. Step through kits with ‹ › next to the preset name.
4. **Loop and play.** Press **Space**. Ctrl+L loops; drag along the top of the ruler to draw the loop region.
5. **Bass.** Double-click **Acid** (or **Mono**) in the browser. Double-click the new track's
   lane in the [Playlist](playlist.md) to make a clip, double-click the clip to open the
   [Piano roll](piano-roll.md), and draw notes with **B** (click, drag for length).
6. **Chords.** Add **Poly**, make a clip, and pick a chord in the piano roll's **Chord** menu to
   stamp whole chords; scale lock keeps new notes in key.
7. **Mix.** Press **F9** for the [Mixer](mixer.md): faders, pan, and an effect per insert slot
   (try *Plate* on the chords). The ≈ button next to a strip's + opens a word box: type `brighter`
   or `more space` to change a sound in words.
8. **Save and export.** **Ctrl+S** saves (`<data dir>/projects/<name>.nervess`);
   **Ctrl+Shift+E** exports the mix, stems or sections (WAV, FLAC, MP3, Ogg, Opus) with a loudness report.

Every step is in the [Action log](action-log.md), and **Ctrl+Z** undoes it one step at a time.

## Connect Claude Code (MCP)

With the studio or the desktop app running, register it once (both take port 7340 when it is
free, so the address survives restarts):

```sh
claude mcp add --transport http nervess-studio http://127.0.0.1:7340/mcp
```

Then ask Claude Code something like *"add a dusty lo-fi piano part over my drums at 92 bpm and
mix it under the beat"*. Its edits appear live in the UI, are in the action log with the
agent's name, and **Ctrl+Z** undoes them like your own. The repository's agent kit (`agent/`)
adds a Claude Code plugin with ready-made commands for composing and mixing.

Without a running studio, Claude Code can start one of its own over stdio (no UI, the agent
works on its own project): `nervess mcp-config --for claude` prints the `claude mcp add` line
with the binary's full path, and `nervess mcp-config` an `mcpServers` entry for other clients.

Claude Desktop, other clients, stdio and the full tool list: [Agents (MCP)](mcp.md) and the
[MCP tool reference](mcp/README.md).

Next: [The window](window.md) · [Keyboard shortcuts](shortcuts.md) · [Files](files.md)
