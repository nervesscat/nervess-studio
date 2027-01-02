# nervess-studio user manual

nervess-studio is a DAW for humans and AI agents: a studio process (Rust) that holds the
project, renders audio and serves a browser UI and an MCP server. Every edit, from you or an
agent, is one undoable step and lands in the action log.

| Page | What it covers |
| --- | --- |
| [Getting started](getting-started.md) | Install, run the studio, open the UI, make and hear a first sound. |
| [The window](window.md) | Layout, panes and splitters, editor tabs, status bar, command palette, keyboard map, layout presets. |
| [Transport bar](transport.md) | File/View menus, undo, play/stop/loop, position, tempo, tap, metre, snap, master. |
| [Playlist](playlist.md) | Tracks, clips, ruler, loop region, markers, zoom, drag and drop. |
| [Piano roll](piano-roll.md) | Drawing and editing notes, chords, scales, quantise, note functions, velocity. |
| [Mixer](mixer.md) | Channel strips, faders, pan, mute/solo, inserts, master. |
| [Routing](routing.md) | Outputs, groups, sends, returns, sidechains, stereo tools, track delay, delay compensation, the routing matrix. |
| [Device rack](device-rack.md) | A track's instrument and effect chain: parameters, presets, faces. |
| [Plugins](plugins.md) | CLAP and VST3: where the studio looks, scanning and blocked plugins, state, editors, missing plugins. |
| [Sound macros](macros.md) | Brighter, warmer, more space...: changing a sound in words, on a device or a whole track. |
| [Browser](browser.md) | Finding instruments, effects and presets and adding them. |
| [Presets](presets.md) | Device presets, chains and templates: search, favourites, apply, audition, save. |
| [Meters](meters.md) | Master levels, clip hold, loudness, correlation, spectrum. |
| [Agent panel and inbox](agent-panel.md) | What the connected agent does live, accept or reject; asking an agent for something. |
| [Automation](automation.md) | Values that change over the song: lanes for volume, pan and any device parameter, drawn in the playlist and piano roll, or written by agents. |
| [Export](export.md) | Mix, stems and MIDI out of the studio, from the UI and `nervess`, and delivery loudness targets. |
| [Sample browser and library](sample-browser.md) | The built-in sample library, your folders, tempo/key columns, synced previews, tags, kits. |
| [Action log](action-log.md) | Who did what, filters, undo, export. |
| [Your taste](taste.md) | What the studio learns about your taste, the Taste profile tab (pin, forget, reset, export, delete), what agents do with it. |
| [MIDI hardware](midi.md) | Controllers in (routing, monitor), hardware synths out (external instruments), MIDI clock and sync, MIDI files. |
| [Hardware controllers](controllers.md) | Keyboards, pads and control surfaces: scripts, focused-device knobs, Mackie Control and HUI, writing your own script. |
| [Warping audio](warping.md) | Audio clips that follow the tempo: stretch modes, warp markers, quantize, transpose and formants. |
| [Recording](recording.md) | Live MIDI and audio recording, record modes, punch and pre-roll, latency, takes and comping. |
| [Files](files.md) | Projects, autosave and recovery, MIDI import/export, WAV bounce, audio import; HTTP endpoints. |
| [Running the studio](server.md) | The config file, audio output (host, device, rate, buffer), opening the studio to other machines, logs, stopping. |
| [Command line](cli.md) | `nervess`: new, edit (tools and command scripts), render with a loudness target, analyse, MIDI, validate, diff, replay. |
| [Keyboard shortcuts](shortcuts.md) | Every binding, by context. |
| [Agents (MCP)](mcp.md) | Connecting Claude Code, Claude Desktop or another MCP client. |
| [Troubleshooting](troubleshooting.md) | Run `nervess doctor` first; no sound, crackles, high CPU, MIDI keyboard, plugins, UI not built. |

Elsewhere:

- [Instruments and effects](devices/README.md): one page per built-in device.
- [MCP tool reference](mcp/README.md): every tool the studio offers agents.
- [Agent guide](../agents/README.md): how an agent should work in the studio.
- [Developer docs](../developer/README.md): architecture, crates, contributing.

## Words used in this manual

- **Beat**: a quarter note in 4/4; positions and lengths are in beats. The position display
  shows `bar:beat:tick` (96 ticks per beat), counting from 1.
- **Command**: one edit (add a note, set a parameter). The UI and agents send commands; a group
  sent together is one undo step.
- **Track**: an *instrument* track (one instrument, MIDI clips) or an *audio* track (audio
  clips). Each has a bus: volume, pan, mute, solo and an effect chain. The **master** bus has
  volume and effects.
- **Data dir**: where the studio keeps its files (see [Getting started](getting-started.md#the-data-dir)).
