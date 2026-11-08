# Plugins (CLAP and VST3)

Next to its built-in devices the studio hosts third-party **CLAP** and **VST3** instruments and
effects. A hosted plugin is a device like any other: it sits in a track's
[device rack](device-rack.md), its parameters are knobs generated from what the plugin
reports, its moves are undoable commands, and its state is saved with the project.

## Where the studio looks

Plugins are found by a scan of these folders, in order (a folder listed twice counts once):

1. The folders in `plugins.paths` in the config file, and `--plugin-path <dir>` (repeatable):

   ```toml
   [plugins]
   paths = ["~/plugins", "/opt/audio/plugins"]
   ```

2. `CLAP_PATH` and `VST3_PATH` (lists of folders, like `PATH`).
3. The standard folders:

| OS | CLAP | VST3 |
| --- | --- | --- |
| Linux | `~/.clap`, `/usr/lib/clap`, `/usr/local/lib/clap` | `~/.vst3`, `/usr/lib/vst3`, `/usr/local/lib/vst3` |
| Windows | `%LOCALAPPDATA%\Programs\Common\CLAP`, `%COMMONPROGRAMFILES%\CLAP` | `%LOCALAPPDATA%\Programs\Common\VST3`, `%COMMONPROGRAMFILES%\VST3` |
| macOS | `~/Library/Audio/Plug-Ins/CLAP`, `/Library/Audio/Plug-Ins/CLAP` | `~/Library/Audio/Plug-Ins/VST3`, `/Library/Audio/Plug-Ins/VST3` |

The scan goes up to six folders deep (vendors nest them) and reads `.clap` files and `.vst3`
bundles. macOS hosting is not tested yet (see the [roadmap](../ROADMAP.md)); AU and LV2 are not
supported.

## Scanning, and plugins that crash

- Each file is described in a separate **scanner process**, so a plugin that crashes or hangs
  while loading takes down the scanner, not the studio. That file is then **blocked**: listed
  with the reason, and never loaded in the studio until it changes or you unblock it.
- Results are cached per file with its modification time, in `~/.cache/nervess-studio/plugins.json`
  on Linux (`%LOCALAPPDATA%\nervess-studio\plugins.json` on Windows, or the file
  `NERVESS_STUDIO_PLUGIN_CACHE` names). A rescan only loads new and changed files; a file that
  failed is not tried again until it changes.
- After installing or removing a plugin, rescan. Today that is the agents' `rescan_plugins` MCP
  tool (ask one: *"rescan my plugins"*); restarting the studio also picks up new files. The
  MCP tools `list_plugins` (with failures and blocked files), `block_plugin` and
  `unblock_plugin` manage the rest. There is no plugin manager in the UI yet.
- Deleting the cache file makes the next scan start over.

## Using a plugin

Scanned plugins appear in the [Browser](browser.md) and the rack's device picker with the
built-in devices, under their kind: `clap:<plugin id>` or `vst3:<class id>`. Add them the same
way: double-click, drag onto a track, or **+ Instrument** / **+ Effect** in the rack. Agents use
the same kinds with `create_track` and `add_effect`.

- **Parameters** are the plugin's own: CLAP values in the plugin's units, VST3 values 0–1 unless
  the plugin gives steps. Automation lanes can target them like any device parameter
  ([Automation](automation.md)).
- **State**: the studio stores the plugin's state in the project every couple of seconds while
  it changes, and before each save, so a project reopens with the sound you dialled in.
- **Editor windows**: the studio runs a plugin main thread for callbacks, timers and editor
  windows (X11 on Linux, HWND on Windows). Moves made in a plugin's own editor become ordinary
  undoable edits, one undo step per gesture. A button to open an editor from the rack is not
  there yet.
- **Latency** a plugin reports is compensated across tracks, as for built-in devices.
- **Presets**: hosted plugins list no presets in the studio's preset browser yet; use the
  rack's A/B compare and save chains or user presets of your own.

## When a plugin is missing

A project that uses a plugin this machine does not have still opens: the device keeps its
stored values (shown as editable numbers in the rack) and its saved state, but is not loaded:
a missing instrument is silent. The studio reports the load failure once on its console.
Install the plugin and restart (or rescan), and it sounds again with its state. Run
`nervess doctor` to see what the install sees, and the
[MCP reference](mcp/README.md) for the plugin tools.
