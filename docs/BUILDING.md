# Building and running

nervess studio is three things built from one checkout:

| What | Where | Output |
| --- | --- | --- |
| The studio server (`nervess-studio`): engine, HTTP API, MCP | `crates/` (the Cargo workspace) | `target/<profile>/nervess-studio[.exe]` |
| The UI | `ui/` (React + Vite) | `ui/dist/` |
| The desktop app: a Tauri 2 window around the server, which runs in-process | `src-tauri/` (its own Cargo workspace) | `src-tauri/target/release/bundle/…` |

`src-tauri` is deliberately **not** a member of the root workspace: `cargo build` and
`cargo test` at the root never compile WebKit/GTK or the Tauri stack.

## The soundbank plugin

`cargo build --release -p studio-soundbank-plugin` builds `libnervess_soundbank.so` (`.dylib`,
`nervess_soundbank.dll`), one library that is both a CLAP and a VST3 plugin. Install it as

- CLAP: copy it to `~/.clap/nervess-soundbank.clap` (any CLAP search path);
- VST3: make the bundle `Nervess Soundbank.vst3/Contents/x86_64-linux/Nervess Soundbank.so`
  (`x86_64-win/Nervess Soundbank.vst3` on Windows) under `~/.vst3/`.

It reads the studio's soundbank library from its data dir (`NERVESS_DATA_DIR`, else the studio's
default), so banks linked or downloaded in the studio show up in any host.

## Toolchain

- Rust stable (`rustup`, with `rustfmt` and `clippy`).
- Node 22+ and pnpm (`corepack enable`, or `npm i -g pnpm`); the pnpm version is pinned in
  `ui/package.json`.
- The Tauri CLI for desktop bundles: `cargo install tauri-cli --version '^2' --locked`, or run
  it without installing as `npx @tauri-apps/cli@2` (what CI does). Below, `cargo tauri` means
  either.

### Linux (Debian/Ubuntu)

```sh
# The server (ALSA, and JACK headers for cpal's JACK host, for audio output)
sudo apt-get install -y libasound2-dev libjack-jackd2-dev pkg-config
# The desktop app (WebKitGTK 4.1, GTK 3, tray/appindicator, bundling helpers)
sudo apt-get install -y libwebkit2gtk-4.1-dev libgtk-3-dev librsvg2-dev \
  libayatana-appindicator3-dev libxdo-dev libssl-dev file patchelf xdg-utils
```

Fedora: `alsa-lib-devel jack-audio-connection-kit-devel webkit2gtk4.1-devel gtk3-devel librsvg2-devel libappindicator-gtk3-devel
libxdo-devel openssl-devel`. Arch: `alsa-lib jack2 webkit2gtk-4.1 gtk3 librsvg libappindicator-gtk3
xdotool openssl`.

### Windows

- Rust with the MSVC toolchain (`rustup default stable-x86_64-pc-windows-msvc`) and the
  "Desktop development with C++" workload of Visual Studio Build Tools.
