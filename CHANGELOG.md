# Changelog

What has changed in nervess-studio, grouped by area. Pull request numbers are in brackets; the
full list is `git log --oneline`. Add a line under **Unreleased** in the PR that makes the change
(new devices, tools, commands, panels, user-visible fixes); internal refactors can skip it.

## Unreleased (0.1.0)

### Project model and commands
- Every edit is a `studio_core::Command` run through `Session::execute`, with undo/redo and an
  action log of who did what (skeleton).
- Device string data (`SetDeviceData`) for instruments [#5] and effects [#71]; hosted plugins
  keep their state in `Device::data` [#65].
- Arrangement markers: add, move, rename, colour, remove [#70].
- Sidechain source on effects: `Device::sidechain`, `SetSidechain` [#73].
- Send/return buses: `TrackKind::Return`, `Track::sends`, `SetSend`/`RemoveSend` [#140].
- Projects and commands round-trip floats exactly through JSON [#90]; commands reject NaN
  levels, NaN loop regions and clip spans that overflow [#93].

### Engine
- Offline renderer with sample-accurate notes, mixer and master chain; allocation-free sync of
  the project into the renderer [#8].
- Realtime playback: controller/processor over lock-free rings, meters, cpal output [#39]; a live
  hook on the audio thread and play with count-in [#125].
- Audio clips play: sample cache, offset, gain, fades, Hermite resampling [#100].
- Send/return routing [#140]; plugin delay compensation across tracks [#156].
- A sorted note index per track instead of scanning every clip each block [#92]; denormals
  flushed around every rendered block [#85].
- Fixes: notes on a block boundary were dropped [#89]; renders from far before the start or for
  absurd lengths crashed the studio [#87].

### Instruments
- `synth.basic` (reference subtractive), `synth.poly` (Juno-style, BBD chorus, OTA filter) [#13],
  `synth.mono` (Minimoog-style, ladder filter, glide, legato) [#28], `synth.prophet`
  (Prophet-5-style, poly-mod, sync, unison) [#62].
- FM: `synth.fm4` (4 operators, 8 algorithms) [#20], `synth.dx` (DX7-style 6 operators, 32
  algorithms, rate/level envelopes) [#51].
- Chip: `synth.chip` (NES 2A03) [#17], `synth.gameboy` (DMG) [#37], `synth.sid` (C64 SID) [#58];
  headroom so chords stay under full scale [#84].
- `synth.drums` (synthesised 808/909, 10 kits) [#30], `synth.sampler` (WAV multisamples, loops,
  filter) [#75].
- `synth.wave` (PPG-style wavetable) [#63], `synth.strings` (Solina-style string machine) [#33],
  `synth.organ` (tonewheel drawbars, rotary speaker) [#41].

### Effects
- Modulation: `fx.chorus` (BBD Juno I/II/I+II), `fx.ensemble` [#10], `fx.flanger`, `fx.phaser`
  [#21], `fx.rotary` (Leslie 122/147) [#129]; tempo sync for the chorus's Free LFO [#124].
- Time: `fx.delay` (stereo/ping-pong, tempo sync) [#25]; reverbs `fx.spring`, `fx.plate` [#112]
  and `fx.hall` (80s digital hall on an 8-line FDN) [#134].
- Dynamics: `fx.compressor` (VCA/FET), `fx.gate` [#22], `fx.limiter`, `fx.utility` [#26],
  `fx.transient`, `fx.deesser` [#59], `fx.multiband` [#66].
- Tone: `fx.eq` (parametric), `fx.vintage_eq` [#11], `fx.filter` (multimode, LFO, envelope)
  [#48], `fx.exciter` [#116].
- Mastering EQ: `fx.pro_eq`, eight bands (bell, shelves, 12-48 dB cuts, notch, band pass, tilt)
  each on stereo, mid or side, with a global gain scale.
- Colour: `fx.bitcrush`, `fx.drive` [#35], `fx.lofi` [#43], `fx.tape` [#54]; oversampled
  saturation in the vintage EQ, filter drive and FET compressor [#115].
- `fx.gate` lookahead (up to 10 ms): the gate is open before a hit lands instead of chopping
  its attack; the drum presets use 2 ms.
- Sidechain listen on `fx.compressor` (SC Listen) and `fx.gate` (Key Listen): hear the
  filtered key the detector hears, to tune its filters.
- `fx.gate` Flip: shut while the key is loud, open while it is quiet, for keyed ducking; a
  Keyed Duck preset.
- `fx.limiter` true peak mode: a 4x inter-sample estimate keeps the ceiling after D/A and
  encoding, for 4 samples more latency.
- Fix: `fx.tape` reports the delay its wow and flutter add, so delay compensation lines it up;
  every effect's reported latency is now checked against its real delay [#354].

### Plugin hosting
- Plugin registry, cached scanner and engine fallback for `clap:`/`vst3:` kinds [#9].
- CLAP host [#24] and VST3 host [#47]: describe, load, activate, notes and parameters.
- Plugins are scanned in a subprocess; those that crash it are blocked [#122]. Integration test
  against real CLAP/VST3 plugins [#102].

### MCP server
- Groundwork: plans, argument and name resolution, resources, prompts [#7].
- Tracks, clips and notes tools with compact note text [#32]; devices and mixer tools with
  params by name, presets, `find_devices` [#55].
- Music theory: keys, chords, progressions, parts, drums, humanise, quantise [#68].
- Taste tools and a markdown export of the profile [#64].
- Analysis: `analyze_mix`, `spectrum` [#86]; `render_track`, `key_hint`, `snapshot_render`,
  `compare_renders` [#108]; `describe_project`, prompts and reference resources [#105].
- MCP over stdio on any reader and writer (`nervess-studio --stdio`) [#104].
- Fixes: a panicking tool answers an error instead of taking the studio down [#94];
  `analyze_mix` far into the song aborted the studio [#101].

### Server and files
- HTTP API split into route modules; transport, `/api/event`, the UI served at `/` [#4].
- Versioned project files with autosave and recent projects [#16]; a newer autosave is recovered
  on open [#60].
- MIDI import/export [#29], WAV bounce of the mix and stems [#38], audio sample import [#49].
- `studio-server` as a library: start/run in-process, platform data directory [#76].

### Action log and taste
- Replay on a shadow project [#6]; queries, sessions and rotation [#19]; undo/redo, JSONL export,
  edit counts and undone agent steps [#69].
- Taste profile learnt from the action log [#36], with recency weighting, parts and note ranges
  per instrument [#74].
- Privacy: pause logging, forget a time range; `replay_log` tool [#113].
- Taste events for loop region on play, metronome and the solo shortcut [#114].

### UI
- Widgets (knob, pan knob, fader, meter, toggle, select, number drag) [#12]; shell with API
  client, store, resizable layout, editor tabs, shortcut registry, theme [#14].
- Transport bar [#31]; command palette (Ctrl+K) and an auto snap that follows the zoom [#67];
  keyboard map with a searchable help overlay [#72]; knobs take typed values [#61].
- Playlist: canvas arrangement, clip editing, loop region, playhead [#23]; split, rename, track
  keys, saved zoom [#45]; track header pan and meter [#53]; markers [#78, #98]; MIDI and WAV drops
  [#50, #57]; audio clip waveforms [#118].
- Piano roll: note editor with velocity lane, snap and scales [#34]; chord stamp, note functions,
  inspector, ghost notes, follow [#46]; cached tiles for long clips [#144].
- Device rack: generated params and presets [#15]; picker, preset stepping, randomise,
  copy/paste [#56]; editor faces for FM synths and synth front panels [#77]; drum machine step
  grid [#117].
- Mixer: channel strips and master [#18]; add, reorder, colour, peaks, typed fader values [#52].
- Browser: devices by category, search, presets, add by double-click or drag [#40].
- Action log panel: live list with actor and kind filters [#42].
- Fix: devices added from the UI show their name, not their kind [#91].

### Platforms, tests and tooling
- Windows: device-name-safe file stems, portable test paths, a Windows CI job [#79].
- `studio-bench`: stress project, budget report, criterion benches, real-time-safety test [#83].
- `studio-e2e`: server smoke test [#82]; every device renders cleanly at defaults, extremes and
  presets [#97]; the server end to end over HTTP, WebSocket and MCP [#103]; property tests for
  every command and undo/redo [#99]; an MCP session that makes a 16-bar track [#107].
- Playwright suite against a running studio [#88].

### Documentation
- User manual [#132]; developer guide and agent guide [#157]; README feature overview and a
  roadmap ticked to what has landed [#121].
