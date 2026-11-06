# Roadmap

Workstreams run in parallel; each owns its folders (see `CLAUDE.md`). Tick items as they land.

## Engine and transport
- [x] Offline render, sample-accurate notes, mixer with pan/volume/mute/solo, master chain
- [ ] Realtime output (cpal), transport play/stop/seek/loop, position reporting (engine side landed in `studio-engine::realtime`; the server's transport still runs on a wall clock, with no audio)
- [ ] Audio clips: sample playback with offset, gain, fades; resampling (clips can be imported and placed; they do not sound yet)
- [ ] Automation lanes (model + commands + engine), per-parameter
- [ ] Send/return buses, sidechain input (sidechain source on effects landed)
- [ ] Metering (peak/RMS per track and master) streamed to the UI (the `meters` message and UI meters exist; levels stay silent until realtime output is wired in)
- [ ] Latency compensation, tempo changes

## Built-in instruments (retro first)
- [x] Basic subtractive (reference)
- [ ] FM: 4-op and DX7-style 6-op with algorithms, envelopes per operator (4-op landed: `synth.fm4`)
- [x] Analog poly in the Juno spirit: DCO, sub, noise, HPF, ladder/OTA low-pass, BBD chorus
- [x] Analog mono in the Minimoog spirit: 3 osc, ladder filter, glide
- [x] Chip: NES-style pulse/triangle/noise, Game Boy wave, SID-style with ring mod and sync
- [x] Drum machine: synthesised 808/909-style kit
- [x] Sampler: WAV multisamples, ADSR, filter, loop
- [x] Wavetable in the PPG spirit; string machine; organ
- [ ] Presets for every instrument, tagged for search (all but `synth.basic`)

## Built-in effects (retro first)
- [x] Bitcrush (reference)
- [x] BBD chorus / ensemble, flanger, phaser
- [ ] Tape echo (Space Echo style) and clean delay (clean/ping-pong delay landed: `fx.delay`)
- [ ] Spring reverb, plate reverb, 80s digital hall
- [x] Compressor (VCA / FET), limiter, gate
- [x] EQ (parametric, vintage shelving), filter
- [x] Tape saturation, overdrive, distortion, vinyl/lo-fi
- [ ] Presets for every effect (all but `fx.bitcrush`)

## Plugin hosting
- [x] CLAP host: scan, load, process, parameters
- [x] VST3 host: scan, load, process, parameters
- [ ] Plugin editor windows
- [ ] Windows support for hosting

## MCP (agents make music)
- [x] get_project, execute, undo/redo, list_devices, render_and_analyze, read_actions
- [x] Ergonomic tools: tracks, clips, notes, devices, mixer, presets
- [x] Music helpers: scales, chords, progressions, drum patterns, humanise, quantise
- [ ] describe_project: a readable summary of the arrangement
- [ ] Analysis: per-track render, spectrum bands, key/tempo hints (per-track and spectrum landed: `analyze_mix`, `spectrum`)
- [x] Taste profile from the action log
- [ ] Project save/open/new, MIDI import/export, bounce to WAV

## Server and files
- [x] HTTP API, WebSocket project updates, MCP over HTTP and stdio
- [x] Project files: save/open/new, autosave, recent projects
- [x] MIDI file import/export
- [ ] Transport and metering over the socket (transport position landed; meters are silent)
- [ ] Serve the built UI; desktop shell (Tauri) (serving the UI landed)

## UI (professional, dense)
- [ ] Transport bar: play/stop/loop, tempo, time signature, position, undo/redo, CPU (all but CPU)
- [x] Playlist: tracks, clips, drag/resize/duplicate, zoom, snap, loop region
- [x] Piano roll: draw, move, resize, velocity, snap, scale highlight, preview notes
- [x] Device rack: knobs generated from parameters, presets, bypass, reorder
- [x] Mixer: faders, pan, mute/solo, meters, effect slots, master
- [ ] Browser: instruments, effects, presets, samples; drag onto tracks (all but samples)
- [x] Action log panel: who did what, filter human/agent
- [ ] Keyboard shortcuts, panel layout switching, themes

## Taste and the action log
- [x] JSONL log with actor and source
- [x] Taste profile: devices/presets kept, parameter ranges, undo-after-agent signals
- [ ] Session events: play, audition, render, solo

## Documentation
- [ ] Device pages and MCP reference generated from the code, checked in CI (`docs/tools/docgen`)
- [ ] User manual, agent guide, developer guide
