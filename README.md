# nervess-studio

A DAW built for humans and AI agents alike. Retro synths and effects, plugin hosting, a dense
professional interface, and an MCP server through which agents compose, edit and mix. Every
action, human or agent, is logged, so agents can learn the human's taste.

## Install

Download from the [releases](../../releases) page:

- **Linux**: `nervess-studio_<v>_amd64.AppImage` (`chmod +x` it and run; no install), or the
  `.deb` (`sudo apt install ./nervess-studio_<v>_amd64.deb`, then "nervess studio" in your
  launcher; it opens `.nervess` projects by double-click).
- **Windows**: the `.msi`, or the `…_x64-setup.exe` installer (no admin rights needed).
- **Headless / agents only**: `nervess-studio-server_<v>_<os>_x86_64`, the studio and its MCP
  server in one binary; run it and open http://127.0.0.1:7340, or give an agent
  `nervess-studio-server --stdio`.

Check a download with `sha256sum -c SHA256SUMS --ignore-missing`.

## Run from source

Rust stable, Node 22+ and pnpm (`corepack enable`); on Linux also
`sudo apt-get install -y libasound2-dev pkg-config`. Then:

```sh
make dev        # studio server on :7340 + UI with hot reload on http://localhost:5173
make desktop    # the desktop app (needs WebKitGTK on Linux: see docs/BUILDING.md)
make bundle     # AppImage + .deb, or .msi + setup .exe on Windows
make help       # everything else
```

Without make: `cargo run -p studio-server` → http://127.0.0.1:7340 (MCP at `/mcp`, or
`--stdio`), and `cd ui && pnpm install && pnpm dev`. `make single-binary` (or
`(cd ui && pnpm build) && cargo build --release -p studio-server --features embed-ui`) gives
`target/release/nervess-studio` with the UI inside, to copy anywhere and run.

Command line: `cargo install --path crates/studio-cli` gives `nervess`: render (WAV/FLAC,
stems, sections, loudness targets), run commands or MCP tools on project files, analyse,
convert, validate, diff, replay the action log ([all commands](crates/studio-cli/README.md)).

Toolchains,
packaging and releases:
[docs/BUILDING.md](docs/BUILDING.md).

## Features

**Sound**
- 14 built-in instruments, retro first: DX (DX7-style 6-operator FM), FM4 (4-operator FM), Mono (Minimoog-style), Poly
  (Juno-style), Prophet (Prophet-5-style), Strings (string machine), Organ (tonewheel with rotary),
  Wave (PPG-style wavetable), Chip 2A03 (NES), Game Boy, SID 6581 (C64), a synthesised 808/909
  drum machine, a WAV multisample sampler, and a basic subtractive reference synth.
- 23 built-in effects: spring, plate and 80s digital hall reverbs, delay, BBD chorus, string ensemble, flanger, phaser, compressor (VCA/FET),
  multiband compressor, limiter, gate, transient shaper, de-esser, parametric and Pultec-style EQ,
  multimode filter, drive, exciter, tape, lo-fi, bitcrush and a utility.
- Presets for nearly every device, tagged for search.
- CLAP and VST3 plugin hosting: scan, load, process, parameters, saved plugin state.

**Editing**
- Playlist with tracks, clips, markers and a loop region; piano roll with velocity,
  scale highlighting and note preview; mixer with faders, pan, mute/solo, meters and insert slots;
  device rack with knobs generated from each device's parameters, presets, bypass and reorder;
  browser; action log panel; command palette and a full keyboard map.
- Every edit is a command: one undo history for the human and the agents alike.
- Offline render and bounce to WAV. Realtime audio output exists in the engine and is not yet
  wired into the studio: play moves the playhead, and meters stay silent.
- Project files with autosave and recent projects; MIDI import/export; WAV import onto the
  playlist (audio clips do not sound yet).

**Agents**
- An MCP server (HTTP and stdio) with tools for tracks, clips, notes, devices, presets and the mix,
  music helpers (keys, progressions, chords, basslines, arpeggios, genre drums, humanise, quantise),
  and listening by measurement: render and analyse levels and loudness, the mix per track and
  section, spectrum bands, per-track renders, before/after snapshot comparisons and key hints,
  plus `describe_project`, a readable summary of the whole arrangement.
- An action log of who did what, and a taste profile learnt from it: the devices, presets,
  parameter ranges and mix habits the human keeps, and how they received each agent's edits.

## Documentation

- [Instruments and effects](docs/manual/devices/README.md): every parameter and preset, generated from the code
- [MCP reference](docs/manual/mcp/README.md): every tool with its schema and an example, generated from the server
- [User manual](docs/manual/README.md), [agent guide](docs/agents/README.md), [developer guide](docs/developer/README.md)
- [The `nervess` command line](crates/studio-cli/README.md)
- [Architecture](docs/ARCHITECTURE.md) and [roadmap](docs/ROADMAP.md)
