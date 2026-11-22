# Roadmap

What is on `main` today, and what a professional user would still miss. Each area ticks what
has landed and leaves unticked what is missing or only half there (saying what exists so far).
Rewrite a line when something lands, and keep the missing lines honest. The generated
[device reference](manual/devices/README.md) and [MCP reference](manual/mcp/README.md) are the
authoritative lists of instruments, effects and agent tools.

## Engine and transport

- [x] Offline render: sample-accurate notes, note chasing, mixer with volume/pan/mute/solo,
      master chain, NaN/infinity guard, progress and cancel for long renders
- [x] Realtime playback through `cpal` on the default output device, with a silent-clock
      fallback when there is none; reopen on request or when the device stalls
- [x] Audio clips: sample cache, offset, gain, fades, Hermite resampling, background loading
- [x] Tempo map: tempo changes and ramps followed sample-exactly, in MIDI files too
- [x] Send/return buses, track groups (folder tracks with their own bus), sidechain keys
- [x] Plugin and instrument delay compensation across tracks
- [x] Meters: peak/RMS per track and master with peak hold, gain reduction from dynamics
      effects, correlation, spectrum and BS.1770 loudness (Meters panel)
- [x] Track freeze; silent tracks sleep; tracks render in parallel on a real-time-safe pool
- [x] Monitor controls (mono, dim, cut), DSP load and overload count
- [x] Output device and buffer size by name in the config file or `--audio-device` /
      `--buffer-size`
- [ ] Choosing the output device from the UI, and a device list (today: the config, or the
      system default reopened from the CPU gauge)
- [x] Automation lanes in the model and the engine: track volume and pan, master volume, any
      device parameter
- [x] Drawing automation: lanes under the playlist (selected track or master, curves, range
      copy/paste) and in the piano roll
- [ ] Knobs that follow their automation while playing, and a write mode that records moves
- [x] An offline time-stretch and pitch-shift engine in `studio-dsp`
- [x] Warping audio clips to the tempo: warp markers, stretch modes, pitch, quantize
- [ ] Clip pitch shift, reverse, and audio editing beyond trim, gain line and fades
- [ ] Choosing the live sample rate (the engine follows the device; `nervess render --rate`
      sets it for offline renders)

## Live input and recording

- [x] Live MIDI and audio input in `studio-io`: connect, disconnect and rescan devices,
      monitoring, metronome with count-in, MIDI learn and controller mappings; overdub or
      replace, punch in/out, loop takes and quantise-on-record
- [x] Recordings and takes in the project model; a split, cut or join commits the playing take
- [x] Server routes for all of it under `/api/io`, and MCP live tools (metronome, mappings,
      takes, recordings)
- [x] Recording from the UI: record with count-in, mode, quantise and punch in the transport
      bar; metronome settings; the Input tab (MIDI inputs, audio input, monitoring, level,
      mappings); MIDI learn by right-click; the computer keyboard as piano; take badges and menus
- [x] Hardware ports in the shipped builds: `hardware` is on by default
- [x] Take lanes and comping in the playlist: swipe across the lanes to comp, Shift+T shows them
- [x] Controllers unplugged and plugged back in reconnect by themselves
- [x] Mackie Control (MCU) and HUI protocol codecs
- [ ] Control-surface support end to end (the codecs are not wired to the mixer yet)

## Built-in instruments (retro first)

- [x] Instruments, retro first (the [device reference](manual/devices/README.md) lists them): a subtractive reference; FM (4-op, DX7-style 6-op with SysEx import, CZ
      phase distortion); analog polys (Juno, Prophet-5, OB-X, Memorymoog, Matrix-6, CS-80,
      Mono/Poly, JX-8P); monos (Minimoog, SH-101, TB-303, Taurus pedals); vector; PPG-style wavetable; additive;
      string machine and brass; tonewheel organ; chips (NES 2A03, Game Boy, SID, Amiga Paula);
      drums (808/909 synthesis, LM-style PCM kit, 16-pad sampler); WAV multisample sampler with
      SP-1200, MPC60, S950 and Mirage modes
