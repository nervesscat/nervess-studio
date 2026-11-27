# Troubleshooting

When something does not work (no sound, no UI, a plugin or a keyboard the studio does not
see), **run `nervess doctor` first**. It looks at this install the way the studio does and
lists anything that needs attention, each with a link to the section below that explains it.

```sh
nervess doctor                           # or, from the checkout: cargo run -p studio-cli -- doctor
nervess doctor --data ~/my-studio-data   # the same --data you start the studio with
nervess doctor --no-audio                # skip opening the audio device
nervess doctor --format json             # the same report for scripts and agents
```

A healthy report looks like this (your paths and numbers differ):

```text
nervess 0.1.0 on linux/x86_64

- Data: /home/me/.local/share/nervess-studio (writable), action log 18233 bytes, 3 recent projects, 1 autosaves
- Audio: default at 48000 Hz
- Audio outputs: default, pipewire, USB Audio
- CLAP plugins: 2 files in /home/me/.clap
- VST3 plugins: 0 files in no folders found
- UI: ui/dist
- Devices: 40 instruments, 60 effects, 900 presets; 120 MCP tools

No problems found.
```

Each problem it finds is one line under **Problems:**, ending in
`(see docs/manual/troubleshooting.md#doctor-<check>)`. In `--format json` the same problems are
in `findings`, each with `check` (the id below), `message` and `see`.