- WebView2 is part of Windows 10/11; the installers bootstrap it where it is missing.
- Audio goes through WASAPI (cpal's default Windows host): nothing extra to install. WASAPI
  is opened in shared mode (cpal has no exclusive mode); for the lowest latency, use ASIO.
- ASIO is an opt-in build, because Steinberg's SDK is not shipped with the source. With the
  `asio` feature the studio plays and records through ASIO whenever an ASIO driver is installed
  (the interface vendor's, or ASIO4ALL), and through WASAPI otherwise; `NERVESS_NO_ASIO=1`
  keeps such a build on WASAPI. At startup it says when it uses ASIO, or why it does not.

  ```powershell
  # The ASIO SDK (https://www.steinberg.net/asiosdk), unzipped, and LLVM for bindgen
  winget install LLVM.LLVM
  $env:CPAL_ASIO_DIR = "C:\sdk\asiosdk_2.3.3"
  cargo build --release -p studio-server --features asio   # the server
  cd src-tauri; cargo tauri build --features asio            # the desktop app
  ```

  `studio-engine`, `studio-server`, `studio-cli` and the desktop shell all have the `asio`
  feature; it does nothing on other platforms.
- The `.msi` is built with WiX and the setup `.exe` with NSIS; the Tauri CLI downloads both on
  first use. The setup `.exe` asks whether to install for the current user (no admin rights)
  or for everyone, and puts its shortcut in a "nervess studio" Start menu folder. The MSI's
  upgrade code is pinned in `tauri.conf.json` (`bundle.windows.wix.upgradeCode`): it must never
  change, or Windows treats the next version as a different app and installs it beside the old
  one instead of upgrading.

#### Checking Windows from Linux

There is no Windows machine in the loop, so Windows is checked by cross-compiling to
`x86_64-pc-windows-gnu` and running the test binaries under wine:

```sh
rustup target add x86_64-pc-windows-gnu
sudo apt-get install -y mingw-w64 wine xvfb   # wine and xvfb only for the test run
make ui-build                                 # the shell bundles ui/dist
make check-windows
```

`make check-windows` (`scripts/check-windows.sh`) runs clippy over the workspace and the desktop
shell for Windows, so `cfg(windows)` code is compiled and linted, then `cargo test --workspace`
with wine as the runner (under `xvfb-run` when there is no display: the plugin editor tests
open real Win32 windows). `WINDOWS_TESTS=0` compiles only; `WINDOWS_SHELL=0` skips the shell.
The shell's icon/manifest resource step uses mingw's `windres`, which `mingw-w64` provides.

Under wine, the C runtime is wine's, not Microsoft's: a test that differs only there (a libm
corner case, say) is a wine artefact, not a Windows bug, and should compare against a reference
that does not depend on the C runtime.

## The studio server and the UI (any platform)

```sh
cd ui && pnpm install && pnpm build && cd ..   # once, and after UI changes
cargo run -p studio-server                     # http://127.0.0.1:7340, serves ui/dist at /
```

Dev builds are optimised enough to play audio in real time: `[profile.dev]` in `Cargo.toml` is
`opt-level = 1` with no debug info, dependencies build at `opt-level = 2`, and the crates on the
audio path (`studio-dsp`, `studio-synths`, `studio-fx`, `studio-engine` at 3; `studio-device`,
`studio-host`, `studio-io` at 2) are named explicitly, because `[profile.dev.package."*"]` only
matches non-workspace packages. If a big project still crackles, use a release build:
`make dev PROFILE=--release` (or `cargo run --release -p studio-server`).

The server finds the UI by `--ui <dir>`, then `NERVESS_UI_DIR`, then `ui/dist`. For UI work run
`cd ui && pnpm dev` instead: Vite proxies `/api`, `/ws` and `/mcp` to the server on 7340.

Options: `--port <n>`, `--data <dir>`, `--project <file.nervess>`, `--ui <dir>`, `--stdio` (MCP
over stdin/stdout for an agent, no HTTP). Data (the action log, autosaves, projects, samples)
lives in `~/.local/share/nervess-studio` on Linux (`$XDG_DATA_HOME` if set) and
`%APPDATA%\nervess-studio` on Windows.

## The desktop app

Build the UI and fetch the starter sample sets first: the bundles ship `ui/dist` and
`build/soundbanks` as resources (`make bundle-banks` does the second). On Linux, also build the
plugin with `make plugin`: the `.deb` maps `build/plugins` into `/usr/lib`, so the bundle needs it.

```sh
cd ui && pnpm install && pnpm build && cd ..
make bundle-banks                   # about 30 MB from pinned URLs, SHA-256 checked, into build/soundbanks
make plugin                         # Linux: Nervess Soundbank (CLAP and VST3) into build/plugins
cd src-tauri
cargo run                           # a debug window, using the checkout's ui/dist
cargo tauri build                   # release bundles for this platform
cargo tauri build --bundles deb     # just one kind: deb, appimage, msi, nsis
```

Bundles land in `src-tauri/target/release/bundle/`:

- Linux: `appimage/nervess-studio_<v>_amd64.AppImage` and `deb/nervess-studio_<v>_amd64.deb`
  (`sudo apt install ./…deb`; it installs `nervess-studio-desktop`, a desktop entry and the
  `application/x-nervess-project` MIME type for `*.nervess`, from `src-tauri/linux/`).
- Windows: `msi/nervess-studio_<v>_x64_en-US.msi` and `nsis/nervess-studio_<v>_x64-setup.exe`.

`bundle-banks` (`cargo run --release -p studio-soundbank --bin bundle-banks -- --out
build/soundbanks`) fetches the seven starter sets of `studio_soundbank::bundle::STARTER_IDS`
(upright piano, harp, clarinet, tenor sax, nylon guitar, ukulele, xylophone) from the catalog's
pinned URLs. A download that does not match its SHA-256 fails the build and nothing of it is
kept. Without a network it still makes the folder (with an `ATTRIBUTIONS.txt` saying so), warns
which sets are missing and exits 0: the app then lists them as downloads in the Banks tab.
`--require` (what CI uses) fails instead. The folder is git-ignored; no sample data is in git.
The single binary carries it with `--features embed-ui,embed-banks` (`make single-binary`) and
unpacks it once into `<data>/soundbanks/bundled`.

To check a bundle comes up without a display, `scripts/smoke-desktop.sh <the .AppImage>` (or
`/usr/bin/nervess-studio-desktop` after installing the `.deb`) starts it under `xvfb-run`,
checks that the studio serves the bundled UI and answers `/api/project`, and leaves the log and
a screenshot behind; `desktop.yml` runs it on both Linux bundles.

`scripts/check-desktop-linux.sh <app>` checks the desktop integration headless (a virtual X
server and a private D-Bus session): media keys through MPRIS with `playerctl`, a second
launch handing its project to the running window, `--new`, and Ctrl+Q asking about unsaved
changes. Run it on a debug build after changing `src-tauri/`; it needs `xdotool` and
`playerctl` besides `xvfb`.
`make desktop-check` builds the debug app and runs this, `smoke-desktop.sh` and (with `weston`)
`smoke-wayland.sh` on it.

`scripts/smoke-wayland.sh <app> [scale]` does the same under Wayland: it starts a headless
Weston with a HiDPI output (scale 2 unless given), runs the app there as a native Wayland client
(no `DISPLAY`, so no XWayland fallback) and checks the studio answers and the screenshot is drawn
at the output's full resolution. Needs `weston` (`apt-get install weston`).

On Arch Linux (and Manjaro, EndeavourOS), build a pacman package instead:

```sh
sudo pacman -S --needed base-devel webkit2gtk-4.1 gtk3 alsa-lib librsvg cargo cargo-tauri nodejs pnpm
cd src-tauri/linux/arch && makepkg -si
```

`src-tauri/linux/arch/PKGBUILD` builds the checkout's current commit (commit first) and installs
what the `.deb` does plus `nervess-studio`, the server without a window. Copied out of the
checkout (an AUR package), it clones GitHub instead.

With the NVIDIA driver the app turns off WebKitGTK's DMA-BUF renderer
(`WEBKIT_DISABLE_DMABUF_RENDERER=1`), which otherwise leaves the window blank under Wayland;
set that variable yourself to decide, or `NERVESS_STUDIO_GPU=default` to keep WebKit's choice.

Building an AppImage downloads `linuxdeploy` from GitHub on first use. Under WSL, or anywhere
FUSE is missing, run the AppImage with `--appimage-extract-and-run`.

### What the app does

- Starts the studio server in-process on a free port on 127.0.0.1 and opens a window on it. The
  UI talks to the server over HTTP and WebSocket exactly as in a browser.
- While it is open, agents reach the same project over MCP at the URL shown in
  **Help › Connect an Agent (MCP)…**. For a fixed port, run `nervess-studio` instead.
- One instance per user: opening another project from the file manager hands it to the running
  window.
- Project files (`.nervess`) open with the app: the installers register the association, and
  `nervess-studio-desktop path/to/song.nervess` opens one from a terminal. MIDI and WAV files are
  offered under Open With (not made the default), and import at the playhead.
- Native menus: File (new, open, recent, save, save as, import, export), Edit (undo/redo through
  the studio's commands; the clipboard items on macOS), View (panels, zoom, full screen), Help (keyboard map, MCP,
  about). Menu items that the UI also has a key for run the UI's own action, so the key and the
  menu always agree.
- The window opens at once on a splash while the studio starts. If it cannot start, an error
  window says why; if no audio output could be opened, a window offers to try again or to go on
  without sound.
- Closing the window or File › Quit (Ctrl+Q) with unsaved changes asks Save / Don't Save /
  Cancel. Quitting (or SIGTERM at logout) autosaves unsaved changes and logs `session_end`.
- The window's size, position, maximized and full-screen state come back at the next launch
  (under Wayland the compositor places it).
- Media keys (Linux): the app is an MPRIS player, so play/pause and stop drive the transport,
  next and previous jump between the project's markers, and status bars show the project.
  GNOME and KDE route the keys themselves; on Hyprland bind them to `playerctl`
  (`bindl = , XF86AudioPlay, exec, playerctl play-pause`, likewise `XF86AudioStop` →
  `playerctl stop`, `XF86AudioNext` → `playerctl next`, `XF86AudioPrev` → `playerctl previous`),
  on Sway with `bindsym --locked`.
- While it plays or records, the screen stays awake and the machine does not suspend (the XDG
  portal's inhibit, or `org.freedesktop.ScreenSaver`, which hypridle honours).
- Files dropped from the file manager: a `.nervess` project opens; audio and MIDI files land
  where they are dropped (the playlist highlights the spot while dragging), elsewhere at the
  playhead. "Open With" on a MIDI or WAV file imports it at the playhead too.
- File › Show Project in Folder; Open Recent › Clear Recent Projects. Opened and saved projects
  also go on the desktop's recent list (GTK's `recently-used.xbel`).
- The launcher icon's **New Project** action (`--new`) starts a new project in the running
  window. `--no-audio` plays on a silent clock; `--data <dir>` keeps everything in `<dir>`.
- What the app prints is also written to `<data dir>/logs/desktop.log` (the previous run's in
  `desktop.log.1`); **Help › Show Log File** opens it.
- The window's Wayland `app_id` (and X11 `WM_CLASS`) is `nervess-studio`, matching the desktop
  entry, so docks and bars show its icon and window rules can name it
  (`windowrulev2 = …, class:^(nervess-studio)$` on Hyprland).
- HiDPI under Wayland follows the output's scale (GTK 3 draws a fractional scale such as 1.5 at 2×
  and the compositor scales it down); under X11 set `GDK_SCALE=2`.

## CI and releases

- `ci.yml` (every ready PR, and `main`): workspace fmt/clippy/tests, the UI, and a Windows job
  for the files and server crates.
- `desktop.yml` (pushes to `main`, PRs that touch `src-tauri/` or the workflow, by hand): checks
  the shell, builds the AppImage and `.deb` on Ubuntu 22.04 and the `.msi` and NSIS installer on
  Windows, builds and tests the whole workspace on Windows, and uploads everything as workflow
  artifacts (`nervess-studio-linux`, `nervess-studio-windows`).
- `release.yml`: pushing a tag `v<semver>` (`git tag v0.2.0 && git push origin v0.2.0`) runs
  the desktop builds with that version and publishes a GitHub release with the bundles and the
  standalone server binaries. A tag with a pre-release part (`v0.2.0-rc.1`) is marked as a
  pre-release; MSI versions must be numeric, so its `.msi` carries the plain `0.2.0`. The
  release also has `SHA256SUMS`, and the server binaries are named
  `nervess-studio-server_<v>_<os>_x86_64[.exe]`. Re-running it by hand (`workflow_dispatch`)
  with an existing tag rebuilds and replaces that release's assets.
