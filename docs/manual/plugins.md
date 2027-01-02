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
- After installing or removing a plugin: File → **Look for new plugins**, **Look again** on the card
  of a missing one, or ask an agent (*"rescan my plugins"*, the `rescan_plugins` MCP tool). What is
  new appears in the browser at once. The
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
stored values and its saved state, but is not loaded: a missing instrument is silent, a missing
effect passes the sound through. A message names what is missing, and the device is marked ⚠ in
the playlist, the mixer and the rack.
Install the plugin and restart (or rescan), and it sounds again with its state. Run
`nervess doctor` to see what the install sees, and the
[MCP reference](mcp/README.md) for the plugin tools.

## Nervess Soundbank in another DAW

The studio ships an instrument plugin, **Nervess Soundbank**, in CLAP and VST3. It plays the
soundbank library in any host that loads CLAP or VST3 instruments (Reaper, Bitwig, Ardour and
the rest): pick a bank, play it, record it. It is the same multisampler the studio uses, so SF2,
SFZ and WAV-folder banks sound as they do in the studio. Design: [soundbanks](../developer/soundbanks.md).

**Installing.** The `.deb` and the Arch package install it to the standard folders:

| File | Path |
| --- | --- |
| CLAP | `/usr/lib/clap/Nervess Soundbank.clap` |
| VST3 | `/usr/lib/vst3/Nervess Soundbank.vst3/` (the bundle, with `Contents/<arch>/Nervess Soundbank.so`) |

Rescan plugins in the host afterwards. The **AppImage** cannot install system-wide, so it does
not carry the plugin: install the `.deb` or the Arch package, or build it from a checkout with
`make plugin` (on Linux), which leaves `build/plugins/Nervess Soundbank.clap` and
`build/plugins/Nervess Soundbank.vst3` to copy into `~/.clap` and `~/.vst3`. Windows and macOS
installers do not include the plugin yet. It is packaged on Linux only for now (the script
skips macOS), and Tauri's Windows bundles have no file-install map for `Common Files\VST3` and
`Common Files\CLAP` yet, so Windows is a follow-up.

**Using it.** Add *Nervess Soundbank* as an instrument on a track. Its parameters, in the
host's own list:

- **Bank** picks the soundbank by its place in the list the plugin shows: `1` is the first bank,
  `2` the next, and so on; `0` ("As saved") keeps the bank that is selected, which is the one the project saved until you choose another. The list is in id order,
  except that when the list has more than 128 banks, the banks on this machine come first in
  it, so `1` is then the first of those. The list holds 128 banks at most. A new instance has no saved bank, so it plays the first
  bank on this machine (the first in the list that is on disk) until you choose another. Banks
  that are not on disk say so in their name.
- **Program** picks a preset of a SoundFont (`0`, "As saved", keeps the preset that is selected).
- **Fetch** downloads the selected bank when it is not on disk, from its source and within its
  licence (the same rule as the studio's **Get**). It needs a network connection.
- The rest are the multisampler's own knobs (gain, envelope, filter, ...), as the studio shows them.

The starter sets the studio ships come with the package. The plugin looks for them in
`nervess-studio/soundbanks` up to five folders above its own file, so the installed plugin finds
them at `/usr/lib/nervess-studio/soundbanks`. A copy outside `/usr/lib`, such as a `make plugin`
build copied into `~/.clap`, finds none of them from its own location (a host installed beside
the package's folders still finds them, through the studio's own rule). Point
`NERVESS_SOUNDBANKS_DIR` at the full path of a folder that holds them (`build/soundbanks` after
`make bundle-banks`) to use them. When the package's sets are found, the plugin uses that folder
for its starter sets and does not read `NERVESS_SOUNDBANKS_DIR` for them, so a set the package does
not ship is then not found in that variable's folder. A package installed under a
folder whose path is not UTF-8 is not used for its sets either, because the sampler reads sample
paths as text: Fetch downloads a set, or point `NERVESS_SOUNDBANKS_DIR` at a folder with a text
path. The rest of the library is read from the studio's data folder:
`$XDG_DATA_HOME/nervess-studio` when `XDG_DATA_HOME` is set, else `~/.local/share/nervess-studio`
on Linux (`~/Library/Application Support/nervess-studio` on macOS, `%APPDATA%\nervess-studio` on
Windows). To use another folder, set `NERVESS_DATA_DIR` in the environment of the host, for example
when the studio runs with `--data`.

**Not in this version:** the plugin has no editor window (the host's generic parameter view is
the interface), and the VST3 build takes no pitch or mod wheel (CLAP takes MIDI).
