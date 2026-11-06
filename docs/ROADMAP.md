# Roadmap

Workstreams run in parallel; each owns its folders (see `CLAUDE.md`). Tick items as they land.

## Engine and transport
- [x] Offline render, sample-accurate notes, mixer with pan/volume/mute/solo, master chain
- [ ] Realtime output (cpal), transport play/stop/seek/loop, position reporting
- [ ] Audio clips: sample playback with offset, gain, fades; resampling
- [ ] Automation lanes (model + commands + engine), per-parameter
- [ ] Send/return buses, sidechain input
- [ ] Metering (peak/RMS per track and master) streamed to the UI
- [ ] Latency compensation, tempo changes

## Built-in instruments (retro first)
- [x] Basic subtractive (reference)
- [ ] FM: 4-op and DX7-style 6-op with algorithms, envelopes per operator
- [ ] Analog poly in the Juno spirit: DCO, sub, noise, HPF, ladder/OTA low-pass, BBD chorus
- [ ] Analog mono in the Minimoog spirit: 3 osc, ladder filter, glide
- [ ] Chip: NES-style pulse/triangle/noise, Game Boy wave, SID-style with ring mod and sync
- [ ] Drum machine: synthesised 808/909-style kit
- [ ] Sampler: WAV multisamples, ADSR, filter, loop
- [ ] Wavetable in the PPG spirit; string machine; organ
- [ ] Presets for every instrument, tagged for search

## Built-in effects (retro first)
- [x] Bitcrush (reference)
- [ ] BBD chorus / ensemble, flanger, phaser
- [ ] Tape echo (Space Echo style) and clean delay
- [ ] Spring reverb, plate reverb, 80s digital hall
- [ ] Compressor (VCA / FET), limiter, gate
- [ ] EQ (parametric, vintage shelving), filter
- [ ] Tape saturation, overdrive, distortion, vinyl/lo-fi
- [ ] Presets for every effect

## Plugin hosting
- [ ] CLAP host: scan, load, process, parameters
- [ ] VST3 host: scan, load, process, parameters
- [ ] Plugin editor windows
- [ ] Windows support for hosting

## MCP (agents make music)
- [x] get_project, execute, undo/redo, list_devices, render_and_analyze, read_actions
- [ ] Ergonomic tools: tracks, clips, notes, devices, mixer, presets
- [ ] Music helpers: scales, chords, progressions, drum patterns, humanise, quantise
- [ ] describe_project: a readable summary of the arrangement
- [ ] Analysis: per-track render, spectrum bands, key/tempo hints
- [ ] Taste profile from the action log
- [ ] Project save/open/new, MIDI import/export, bounce to WAV

## Server and files
- [x] HTTP API, WebSocket project updates, MCP over HTTP and stdio
- [ ] Project files: save/open/new, autosave, recent projects
- [ ] MIDI file import/export
- [ ] Transport and metering over the socket
- [ ] Serve the built UI; desktop shell (Tauri)

## UI (professional, dense)
- [ ] Transport bar: play/stop/loop, tempo, time signature, position, undo/redo, CPU
- [ ] Playlist: tracks, clips, drag/resize/duplicate, zoom, snap, loop region
- [ ] Piano roll: draw, move, resize, velocity, snap, scale highlight, preview notes
- [ ] Device rack: knobs generated from parameters, presets, bypass, reorder
- [ ] Mixer: faders, pan, mute/solo, meters, effect slots, master
- [ ] Browser: instruments, effects, presets, samples; drag onto tracks
- [ ] Action log panel: who did what, filter human/agent
- [ ] Keyboard shortcuts, panel layout switching, themes

## Taste and the action log
- [x] JSONL log with actor and source
- [ ] Taste profile: devices/presets kept, parameter ranges, undo-after-agent signals
- [ ] Session events: play, audition, render, solo