Doctor checks the install, not a song: it does not open a project, and it does not look at MIDI
inputs. For those, see [Common problems](#common-problems).

## What doctor checks

<a id="doctor-data-folder"></a>
### Data folder (`data-folder`)

**The line:** `- Data: <path> (writable), action log <n> bytes, ...`. The problem
`the data folder <path> is not writable` means doctor could not create the folder or write a
file in it.

The data folder holds the action log, autosaves, recent projects, imported samples and
bounces (see [Getting started](getting-started.md#the-data-dir)). If the studio cannot write
there, edits are not logged, nothing is autosaved and recent projects are not remembered.

**Fix:**

- Check you asked about the right folder: doctor uses `--data <dir>` if you give it, else the
  platform default (it does not read the studio's `config.toml`, so if that sets `data_dir`,
  pass the same folder with `--data`) : `$XDG_DATA_HOME/nervess-studio` or `~/.local/share/nervess-studio` on
  Linux, `~/Library/Application Support/nervess-studio` on macOS, `%APPDATA%\nervess-studio`
  on Windows. Give doctor the same `--data` you give `nervess-studio`.
- Make the folder yours and writable (`ls -ld <path>`; on Linux/macOS `chown`/`chmod` it), or
  start the studio with `--data` (or `data_dir` in `config.toml`) pointing at a folder you can
  write, e.g. `nervess-studio --data ~/nervess-data`.
- A full disk or a read-only mount gives the same message: free space, or pick another folder.

The rest of the line is information: the action log's size, how many recent projects and how
many autosaves there are. Autosaves are how you get work back after a crash (see
[Files](files.md)).

<a id="doctor-action-logging"></a>
### Action logging (`action-logging`)

**The line:** `(paused)` after the action log size, and the problem
`action logging is paused (agents learn nothing from this session)`.

Logging was paused from the [Action log](action-log.md) panel (or by an agent or the HTTP
API, `POST /api/log/privacy {"paused": true}`). While paused, nothing is written to
`actions.jsonl`: no edits, plays or feedback, so agents cannot learn your taste from this
session. Undo still works; it does not depend on the log. Pausing is a choice, so this is only
a reminder.

**Fix:** if you meant to pause, nothing to do. Otherwise, in the Action log panel's header click
**Logging off** so it reads **Logging on**. With the studio stopped, the pause is the file
`actions.paused` next to `actions.jsonl` in the data folder: deleting it resumes logging.

<a id="doctor-audio-output"></a>
### Audio output (`audio-output`)

**The lines:** `- Audio: <device> at <rate> Hz`, or `none (<reason>)`, or `not checked` with
`--no-audio`; then `- Audio outputs: <name>, <name>, ...`, every output device the system
offers, and `- Audio APIs: alsa (default), jack (not running)`, the audio APIs the studio can
play through (`jack` is JACK or PipeWire's JACK, the lowest latency on a PipeWire desktop; it
reads `not running` when no JACK server answers). The problem is `no audio output (<reason>): play and the studio use a silent clock`.

Doctor opens the **system's default output device** at its default configuration. The studio
opens the device and buffer size you configured (below), else the same default. When opening
fails, the studio still runs: play moves the playhead on a silent clock at 48 kHz and you hear
nothing. Renders (`nervess render`, File → Export audio) do not need a device and still work.
Doctor does not read the studio's `config.toml`: if you configured a device, doctor's `Audio:`
line still tests the default, and the `Audio outputs:` list tells you whether your device's
name is there.

The reasons you may see:

| Reason | Meaning and fix |
| --- | --- |
| `audio output: no output device` | The system reports no default output. Plug in or enable a sound card or headphones, pick a default output in the system's sound settings, and on Linux check that PipeWire/PulseAudio (or ALSA) is running (`aplay -l` lists ALSA cards). In a container, a VM or over SSH there is often no device at all: use `--no-audio` and bounce to WAV instead. |
| `audio output: ...` (any other device error) | The device is there but would not open: often another program holds it exclusively (a raw ALSA `hw:` device, a Windows exclusive-mode app). Close that program, or route both through the system mixer (PipeWire/PulseAudio). If the studio itself is running, doctor's own attempt can fail for the same reason: stop the studio or run doctor with `--no-audio`. |
| `audio output: unsupported sample format ...` | The device only offers a sample format the engine does not write (it handles f32, f64, i16, i32 and u16). Choose another device (below), or let the system mixer convert. |
| `built without the audio feature` | This `nervess` was built with `--no-default-features`. Rebuild with the default features (the `audio` feature; ALSA headers `libasound2-dev libjack-jackd2-dev pkg-config` on Linux). The studio's own `audio` feature is on by default too. |

**Choosing the device and buffer size:** in the studio's config file, or with flags (which win
over the file):

```toml
# config.toml: ~/.config/nervess-studio/ (or $XDG_CONFIG_HOME/nervess-studio/) on Linux and
# macOS, %APPDATA%\nervess-studio\ on Windows, or the file --config / NERVESS_STUDIO_CONFIG names
[audio]
device = "USB Audio"   # an output by name, as doctor's "Audio outputs:" lists them
buffer_size = 256      # frames; default: the profile's (256, or 1024 in Draft)
```

```sh
nervess-studio --audio-device "USB Audio" --buffer-size 256
```

A name that matches no device falls back to the system default, and the studio says so on
stderr (`no device named "..."; using the default device`): check the hover text of the CPU
gauge for the device it really opened. A buffer size the device cannot do is clamped to the
range it supports. Both are read when the output opens, so change them and restart the studio
(reopening, below, opens the same device again).

**Reopening the output** after you change something, without restarting: click the **CPU**
gauge in the transport bar. Its tooltip says what the studio plays on (`Silent clock (no audio
device: <reason>)` when there is none) and how many dropouts there have been. Over HTTP:
`POST /api/audio {"action": "reopen"}`; `GET /api/audio` answers
`{device, sample_rate, channels, fallback, cpu_load, xruns, stalled}`. When a device stops
calling back for a while, the studio reopens it by itself.

**On purpose:** `nervess-studio --no-audio`, `NERVESS_STUDIO_NO_AUDIO=1` or `enabled = false`
under `[audio]` in `config.toml` runs on the silent clock, for headless machines and tests.
Doctor does not know about any of these; use `nervess doctor --no-audio` there.

<a id="doctor-realtime"></a>
### Realtime scheduling (`realtime`)

**The line:** `- Realtime: audio thread <policy> <priority> (via <how>); rtprio limit <n>,
rtkit installed, groups audio, realtime`, or `audio thread at normal priority (...)`, or
`audio thread not checked` with `--no-audio`. The problems are `the audio thread cannot get
realtime priority, ...` (nothing on this system allows it) and `the audio thread runs at normal
priority (<why>)` (it tried and failed).

The audio callback has to finish every few milliseconds whatever else the machine does, which
on Linux takes the realtime scheduler (`SCHED_FIFO`). The studio promotes its audio thread, and
the worker threads it waits on, itself: directly when the user may (root, `CAP_SYS_NICE`, or an
`RLIMIT_RTPRIO` above 0), else by asking RealtimeKit (rtkit, the service PipeWire uses) through
`busctl`. Under JACK or PipeWire's JACK the sound server's thread is realtime already
(`via already`). `NERVESS_NO_REALTIME=1` turns the promotion off (`via off`).
On Windows the audio thread is raised to time-critical priority (`policy time_critical`,
`via direct`), since WASAPI does not register its thread with MMCSS.

To make it possible:

- **Arch:** `pacman -S realtime-privileges` and `usermod -aG realtime $USER`, then log out and
  in again (the limit applies to new logins); or `pacman -S rtkit`.
- **Debian/Ubuntu:** `apt install rtkit`, or add `@audio - rtprio 95` and `@audio - memlock
  unlimited` to `/etc/security/limits.d/audio.conf` and `usermod -aG audio $USER`.
- `busctl` (systemd) has to be on the PATH for the rtkit route.

`ulimit -r` shows the realtime priority limit of a shell.

<a id="doctor-plugin-folders"></a>
### Plugin folders (`plugin-folders`)

**The lines:** `- CLAP plugins: <n> files in <folders>` and the same for VST3 and LV2. This check is
information only: it never raises a problem, since having no plugins is fine.

Doctor lists the standard folders that exist, and how many plugin files are in them. The
studio looks first in the folders you add with `[plugins] paths` in `config.toml` or
`--plugin-path <dir>` (repeatable); doctor does not read those, so a plugin there is found by
the studio but not counted by doctor. The standard folders, in order:

| | CLAP | VST3 | LV2 |
| --- | --- | --- | --- |
| Any OS | each folder in `CLAP_PATH` | each folder in `VST3_PATH` | each folder in `LV2_PATH` |
| Linux | `~/.clap`, `/usr/lib/clap`, `/usr/local/lib/clap` | `~/.vst3`, `/usr/lib/vst3`, `/usr/local/lib/vst3` | `~/.lv2`, `/usr/lib/lv2`, `/usr/local/lib/lv2`, `/usr/lib/<arch>-linux-gnu/lv2`, `/usr/lib64/lv2` |
| macOS | `~/Library/Audio/Plug-Ins/CLAP`, `/Library/Audio/Plug-Ins/CLAP` | `~/Library/Audio/Plug-Ins/VST3`, `/Library/Audio/Plug-Ins/VST3` | `~/Library/Audio/Plug-Ins/LV2`, `/Library/Audio/Plug-Ins/LV2` |
| Windows | `%LOCALAPPDATA%\Programs\Common\CLAP`, `%COMMONPROGRAMFILES%\CLAP` | `%LOCALAPPDATA%\Programs\Common\VST3`, `%COMMONPROGRAMFILES%\VST3` | `%LOCALAPPDATA%\Programs\Common\LV2`, `%COMMONPROGRAMFILES%\LV2` |

**A plugin you installed does not show up:**

- `no folders found` or `0 files`: it is installed somewhere else. Move it into one of the
  folders above, add its folder with `--plugin-path` / `[plugins] paths`, or add it to `CLAP_PATH` / `VST3_PATH` / `LV2_PATH` (a path list, `:`-separated on
  Linux/macOS, `;` on Windows) in the environment you start the studio from.
- The file is counted but the plugin is not in the [Browser](browser.md): the studio scans at
  start; ask an agent to run the MCP tool `rescan_plugins` after installing, or restart the
  studio. `list_plugins` also lists files that failed to scan or are blocked, with the reason.
  A plugin that crashes the scanner is blocked so it cannot take the studio down;
  `unblock_plugin` scans it again.
- Only CLAP and VST3 are hosted. AU, LV2 and VST2 are not, and doctor does not count them.

<a id="doctor-ui"></a>
### The UI (`ui`)

**The line:** `- UI: <folder>`, `embedded`, or `not built`. The problem is
`the UI is not built (cd ui && pnpm build), so the server serves no UI`: opening
`http://127.0.0.1:7340` answers 404, and the studio's startup line says `UI not built`.

**Fix:**

- Build it: `cd ui && pnpm install && pnpm build` (writes `ui/dist`; needs Node.js and pnpm, see
  [Getting started](getting-started.md#install)).
- Or point at a build elsewhere: `nervess-studio --ui <dir>`, or `NERVESS_UI_DIR=<dir>`.
- Or build one file that carries the UI: `pnpm build` first, then build the studio with
  `--features embed-ui`.

Doctor looks where the studio looks without `--ui`: `$NERVESS_UI_DIR`, then `ui/dist` under the
current folder, then `ui/dist` of the checkout it was built from. If you start the studio with
`--ui <dir>`, doctor may say `not built` while the studio serves your folder; run doctor with
`NERVESS_UI_DIR=<dir>` to check that folder. MCP and the HTTP API work without a UI.

<a id="doctor-devices"></a>
### Devices and MCP tools (`devices`)

**The line:** `- Devices: <n> instruments, <n> effects, <n> presets; <n> MCP tools`. This is the
built-in catalogue this build carries (plugins are not counted here), and the number of tools
agents get over [MCP](mcp.md). It is information only and never raises a problem.

If it is much smaller than you expect, the `nervess` you ran is an older build than your
checkout: rebuild it (`cargo install --path crates/studio-cli`, or use
`cargo run -p studio-cli -- doctor`). A project that names a device this build does not have
shows that device's stored values as plain numbers in the [Device rack](device-rack.md);
`nervess devices` lists what this build has.

## Common problems

### No sound

Go down the list until you hear something:

1. **Is there an output?** Hover the **CPU** gauge in the transport bar. If it says
   `Silent clock`, the studio has no device: see [Audio output](#doctor-audio-output) (and
   check you did not start it with `--no-audio` or `NERVESS_STUDIO_NO_AUDIO=1`). After fixing
   it, click the gauge to reopen the output.
2. **Is it the right device?** The tooltip names the device. Without a configured device the
   studio plays on the system's default output; to play on your headphones or interface, set
   `[audio] device` in `config.toml` or start with `--audio-device "<name>"` (names as
   `nervess doctor` lists them under `Audio outputs:`), see [Audio output](#doctor-audio-output).
3. **Does the song make sound?** A track needs an instrument and a clip with notes under the
   playhead. Check mute and solo on the track headers and in the [Mixer](mixer.md) (a solo
   elsewhere silences this track), the track and master faders, and that the instrument and
   its effects are not bypassed (the power button in the [Device rack](device-rack.md)).
4. **Does it render?** `nervess render song.nervess` (or File → Export…) writes a
   file and reports its peak. A render with sound and a silent playback means the problem is
   the output, not the song; a silent render means the song.
5. **Is the system muted?** Check the system volume and the device's own mixer
   (`alsamixer` on Linux).

### Crackles, clicks and dropouts (xruns)

A dropout (xrun) is a block of audio the engine did not finish before the device needed it.
The **CPU** gauge in the transport bar flashes and shows a count when they happen, and its
tooltip says `<n> dropouts since the output opened` (`xruns` in `GET /api/audio`).

What helps, roughly in order:

- **Run a release build.** A debug build (`cargo run -p studio-server`) is many times slower:
  for playing, use `cargo run --release -p studio-server` or an installed release binary.
- **Lower the load:** see [High CPU](#high-cpu) below. Dropouts start well before 100%.
- **A bigger buffer:** set `buffer_size` under `[audio]` in `config.toml`, or start with
  `--buffer-size <frames>` (try 512, then 1024; more frames means more latency when playing
  live). Without it the studio uses the profile's size (256 frames, 1024 in Draft). Restart the studio after the
  change. The system's own buffer (PipeWire's quantum, the driver panel on Windows) can limit
  what the device accepts.
- **Other programs:** a busy machine, power saving or a browser playing video can starve the
  audio thread. Plug in the laptop, close what you do not need.
- **Rendering threads:** tracks render in parallel on up to 4 threads by default. On a machine
  that is busy with other work, setting `NERVESS_AUDIO_THREADS=1` (or 2) before starting the
  studio can make timing steadier; on an idle one, more threads usually help.

Clicks that are in the song itself (they are in a render too) are not xruns: look for notes
that start or end abruptly, a very short envelope attack or release, or clipping on the master.

### High CPU

The **CPU** gauge is the share of the audio deadline the engine needs to render each block:
green under 60%, amber under 90%, red above, where dropouts are near. It is DSP load, not the
machine's total CPU.

- Use a release build (see above).
- Find the expensive devices: [PERFORMANCE.md](../PERFORMANCE.md) lists what each built-in
  instrument and effect costs on one core. Polyphonic synths with many voices or unison,
  reverbs and oversampled distortion cost the most.
- Bypass what you are not listening to (the power button in the [Device rack](device-rack.md)),
  or remove it; play fewer voices at once.
- Bounce a finished part to audio (File → Export audio, with stems) and import it as an audio
  clip; there is no freeze button in the UI yet.
- `NERVESS_AUDIO_THREADS` sets how many threads render tracks (see above).

The UI itself (a browser tab) is separate from the engine: a slow UI with a low gauge is the
browser, not the audio.

### MIDI keyboard not detected

Doctor does not check MIDI inputs. Work through these:

1. **Is this build able to see hardware?** Real MIDI (and audio) inputs need the studio built
   with the `hardware` feature, which is **off by default**:
   `cargo run --release -p studio-server --features hardware`. Without it the **Input** tab
   says `Built without hardware input support` and lists no ports.
2. **Does the system see it?** On Linux, `aconnect -l` (or `amidi -l`) should list the
   keyboard; on macOS, Audio MIDI Setup; on Windows, Device Manager. If it is not there, it is a
   cable, power or driver problem outside the studio.
3. **Connect it.** Open the **Input** tab (Alt+6, in the bottom area). Each MIDI port has an
   **On/Off** switch: click it to connect. A keyboard plugged in after the studio started
   appears after **Rescan**. The activity light flashes on every message the studio receives;
   if it stays dark while you play, the studio hears nothing from that port. A connected
   controller that is unplugged and plugged back in reconnects by itself; one you switched off
   stays off.
4. **Choose where it plays.** Notes go to the armed instrument tracks (● in the track header);
   with none armed, to the track you last played on or selected. The track needs an instrument.
5. **Knobs do nothing?** Controllers only move what you map: right-click (or Alt-click) a knob
   or fader, choose MIDI learn, and move the control. Mappings are listed in the Input tab.

No keyboard at hand: the **⌨** button in the transport bar plays notes from the computer
keyboard (A W S E D F T G Y H U J K O L P ;, Z/X octave, C/V velocity), with or without the
`hardware` feature.

### Something else

- **The desktop app is not on port 7340:** something else (another studio with a different
  `--data` dir, say) had it, so the app took a free port. `studio.lock` in the data folder says
  which; `nervess-studio --stdio` finds it from there. Free 7340 and restart, or pin a port with
  `--port <n>`.
- **`port 7340 on 127.0.0.1 is in use`** when starting: another studio is already running (open
  it at that address), or pick another port with `--port <n>` (`--port 0` picks any free one).
- **The UI says `Offline: reconnecting…`:** the studio process is not running or is on another
  port; start it, or open the address its startup line prints.
- **Recording:** see [Recording](recording.md), including the latency settings for recordings that sit late.