- [x] Presets for every instrument, tagged, levelled and render-tested
- [x] Arpeggiators, voice modes, portamento, unison, pitch bend and mod wheel where the
      originals had them
- [ ] MPE and polyphonic aftertouch (only pitch bend and mod wheel reach the instruments)
- [ ] A beat-slicing instrument and a granular instrument

## Built-in effects (retro first)

- [x] Effects. Space: spring, plate, hall, shimmer and gated reverbs, delays, tape echo, beat
      repeat, freeze. Modulation: BBD chorus, CE-1, Dimension D, multi-voice chorus, ensemble, flanger,
      barber-pole flanger, phaser,
      vibrato, tremolo, rotary, ring mod, frequency and pitch shifters. Dynamics: VCA/FET, opto,
      glue, multiband, expander, limiters, clipper, gate, ducker, transient shaper, de-esser.
      Tone: parametric, eight-band, Pultec-style, dynamic and mid/side EQ, console and channel
      strip, filters (with a Moog-style ladder), formant, comb, filter sequencer, exciter, vocoder, imager, widener.
      Colour: drive, amp and cabinet, tape, lo-fi, bitcrush. And a utility.
- [x] Presets for every effect; every effect sweeps without clicks, reports its latency and
      sounds the same at any block size
- [x] Device views: EQ/filter/compressor curves, gain-reduction meters, delay and reverb views
- [ ] Convolution reverb with impulse-response loading
- [ ] Linear-phase EQ, and a live reference-matching EQ device (agents can match a reference
      with `match_reference`, which sets ordinary EQ bands)

## Plugin hosting

- [x] CLAP and VST3: scan in a subprocess (plugins that crash it are blocked), load, process,
      parameters, saved state, latency, host callbacks
- [x] Plugin editor windows (X11 on Linux, HWND on Windows) behind the `editor` feature, and a
      plugin thread that records editor edits
- [x] Hosting on Windows; CLAP thread pool, wheels and transport reach plugins
- [ ] macOS: no hosting tests, no editor embedding, no macOS build
- [x] LV2 plugins: Turtle reader (no lilv), ports and params, MIDI atoms, worker, state, presets
      (bundle and user), sidechain, latency port
- [ ] LV2 plugin UIs, `state:loadDefaultState`, `log:log`
- [ ] AU plugins
- [ ] Plugin sidechain inputs and multi-output instruments
- [x] Soundbank library: SF2, SFZ and WAV-folder banks with licence and attribution, linked from
      the user's disk or downloaded on request from a vetted catalog (CC0 / CC-BY, hash-checked,
      archives unpacked without running anything); projects link banks by id and report a missing
      one with a way to fetch it again; MCP tools, a Soundbanks tab in the browser
- [x] Soundbank discovery: a scraper for free and open-source soundbanks (FreePats, SFZ
      Instruments, Musical Artifacts) that lists candidates with their licence classified and its
      evidence, from the UI, MCP and `nervess soundbanks discover`; robots.txt, rate limit, cache
- [ ] More discovery sources (archive.org collections, GitHub sample libraries, Pianobook)
- [x] `Nervess Soundbank`: a CLAP and VST3 instrument over the library (bank, preset, fetch as
      parameters)
- [ ] Soundbank plugin editor (the bank browser inside the plugin window), MIDI mapping of the
      pitch wheel in the VST3 build, 7z archives in downloads, streaming big SoundFonts

## Agents (MCP)

- [x] MCP over HTTP (`/mcp`) and stdio: tracks, clips, notes, devices, presets, mixer, sends,
      groups, sections, tempo map, takes and live input
- [x] Music helpers: keys and scales, chords, progressions, voicings, harmony, melodies,
      euclidean rhythms, grooves, drums, humanise, quantise, melodic transforms
- [x] Listening by measurement: renders, spectrum, loudness, masking and mix issues with fixes,
      resonances, master checks against delivery targets, reference comparison and matching
