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
`sudo apt-get install -y libasound2-dev libjack-jackd2-dev pkg-config`. Then:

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
- Built-in instruments, retro first: FM (DX7-style 6-operator with SysEx import, 4-operator,
  CZ phase distortion), analog polys in the spirit of the Juno, Prophet-5, OB-X, Memorymoog,
  Matrix-6, CS-80 and Mono/Poly and JX-8P, monos after the Minimoog, SH-101 and TB-303, vector,
  PPG-style wavetable, additive, string machine and brass, tonewheel organ, chips (NES 2A03,
  Game Boy, SID, Amiga), 808/909 synthesis, an LM-style PCM kit, a 16-pad drum sampler and a
  WAV multisample sampler with SP-1200, MPC60, S950 and Mirage modes.
- Built-in effects: reverbs (spring, plate, hall, shimmer, gated), delays and tape echo,
  choruses (BBD, CE-1, Dimension D), flanger, phasers, rotary, ring mod, shifters, compressors
  (VCA/FET, opto, glue, multiband), limiters, clipper, gate, ducker, de-esser, EQs (parametric,
  eight-band, Pultec-style, dynamic, mid/side), console and channel strip, filters, vocoder,
  imager, drive, amp and cabinet, tape, lo-fi and bitcrush. The
  [device reference](docs/manual/devices/README.md) is generated from the code, so it always
  lists exactly what is there.
- Presets for every device, tagged for search.
- CLAP, VST3 and LV2 plugin hosting: scan, load, process, parameters, saved state, editor
  windows (CLAP, VST3), presets (LV2 bundles and user presets), optionally out of process.

**Editing**
- Playlist with tracks, groups, clips, markers, sections and a loop region; piano roll with
  velocity, scale lock, chords and harmony tools; mixer with sends and returns; device rack with
  knobs generated from each device's parameters, presets, A/B and sound macros (brighter,
  warmer, more space...); browser, meters, action log, command palette and a rebindable keymap.
- Every edit is a command: one undo history for the human and the agents alike.
- Realtime playback (device and buffer set in the config file), audio clips, a tempo map,
  automation lanes (drawn in the playlist and piano roll), track freeze; offline
  render and bounce of the mix and stems.
- Project files with autosave, crash recovery and backups; linked clips; MIDI import/export; WAV import.
- Live MIDI and audio input and recording: count-in, overdub/replace, punch, quantise, takes,
  MIDI learn, the computer keyboard as piano (hardware ports need the `hardware` build
  feature for now: see the [roadmap](docs/ROADMAP.md)).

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
- [Getting started](docs/manual/getting-started.md): install, first run, a first sound; [troubleshooting](docs/manual/troubleshooting.md) when something does not work
- [User manual](docs/manual/README.md), [agent guide](docs/agents/README.md), [developer guide](docs/developer/README.md)
- [The `nervess` command line](crates/studio-cli/README.md)
- [Running the server](docs/manual/server.md): config file, flags, audio output, a token for
  other machines, logs and stopping cleanly
- [Architecture](docs/ARCHITECTURE.md) and [roadmap](docs/ROADMAP.md)
