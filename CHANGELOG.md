# Changelog

What has changed in nervess-studio, grouped by area. Pull request numbers are in brackets; the
full list is `git log --oneline`. Add a line under **Unreleased** in the PR that makes the change
(new devices, tools, commands, panels, user-visible fixes); internal refactors can skip it.

## Unreleased (0.1.0)

### MCP
- The desktop app listens on port 7340 when it is free (a free port otherwise), or on `--port` /
  the config file's `port`, so an MCP client registered once at `http://127.0.0.1:7340/mcp`
  survives app restarts. `nervess-studio --stdio` relays to the studio running in its data dir
  (found through `studio.lock`, also after a restart) instead of refusing to start; `studio.lock`
  is documented as the way to find a running studio.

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
- Recording, takes, MIDI mappings and metronome in the project: `RecordMidi`/`RecordAudio`,
  `SelectTake`/`RemoveTake`, `AddMidiMapping`, `SetMetronome` [#80]; channel mode CCs
  (120-127) cannot be mapped [#438].
- Automation lanes for track volume and pan, master volume and device params [#150];
  duplicate track and time edits take automation with them [#352].
- Clips: trim the start from the left edge and an audio clip gain line [#179]; track freeze
  plays a frozen track's pre-rendered audio instead of its devices [#217].
- Note transforms as one command: transpose, quantize, legato, velocity, reverse, stretch
  [#347]; `MoveTime` [#385].
- Takes: `JoinClips` joins audio clips that are pieces of one take [#398]; a split, a cut by a
  time edit or a join commits the playing take [#502]; `CompTakes` builds one performance from
  the best parts of a clip's takes [#744].
- Linked clips that share one pattern, and make unique [#670]; clip controller lanes (pitch
  bend, aftertouch and CC curves inside MIDI clips) [#676].
- Audio clips: fade curves, reverse, normalize, DC removal and a gain envelope [#680];
  automatic crossfades where clips on one track overlap [#753]; consolidate, bounce and
  zero-crossing trims [#855].
- Meter changes: time signature changes through the song [#790].
- Commands refuse NaN and infinity, so every accepted command can be logged and replayed [#811].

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
- Tracks render in parallel on a real-time-safe worker pool (stress project ~2x faster on 4
  threads) [#119]; silent tracks sleep until their next note [#192]; offline renders skip
  unheard tracks and analysis flushes denormals (`analyze_mix` ~4x faster) [#682].
- Realtime sample loading on a background thread [#218]; instrument latency counts in delay
  compensation [#259].
- Every device takes every parameter without allocating [#276]. Fix: the renderer clamps
  device params to their range [#331].
- Synced LFOs lock to the song position [#403]; instruments hear where the transport is
  (`Instrument::set_position`) and sequencers never sleep [#721].
- Noise restarts on reset, so a song bounced twice gives the same file [#446]; effects sound
  the same at any block size [#473].
- Monitor controls (mono, dim, cut) for the speakers [#432]; DSP peak load and overload count
  [#460]; gain-reduction meters for the limiter, gate, de-esser, multiband and glue [#454], the
  channel strip and the opto leveler [#464].
- The transport clock follows the tempo map and a typed time seeks [#505]; a seek or count-in
  that is not finite cannot wedge the transport [#539].
- Offline renders report progress and can be cancelled [#487]; relative sample paths resolve
  next to the project in the live engine [#470] and in bounces and renders [#550].
- Sample-rate and buffer-size changes while running: every device sounds the same at every
  rate [#843].
- `studio-dsp`: an offline time-stretch / pitch-shift engine [#694].
- Per-device and per-track CPU meters: each instrument, effect, track and the master chain's
  share of the block deadline, measured in the renderer and streamed with the meters.
- The transport stops by itself at the end of the last bar that holds a clip when no loop
  region is playing (`Project::song_end_beats`); the playhead stays there and effect tails ring
  out as after Stop. A recording, a start at or past the end and an empty project run on, and
  so does a transport the song's end was edited behind (until Stop, or until the end is ahead
  again). `nervess play` keeps its own range and tail.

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
- `synth.additive` (K5 / Fairlight-style) [#277] with a Custom shape drawn per harmonic
  [#379]; `synth.vector` (Prophet VS-style) [#283]; `synth.cz` (Casio CZ phase distortion)
  [#293].
- `synth.obx` (OB-X/OB-Xa-style, SEM-style filter) [#306], `synth.cs80` (dual-layer, IL/AL
  filter envelopes, ring mod) [#341], `synth.memorymoog` (three VCOs per voice) [#445],
  `synth.matrix` (Matrix-6-style, 10-slot modulation matrix) [#478].
- `synth.acid` (TB-303-style, accent and slide) [#466], `synth.odyssey` (ARP Odyssey-style
  duophonic) [#474], `synth.sh101` (sub-osc mixer, auto portamento, arp) [#484],
  `synth.taurus` (bass pedals) [#567], `synth.monopoly` (four VCOs, Sync and X-Mod) [#568],
  `synth.proone` (Direct/Wheel mod panel) [#580].
- `synth.alphajuno` (6-voice DCO, Hoover unison) [#571], `synth.jx8p` (Cross Mod, chorus)
  [#598].
- `synth.drumsampler` (16 pads with tune, decay, pan, level, choke, filter and reverse) [#300],
  kit folders loaded onto the pads [#388]; `synth.drummachine` (16 sample or 808/909 pads with
  a pattern sequencer) [#844].
- Wave: stereo spread and velocity to wave position [#298], mono legato with glide [#317], LFO
  shapes, delayed fade-in and vibrato [#345].
- Voice modes and arps: Mono arpeggiator [#418], FM4 Mono/Legato and portamento [#448] (a Mono
  retrigger takes the new key's rate scaling [#553]), DX voice mode and portamento [#472] and
  arpeggiator [#576].
- Organ pedal-bass split [#393]; chip duty sequences [#423], shared with Game Boy [#462];
  drums accent [#500]; Poly velocity to filter [#535]; Strings four-stage phaser [#557].
- Sampler: overlapping zones layer, take turns or alternate at random [#340]; pitch envelope,
  velocity to start, per-zone tune/gain/pan [#433]; S950 and Mirage retro modes for the sampler
  and drum sampler [#660].
- Clean outputs: a DC blocker on Juno, Prophet, FM4 and SID [#563]; Mono's filter is AC-coupled
  [#704]; the shared Adsr is declicked and stolen voices crossfade [#851].
- Presets: more for Wave, Game Boy and Strings [#253], Drums, DX, FM4 and SID [#327], Basic,
  Mono, Organ, Poly and Prophet [#353], three more LM Kit kits [#452]; every preset levelled
  and rendered by a test [#338].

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
- New: `fx.freeze` (granular freeze / smear) [#255], `fx.gated_verb` [#257], `fx.dimension`
  [#285], `fx.ce1` [#295], `fx.univibe` [#303], `fx.freqshift` [#349], `fx.doubler` [#362],
  `fx.wah` [#399], `fx.imager` [#416], `fx.console` [#420], `fx.expander` [#428],
  `fx.multi_chorus` [#429], `fx.barberpole` [#459], `fx.formant` [#475], `fx.comb_filter`
  [#520], `fx.ladder` [#521], `fx.filter_seq` [#522], `fx.biphase` [#532], `fx.swell` [#585].
- Ring Mod and Frequency Shifter get a tempo-synced LFO [#510]; the spring tank sounds the same
  at every sample rate [#818]; two mastering limiter and two transient shaper presets [#452].
- No zipper under automation: dynamics [#800], EQ [#816] and saturation [#868] smooth their
  gains, thresholds and trims.
- Faster: `DelayLine` without bounds checks (plate -42%, hall -14%) [#413].

### Plugin hosting
- Plugin registry, cached scanner and engine fallback for `clap:`/`vst3:` kinds [#9].
- CLAP host [#24] and VST3 host [#47]: describe, load, activate, notes and parameters.
- Plugins are scanned in a subprocess; those that crash it are blocked [#122]. Integration test
  against real CLAP/VST3 plugins [#102].
- Running plugins get a control side: callbacks, latency restarts, editor edits, state [#154].
- Windows: plugins find the DLLs they ship [#169, #224].
- Plugin editor windows behind the `editor` feature (X11 on Linux, HWND on Windows) [#214]; a
  plugin thread services hosted plugins and records their editor edits [#377].
- CLAP: `clap.thread-pool` [#658]; pitch wheel, mod wheel and the playing transport reach
  plugins [#688]. Hosted effects take a sidechain (VST3 aux buses, CLAP non-main inputs) [#718].
- LV2 hosting with a Turtle reader [#785], fast on big bundles, main channels by port group
  [#888]. An in-tree CLAP plugin the host is tested against [#653].
- Soundbank library (`studio-soundbank`): SF2, SFZ and WAV-folder banks with their licence and
  attribution, linked from the user's disk or downloaded on request from a vetted catalog (CC0
  and CC-BY sets; size cap, SHA-256, https only, archives unpacked without running anything and
  without escaping their folder); `soundbank:<id>/<file>` paths in the multisampler; projects
  link banks (`LinkSoundbank`, `UnlinkSoundbank`) and report a missing one with `Fetch again`;
  MCP tools `list_soundbanks`, `search_soundbanks`, `add_soundbank`, `download_soundbank`,
  `remove_soundbank`, `soundbank_programs`, `assign_soundbank`, `soundbank_status`,
  `soundbank_credits`; renders list the credits owed; a Soundbanks tab in the browser.
- Soundbank discovery: a scraper for free and open-source soundbanks with source adapters for
  FreePats, the SFZ Instruments catalogue and Musical Artifacts. It reads robots.txt, paces its
  requests, caches pages and names itself generically; each candidate's licence is classified
  (open / restricted / unclear) with the page and line it came from; candidates join the library
  without duplicates on re-runs and are never downloaded unless asked (open ones with a direct
  link only). From the Soundbanks tab (**Find free banks**, **Found**), the MCP tools
  `discover_soundbanks` and `soundbank_sources`, and `nervess soundbanks discover|sources|list`.
- Acoustic sample sets: 12 more catalog entries (upright piano, concert harp, double bass,
  clarinet, tenor sax, tuba, nylon guitar, ukulele, MuldjordKit drums, tubular bells, timpani; CC0
  or CC-BY, pinned hashes), 7z archives in the library, and the SFZ controller start values
  (`locc`/`hicc`, `_oncc`, `sw_default`); the sources and what was rejected are in
  `docs/developer/sample-sources.md`.
- Starter sample sets ship with the app (about 30 MB: upright piano, harp, clarinet, tenor sax,
  nylon guitar, ukulele, xylophone): `bundle-banks` fetches them at release/package build from
  their pinned URLs and checks their SHA-256 (a mismatch fails the build; offline it warns and the
  sets stay downloads). The desktop bundles, the Arch package and the single binary
  (`embed-banks`) carry them; the library lists them as installed and the sampler loads them
  with no network.
- `Nervess Soundbank` (`studio-soundbank-plugin`): a CLAP and VST3 instrument that browses the
  library, downloads a bank when asked and plays it (presets, velocity layers, round robins,
  loops).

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
- Live tools: metronome, controller mappings, takes and recordings [#190].
- Presets: tools for user presets, chain presets and templates [#265]; `master_chain` builds a
  mastering chain in one step [#247] and falls back to `fx.pro_eq` and `fx.widener` [#508].
- Mix analysis and fixes: `compare_to_reference` [#289], `analyse_mix_issues` and `fix_mix`
  [#329], `find_resonances` and `tame_resonances` [#390], `check_master` [#407], `gain_stage`
  [#411], `translation_check` [#467], mix snapshots [#501], `check_phase` [#577],
  `stereo_map` [#595]; `spectrum` and `analyze_mix` give a peak and crest per band [#499].
- Stereo and keying: `place_in_stereo` [#516], `set_sidechain` and `duck` [#538].
- Song: `get_tempo_map`, `set_tempo_map` [#342]; `group_tracks`, `set_track_group`, `ungroup`
  [#376]; `move_section`, `duplicate_section` [#385]; `set_loop` [#422]; `duplicate_clip`
  takes a target track [#447]; note edits take `all_named` [#439]; `get_notes` answers
  step-grid rows [#455].
- Music: `melodic_transform` augmentation, diminution, sequences and variations [#381];
  `apply_groove` [#431]; `revoice_chords` [#534]; `slice_clip`, `transients_to_midi`,
  `slice_to_sampler` [#797]; `load_sample`, `list_factory_samples` [#490].
- Sound: `describe_sound` [#574]; `describe_project` says how each track sounds [#626];
  `macro_taste` [#507]; the `tweak_sound` prompt [#566].
- Taste and inbox: `studio://taste` reads the incrementally learnt profile and
  `studio://taste/profile` serves it as JSON [#278]; `suggest_from_taste` gives the scale
  [#437]; an `answer_inbox` prompt and `studio://inbox` [#436].
- `open`, `new` [#400] and `new_from_template` [#810] stop the transport like the UI's; a save
  tells the UI [#400]. Prompts and the theory reference cover the newer music tools [#477]; the
  instructions name the newer tools [#564].
- Fixes: a session it never gave answers 404 [#440]; `render_track` and `analyze_mix` hear
  grouped tracks [#479]; a message that is not a request answers Invalid Request [#489].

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
- `/api/devices` lists device presets [#44]; HTTP routes for user presets, chains and
  templates [#248].
- A config file (port, bind, data dir, audio device/buffer, plugin paths, autosave) [#311]; an
  auth token, Host and Origin checks, CORS and a body size limit [#344]; `--help`, `--version`
  and a taken port says what to do [#346]. Fix: an edit no longer deadlocks against the
  live-input loop [#698].
- Saving: each save keeps the version it replaces in `Backup/` [#369]; autosave on idle and on
  an interval with crash recovery [#671]; crash-safe writes [#691]; golden fixtures of every
  format ever saved [#712]. Recent projects can be removed or cleared [#569].
- MIDI files carry the tempo map [#417] and clip controller lanes [#893]; DAWproject import and
  export [#678]. Fix: a WAV bounce to a folder lands inside it, named after the project [#526].
- `nervess`: `replay` [#392], `call` and `tools` [#406], `completions` and `man` [#414], `play`
  [#441], `log` [#468], `convert` (WAV/FLAC) [#482], `image` [#512], `stems` [#530], `serve`
  [#531], `doctor` [#540], `tempo` [#555], `export-midi` [#594], `info` [#603], `ls` [#608],
  `new --template` and `templates` [#616].
- `nervess analyze` takes many files with delivery checks that exit 1 [#424], loudness per
  section and a short-term curve [#496]; `nervess render --split-sections` [#451], several
  projects and `--watch` [#518], title/artist/tempo tags [#547]; `nervess run --keep-going`
  [#600]; `devices --kinds` [#646], `tools --names` [#648], `diff --stat` [#649]; a closed
  pipe ends quietly [#492].

### Live input and recording
- `studio-io`: live MIDI and audio input, recording, metronome and MIDI learn [#185], served at
  `/api/io` on the realtime engine [#186]; record, metronome, keyboard piano, an Input tab, MIDI
  learn and takes in the UI [#189].
- A recording lands however the transport stops [#336]; All Notes Off releases every live note
  and mode messages are never learnt [#370]; transport panic releases held and pedalled notes
  [#421]; unplugged controllers reconnect by themselves [#386].
- Mackie Control and HUI codecs [#675]; controller scripts for focused-device knobs, drum pads
  and transport buttons [#710]; Capture MIDI lands the last phrase played while not recording
  [#778].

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
- A line cut by a crash or garbled bytes loses only that line [#297]; queries by track, session
  and the last few minutes [#339]; commands say when they join an undo step, so the log replays
  exactly [#661].
- Taste: a tune that dwells on its first bass note reads in that mode [#471]; the markdown
  profile opens with what to start from and avoid [#527]; learn from one project, a few, or
  only since a reset [#654].

### Sound macros
- `apply_adjective` takes phrases like "a bit brighter and much wider" and reports `at_limit`
  [#383]; `steps_left` [#442]; listen before or after [#517]; a position to go to [#589]; a
  group's word reaches its tracks [#599]; more space turns up sends to reverb and delay returns
  [#630].
- Track and master macros on the rack with a box to say it in words [#396]; drag a macro for
  how much [#465], Ctrl-click to set a position [#592]; each macro [#561] and card [#578] shows
  where the sound sits; a word box on every mixer strip [#542]; sends move from the rack and
  mixer [#638], with status lines that say which [#641]; a group's macros reach its tracks
  [#644]; sound macros in the command palette [#488]; the action log reads macros in words
  [#593].
- New words: drier, narrower, cleaner, thinner [#549]. Tables for new devices [#419, #442,
  #528] (hosted plugins read by name and range [#528]); words checked by ear and fixed where
  they missed [#480, #605, #611, #619, #622].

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
- Presets panel for device presets, chains and templates [#249], as an editor tab (Alt+4)
  [#269]; Revert after an audition undoes only the preset [#476]; File › Save as template
  [#748].
- Meters panel for the master: levels, clip hold, correlation, spectrum, loudness [#395]; an
  Agent panel showing what the connected agent does, with accept or reject [#657]; a menu bar
  [#681]; a status bar with save state, disk, rate and buffer, CPU and xruns [#702].
- Playlist: automation lanes [#350]; cut clips and paste onto the selected track [#364]; menus
  to duplicate N times, join, transform notes and colour tracks [#402]; N or Insert makes a
  clip at the playhead [#802]; an arranger lane of sections [#822]; audio fades, crossfades and
  clip processing [#829]; take lanes to comp [#834]; a tempo lane with bar lines that follow
  meter changes [#890]; dense clip previews paint faster [#307].
- Piano roll: an automation lane [#191]; velocity ramp, select by pitch, invert selection
  [#323]; Glue and Chop [#498]; Fold view and Drum map mode [#672].
- Audio clip editor with waveform, fades, curves, gain line and envelope [#784]; a 4×4 drum
  sampler pad editor with drag-and-drop samples and kits [#866].
- Device rack: param filter, changed-from-default markers, group fold and reset [#318]; the
  wheel edits EQ Q and compressor knee [#316]; curves read out the handle under the pointer
  [#401]; a live gain-reduction meter on the compressor [#367] and opto [#503]; delay echoes
  and reverb decay views [#629].
- Mixer: drag an insert onto another strip to move it, Alt-drag to copy [#380]; a short panel
  scrolls the strips [#662].
- Command palette: add tracks, devices with a preset and presets [#387]; recent entries first
  [#434]; the unbroken query ranks first [#529].
- Context menus on piano-roll notes and device cards [#304]; typed values take a decimal comma
  [#624]; an agent inbox toast when an agent answers [#497]; Action Log pause and forget [#168].
- Files: "Recover unsaved work?" and autosave settings [#689]; File › Open lists the demo songs
  [#765]; Save as asks before replacing another project's file [#596]; files dropped outside the
  playlist import at the playhead [#878].
- Fixes: rack and mixer send command types in snake_case [#27]; gain reduction kept in meter
  frames [#509]; Delete track and clip Rename… work [#515]; late replies no longer override
  newer edits in the piano roll [#556] or playlist [#573]; layout fixes for the action log
  [#686, #768], transport [#766], file lists [#767] and presets toolbar [#769].

### Platforms, tests and tooling
- Windows: device-name-safe file stems, portable test paths, a Windows CI job [#79].
- `studio-bench`: stress project, budget report, criterion benches, real-time-safety test [#83].
- `studio-e2e`: server smoke test [#82]; every device renders cleanly at defaults, extremes and
  presets [#97]; the server end to end over HTTP, WebSocket and MCP [#103]; property tests for
  every command and undo/redo [#99]; an MCP session that makes a 16-bar track [#107].
- Playwright suite against a running studio [#88].
- Agent kit: a Claude Code plugin with the MCP server and a workflow skill [#222].
- e2e: piano roll and device rack by mouse [#335]; flaky waits fixed [#238, #321].
- Desktop: AppStream metainfo and icons in the .deb [#333], a full Linux icon set [#842];
  `--help`/`--version` exit [#513]; a splash, an error window and a no-audio prompt [#683]; ask
  to save before closing [#782]; window state remembered [#805]; MPRIS media keys [#852].
- A release workflow on `v*` tags and a Makefile for one-command dev and install [#290]; dev
  builds optimised for real-time audio [#652].
- Checks: a realtime-safety detector for every device and preset (no allocation or syscall)
  [#673, #770]; `studio-qa` measures every built-in device with limits and a report [#705]; a
  signal-quality sweep at 44.1/48/96 kHz and buffers 16..2048 [#719]; a soak test (`make soak`)
  [#757]; a 100-track, 500-device scale budget [#789].
- Demos: five songs made through the MCP with a render test [#137]; an acid house song and a
  script that rebuilds every demo [#382].
- Agent kit: example agents over the HTTP MCP [#384], plugin commands for composing, mixing,
  remixing, sound design and the inbox [#409]; a TypeScript example [#558].

### Documentation
- User manual [#132]; developer guide and agent guide [#157]; README feature overview and a
  roadmap ticked to what has landed [#121].
- Generated device pages and MCP reference with a CI check [#111]; `docs/QA_REPORT.md` [#198].
- Agent guide: setup in Claude Code and Desktop, every tool, prompts and resources [#252], a
  tested walkthrough [#279], sound in words [#449], the plugin's commands and example agents
  [#570].
- A manual page for the `nervess` command line [#456], in the README and architecture [#524];
  manual pages for sound macros [#419, #566, #640]; the `studio-engine` README [#361];
  `qa-report.md` with the producer journeys [#804].
