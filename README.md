# nervess-studio

A DAW built for humans and AI agents alike. Retro synths and effects, plugin hosting, a dense
professional interface, and an MCP server through which agents compose, edit and mix. Every
action, human or agent, is logged, so agents can learn the human's taste.

- Studio: `cargo run -p studio-server` → http://127.0.0.1:7340 (MCP at `/mcp`, or `--stdio`)
- UI: `cd ui && pnpm install && pnpm dev`
- Command line: `cargo install --path crates/studio-cli` gives `nervess`: render (WAV/FLAC,
  stems, sections, loudness targets), run commands or MCP tools on project files, analyse,
  convert, validate, diff, replay the action log ([all commands](crates/studio-cli/README.md))
- One file: `(cd ui && pnpm build) && cargo build --release -p studio-server --features embed-ui`
  gives `target/release/nervess-studio` with the UI inside, to copy anywhere and run.

## Features

**Sound**
- 18 built-in instruments, retro first: DX (DX7-style 6-operator FM), FM4 (4-operator FM), Mono
  (Minimoog-style), Poly (Juno-style), Prophet (Prophet-5-style), Vector (vector-synthesis pads),
  Strings (string machine and brass), Organ (tonewheel with rotary), Wave (PPG-style wavetable),
  Chip 2A03 (NES), Game Boy, SID 6581 (C64), Amiga (Paula 8-bit sampler), a synthesised 808/909
  drum machine, LM Kit (early-80s PCM drums), a drum sampler, a WAV multisample sampler with
  SP-1200/MPC60 modes, and a basic subtractive reference synth.
- 44 built-in effects. Space: spring, plate, 80s digital hall, shimmer and gated reverbs; clean
  and ping-pong delay, Space Echo-style tape echo, beat repeat. Modulation: BBD chorus, string
  ensemble, flanger, phaser, vibrato, tremolo/autopan, ring modulator, pitch shifter,
  Leslie-style rotary speaker, stereo widener. Dynamics: compressor (VCA/FET), opto leveler, glue
  bus compressor, multiband, limiter, mastering limiter, clipper, gate, ducker, transient shaper,
  de-esser. Tone: parametric, eight-band pro, Pultec-style, dynamic and mid/side EQ, console
  channel strip, multimode filter, exciter, vocoder. Colour: drive, guitar/bass amp with
  cabinet, tape, lo-fi, bitcrush; and a utility. The [device reference](docs/manual/devices/README.md)
  is generated from the code, so it always lists what is there.
- Presets for nearly every device, tagged for search.
- CLAP and VST3 plugin hosting: scan, load, process, parameters, saved plugin state.

**Editing**
- Playlist with tracks, clips, markers and a loop region; piano roll with velocity,
  scale lock, chords from the scale, arpeggiate and strum; mixer with faders, pan, mute/solo,
  meters, insert slots, return buses and pre/post sends;
  device rack with knobs generated from each device's parameters, presets, bypass and reorder;
  browser; action log panel; command palette, a full keyboard map and four themes.
- Every edit is a command: one undo history for the human and the agents alike.
- Realtime playback through the audio device (or a silent clock with `--no-audio`), live
  per-track and master meters, a tempo map followed sample-exactly, plugin delay compensation.
- Offline render and bounce to WAV of the mix and stems.
- Project files with autosave and recent projects, templates, user and chain presets; MIDI
  import/export; WAV audio clips with offset, gain and fades; track groups; insert, remove and
  duplicate time.
- `nervess`, a command-line tool (`cargo run -p studio-cli -- --help`): render projects to WAV or
  FLAC with stems and a loudness target, run command scripts, analyse audio, convert MIDI,
  validate and diff projects, serve MCP over stdio.
- A desktop app (Tauri 2, `src-tauri/`) that runs the studio in-process.

**Agents**
- An MCP server (HTTP and stdio) with tools for tracks, clips, notes, devices, presets and the mix,
  music helpers (keys, progressions, chords, basslines, arpeggios, genre drums, humanise, quantise),
  and listening by measurement: render and analyse levels and loudness, the mix per track and
  section, spectrum bands, per-track renders, before/after snapshot comparisons and key hints,
  plus `describe_project`, a readable summary of the whole arrangement.
- An action log of who did what, and a taste profile learnt from it: the devices, presets,
  parameter ranges and mix habits the human keeps, and how they received each agent's edits.
- `suggest_from_taste` turns that profile into concrete starting points, and an inbox carries the
  human's requests ("make the bass darker") to agents. A Claude Code plugin is in
  [`agent/claude/`](agent/claude/).

## Documentation

- [Instruments and effects](docs/manual/devices/README.md): every parameter and preset, generated from the code
- [MCP reference](docs/manual/mcp/README.md): every tool with its schema and an example, generated from the server
- [User manual](docs/manual/README.md), [agent guide](docs/agents/README.md), [developer guide](docs/developer/README.md)
- [The `nervess` command line](crates/studio-cli/README.md)
- [Architecture](docs/ARCHITECTURE.md) and [roadmap](docs/ROADMAP.md)
