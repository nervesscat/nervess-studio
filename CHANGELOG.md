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
- Gestures: a controller sweep or drag is one undo step (`Session::execute_gesture`) [#106].
- Tempo map: tempo changes in the project, followed sample-exactly by the engine [#130].
- Track groups: folder tracks that mix their tracks through their own bus [#136].
- Duplicate track with its devices, clips and mixer [#203]; insert, remove and duplicate time
  across every track [#155]; split and join clips [#309].
- Device kinds are checked: unknown or misplaced kinds are rejected [#201].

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
- The server plays through the realtime engine, with a silent clock when there is no device
  (`--no-audio`) [#110]; the output reopens on request or when it stalls [#254];
  stop-and-return [#301].
- Sidechain keys get their source's post-effects, pre-fader signal [#200]; hosted instruments
  report latency [#215]; notes are chased when playing from inside one [#287].
- Streaming BS.1770-4 / EBU R128 loudness meter [#242]; master correlation, balance, width and
  a 31-band spectrum [#262]; meters hold peaks until reset [#260].
- Live pitch bend and mod wheel (`POST /api/wheels`) [#312].
- Safety: a NaN or infinity mutes the block and resets the devices, live [#272] and offline
  [#310]; effects forget everything on reset [#256]; time, modulation and space effects sweep
  without clicks [#266]; a new effect starts at its parameters [#159].
- Faster: polyphase oversampler [#152], control-rate FDN modulation (hall -41% CPU) [#258],
  quiet multiband bands skip their dB maths [#176].
- Per-device and per-track CPU meters: each instrument, effect, track and the master chain's
  share of the block deadline, measured in the renderer and streamed with the meters.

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
- `synth.drumkit` (LM Kit, early-80s PCM with a 909 hybrid) [#151], `synth.amiga` (Paula 8-bit,
  ProTracker style) [#163].
- Poly: stereo unison [#146], tempo-synced Juno arpeggiator [#296], mono/legato with portamento
  [#343]. FM4 unison [#143]; FM4 and Prophet get the shared arpeggiator [#372].
- Pitch bend and mod wheel for Poly, Mono, Prophet, FM4 and DX [#284]; velocity to filter on
  Mono and Prophet [#171].
- DX: keyboard level scaling, pitch EG, key sync [#177], algorithm labels for the FM face [#188].
- Chip instruments: period-stepped glide, mono/legato, a fuller arpeggiator [#139]; SID gets
  them too [#305].
- Drums: per-pad pan, choke groups, five more presets [#267]. Sampler: synthesised factory
  samples and an SP-1200 / MPC60 / 8-bit mode [#251]. Strings: four more presets [#172] and a
  brass section [#291]. Wave: an SSM-style ladder mode [#221].
- Headroom so full-velocity chords stay under full scale on Organ, Juno and FM4 [#123]; every
  FM and analog preset audible and releasing [#193].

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
- New: `fx.channel_strip` [#120], `fx.amp` with a cabinet block [#127], `fx.glue` [#128],
  `fx.shimmer` [#148], `fx.vibrato` [#142], `fx.tremolo` [#158], `fx.ringmod` [#220],
  `fx.tape_echo` [#135], `fx.ducker` [#202], `fx.clipper` [#174], `fx.opto` [#175],
  `fx.dynamic_eq` [#184], `fx.ms_eq` [#233], `fx.master_limiter` (true-peak) [#229],
  `fx.vocoder` [#232], `fx.widener` [#243], `fx.pitch` [#231], `fx.beat_repeat` [#244],
  `fx.pro_eq` (eight bands, mid/side) [#363].
- Sidechain keys on compressor and gate [#167], multiband [#170] and glue [#239].
- Hall freeze holds its level [#182]; delay freeze holds the repeats [#366].
- Ten factory presets each for bitcrush, ensemble, gate, limiter, de-esser and multiband [#250];
  every effect's params, presets [#275] and latency [#354] are checked.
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
- Running plugins get a control side: callbacks, latency restarts, editor edits, state [#154].
- Windows: plugins find the DLLs they ship [#169, #224].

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
- Mixing: sends in `mix`, a post-chain master fader, idempotent `unsolo_all` [#126].
- Files: MIDI import/export, bounce and sample import [#109], kept in step with the open file
  [#264]. Transport: `play`, `stop`, `seek`, `transport_status` [#133]; live `get_meters` and
  `audition` [#268]; hardware controllers: `list_controllers`, `assign_controller`,
  `focus_controllers` [#761].
- Song: `set_song`, `arrange` [#145]; `set_sections`, `list_sections` [#209]; time edits [#309].
- Music: `write_euclid`, `write_melody`, `melodic_transform` [#282]; `name_chords`, `harmonize`
  [#332]; chord spelling and the full quality list [#208]; `tempo_hint` [#270];
  `load_dx_sysex` [#165]; `apply_adjective` (brighter, warmer, more space...) [#308].
- Plugins: `list_plugins`, `rescan_plugins`, `block_plugin`, `unblock_plugin` [#181].
- Taste: `suggest_from_taste` [#131]; `remix_this` and `sound_design` prompts, taste and recent
  actions as resources [#230]; the agent inbox for the human's requests [#245].
- `analyze_mix` and `spectrum` measure tracks before the master chain [#147]; true peak and LRA
  [#242]; clearer, rounded replies [#149].
- `get_cpu`: the heaviest devices and tracks right now, as a share of the audio deadline.
- Fixes: parse errors answered over HTTP [#241] and stdio [#197]; MCP over stdio tested end to
  end [#180].

### Server and files
- HTTP API split into route modules; transport, `/api/event`, the UI served at `/` [#4].
- Versioned project files with autosave and recent projects [#16]; a newer autosave is recovered
  on open [#60].
- MIDI import/export [#29], WAV bounce of the mix and stems [#38], audio sample import [#49].
- `studio-server` as a library: start/run in-process, platform data directory [#76].
- WebSocket: a burst of edits sends the project once [#227]. Every failure answers `{error}`
  [#299]; locks survive a panicking handler [#319]; `/api/render` logs a render event [#183].
- Privacy controls over HTTP [#166]. `PROTOCOL.md` and a protocol suite over real sockets [#236].
- The `embed-ui` feature carries the built UI inside the binary [#246]; a Tauri 2 desktop shell
  [#96].
- User presets, chain presets, project templates and favourites [#223].
- `nervess`, a command-line tool to render, script, analyse, convert and validate projects
  [#337], with loudness targets [#358] and `nervess diff` [#371].

### Action log and taste
- Replay on a shadow project [#6]; queries, sessions and rotation [#19]; undo/redo, JSONL export,
  edit counts and undone agent steps [#69].
- Taste profile learnt from the action log [#36], with recency weighting, parts and note ranges
  per instrument [#74].
- Privacy: pause logging, forget a time range; `replay_log` tool [#113].
- Taste events for loop region on play, metronome and the solo shortcut [#114].
- A taste view of what the human keeps, undoes and says [#141]; learnt incrementally [#205];
  minor keys told from their relative major [#153] and each project's scale [#274].
- Search by command type and event, export the shown entries [#288]; keyboard cursor, undo back
  to an entry, relative times [#326]; different effects no longer folded together [#178].

### UI
- Widgets (knob, pan knob, fader, meter, toggle, select, number drag) [#12]; shell with API
  client, store, resizable layout, editor tabs, shortcut registry, theme [#14].
- Transport bar [#31]; command palette (Ctrl+K) and an auto snap that follows the zoom [#67];
  keyboard map with a searchable help overlay [#72]; knobs take typed values [#61].
- Playlist: canvas arrangement, clip editing, loop region, playhead [#23]; split, rename, track
  keys, saved zoom [#45]; track header pan and meter [#53]; markers [#78, #98]; MIDI and WAV drops
  [#50, #57]; audio clip waveforms [#118].
- Piano roll: note editor with velocity lane, snap and scales [#34]; chord stamp, note functions,
  inspector, ghost notes, follow [#46]; cached tiles for long clips [#144, #199].
- Device rack: generated params and presets [#15]; picker, preset stepping, randomise,
  copy/paste [#56]; editor faces for FM synths and synth front panels [#77]; drum machine step
  grid [#117].
- Mixer: channel strips and master [#18]; add, reorder, colour, peaks, typed fader values [#52].
- Browser: devices by category, search, presets, add by double-click or drag [#40].
- Action log panel: live list with actor and kind filters [#42].
- Fix: devices added from the UI show their name, not their kind [#91].
- Mixer: return buses and sends with pre/post [#194]; device names in slots [#178]; Alt-click
  mute/solo for all, modifier-click resets [#286]; dB scale, narrow strips, clip light [#324].
- Piano roll: scale lock, chords from the scale, chord names, arpeggiate/strum/invert [#160];
  quantise strength and swing [#280].
- Device rack: keyboard shortcuts [#204]; wide cards scroll inside [#195]; your usual values on
  knobs [#206]; EQ, compressor and filter curves [#235, #302]; chip arp grid and wavetable stack
  [#294]; A/B compare [#281]; a macro strip of sound words [#360].
- Playlist: a song overview strip [#210]. Browser: a Samples section [#173].
- Themes: Graphite, Midnight, Ember, Daylight [#164]; rebindable shortcuts [#226]; context menus
  [#234]; an undo history overlay (Ctrl+Alt+Z) [#228]; toasts for every error and an Ask the
  agent box [#271, #334]; a CPU gauge with deadline load and dropouts [#292].
- CPU per track in the mixer strips and per device on the rack's cards.
- Accessible names on every dropdown [#162]. Fixes: the keyboard map's "+" key [#187]; a late
  note reply no longer overrides a newer selection [#368].

### Platforms, tests and tooling
- Windows: device-name-safe file stems, portable test paths, a Windows CI job [#79].
- `studio-bench`: stress project, budget report, criterion benches, real-time-safety test [#83].
- `studio-e2e`: server smoke test [#82]; every device renders cleanly at defaults, extremes and
  presets [#97]; the server end to end over HTTP, WebSocket and MCP [#103]; property tests for
  every command and undo/redo [#99]; an MCP session that makes a 16-bar track [#107].
- Playwright suite against a running studio [#88].
- Agent kit: a Claude Code plugin with the MCP server and a workflow skill [#222].
- e2e: piano roll and device rack by mouse [#335]; flaky waits fixed [#238, #321].

### Documentation
- User manual [#132]; developer guide and agent guide [#157]; README feature overview and a
  roadmap ticked to what has landed [#121].
- Generated device pages and MCP reference with a CI check [#111]; `docs/QA_REPORT.md` [#198].