- [x] Sound in words: `apply_adjective` (brighter, warmer, more space...), `describe_sound`
- [x] Taste profile learnt incrementally from the action log; an inbox for the human's requests
- [x] Agent kit: a Claude Code plugin, example agents in Python and TypeScript, an agent guide
- [x] Connecting an MCP client in one step: `nervess mcp-config --install` registers the
      studio with Claude Code, and the app's Connect sheet copies the JSON for other clients

## Server, files and command line

- [x] HTTP API and WebSocket updates (a burst of edits sends the project once), PROTOCOL.md
      with a protocol suite over real sockets
- [x] Project files: versioned save/open, autosave and recovery, a backup of each replaced
      version, recent projects; user presets, chain presets, templates and favourites
- [x] MIDI import/export with the tempo map; WAV import; WAV bounce of the mix and stems
- [x] `nervess`: render (loudness targets, sections, stems, watch), call MCP tools on files,
      analyse, convert, image, diff, replay, validate, log, play, serve, doctor, completions
- [x] Access control: an auth token, Host and Origin checks, CORS and a body size limit, so the
      studio can bind beyond 127.0.0.1 (`--bind`, `--token`)
- [x] A config file (`config.toml`: port, bind, data dir, token, audio device and buffer,
      plugin paths, autosave, log), overridden by flags
- [x] Autosave on idle and on an interval, crash-safe saving, recovery of unsaved work in the UI
- [x] Linked clips: copies that share one pattern, made unique on demand
- [ ] MP3/OGG import and export; FLAC export from the UI (the CLI renders FLAC)

## Desktop and distribution

- [x] Tauri 2 desktop app running the studio in-process; Linux AppImage and .deb (with AppStream
      metadata), Windows .msi and setup .exe; a single server binary with the UI inside
- [x] Release workflow on `v*` tags with checksums; a headless smoke test of the Linux bundles
- [ ] macOS app and server builds
- [ ] Auto-update; signed Windows installers

## UI (professional, dense)

- [x] Transport bar with CPU/DSP gauge, File and View menus, tap tempo, metre, snap, master
- [x] Playlist: tracks, clips, markers, loop region, song overview, cut/copy/paste, split, join,
      duplicate, time edits, audio waveforms, groups, track colours
- [x] Piano roll: draw/move/resize, velocity lane and ramps, scale lock, chords and harmony,
      quantise with swing, glue/chop, arpeggiate/strum, clipboard, ghost notes
- [x] Mixer: strips, sends and returns, inserts moved by drag, meters, word boxes for macros
- [x] Device rack: generated knobs, presets, A/B, faces for synths and drum grids, sound macros,
      parameter filter, markers for where you usually leave a knob
- [x] Browser (devices, presets, samples), Presets, Meters, Action log with a taste view and
      privacy controls, agent inbox, Agent panel (what the agent does live, accept or reject),
      command palette, undo history, context menus
- [x] Keyboard map with rebinding; themes (Graphite, Midnight, Ember, Daylight)
- [x] A menu bar (File, Edit, View, Insert, Track, Transport, Help); a start page with recent
      projects, genre templates and the demo songs; previous versions of a project to restore
- [x] A first-run welcome (audio output status, demo songs, the start page) with a five-step
      tour, reopened from Help → Show welcome screen again
- [ ] The manual's pages in the Help menu, and choosing the audio device from the welcome
- [ ] Audio output settings in the UI (device and buffer size; inputs are in the Input tab)
- [ ] Screen-reader support beyond accessible names; a UI scale setting

## Documentation

- [x] Device pages and the MCP reference generated from the code (`docs/tools/docgen`, with a
      `--check` mode)
- [x] User manual per panel, agent guide with a tested walkthrough, developer guide, a CLI page
      whose examples are run, CHANGELOG
- [x] A [troubleshooting](manual/troubleshooting.md) page with a section per `nervess doctor`
      check, kept in step with doctor by a test
- [ ] Keyboard shortcuts page generated from the UI's keymap (hand-written today)
- [ ] Manual pages for export, automation, plugins and the newer panels
- [ ] Nothing runs docgen's `--check` while GitHub Actions is off
