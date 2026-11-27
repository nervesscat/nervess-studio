#!/usr/bin/env bash
# Windows as a second platform, checked from Linux: cross-compiles the workspace and the
# desktop shell for x86_64-pc-windows-gnu (clippy, so `cfg(windows)` code is linted too) and,
# when wine is installed, runs the workspace's Windows test binaries under it.
#
#   scripts/check-windows.sh          # everything this machine can do
#   WINDOWS_TESTS=0 scripts/check-windows.sh   # compile only, no wine run
#   WINDOWS_SHELL=0 scripts/check-windows.sh   # skip the Tauri shell
#
# Needs: `rustup target add x86_64-pc-windows-gnu` and mingw-w64 (Debian/Ubuntu:
# `sudo apt-get install -y mingw-w64`); for the test run, wine (`sudo apt-get install -y wine`)
# and, for the plugin editor tests, xvfb-run. See docs/BUILDING.md, "Windows".
set -euo pipefail

TARGET=x86_64-pc-windows-gnu
LINTS=(-D clippy::correctness -D clippy::suspicious)
cd "$(dirname "$0")/.."

say() { printf '\n== %s\n' "$*"; }

if command -v rustup >/dev/null && ! rustup target list --installed | grep -qx "$TARGET"; then
  say "adding the $TARGET target"
  rustup target add "$TARGET"
fi
if ! command -v x86_64-w64-mingw32-gcc >/dev/null; then
  echo "x86_64-w64-mingw32-gcc not found: install mingw-w64 (sudo apt-get install -y mingw-w64)" >&2
  exit 1
fi

say "workspace: clippy for $TARGET"
cargo clippy --workspace --all-targets --target "$TARGET" -- "${LINTS[@]}"
# Optional features with Windows-only code paths: MIDI and audio inputs, the embedded UI.
# (`asio` needs Steinberg's SDK, so it is not built here.)
features=hardware
[ -d ui/dist ] && features+=,embed-ui   # embed-ui compiles ui/dist in
[ -d build/soundbanks ] && features+=,embed-banks   # embed-banks compiles the bundled sample sets in
say "server with $features: clippy for $TARGET"
cargo clippy -p studio-server --all-targets --features "$features" --target "$TARGET" -- "${LINTS[@]}"

if [ "${WINDOWS_SHELL:-1}" != 0 ]; then
  if [ -d ui/dist ] && [ -d build/soundbanks ]; then
    say "desktop shell: clippy for $TARGET"
    (cd src-tauri && cargo clippy --all-targets --target "$TARGET" -- "${LINTS[@]}")
  else
    echo "skipping the desktop shell: it bundles ui/dist and build/soundbanks, so run 'make ui-build bundle-banks' first" >&2
  fi
fi

if [ "${WINDOWS_TESTS:-1}" != 0 ]; then
  if command -v wine >/dev/null; then
    say "workspace: tests under wine"
    export WINEDEBUG="${WINEDEBUG:--all}"
    # The runner goes in --config, not CARGO_TARGET_*_RUNNER: that variable would reach the
    # Windows test processes, and assert_cmd would try to start `wine` from inside wine.
    run=(cargo test --workspace --no-fail-fast --target "$TARGET"
      --config "target.$TARGET.runner=\"wine\"")
    # The CLAP host tests build their test plugin with cargo, which wine cannot start: build
    # the Windows one here and name it (as a Windows path) instead.
    CARGO_TARGET_DIR=target/clap-test-plugin cargo build -p studio-clap-test --target "$TARGET"
    plugin="target/clap-test-plugin/$TARGET/debug/nervess_test_clap.dll"
    NERVESS_TEST_CLAP_PLUGIN="$(winepath -w "$PWD/$plugin" 2>/dev/null)"
    export NERVESS_TEST_CLAP_PLUGIN
    # The same for the LV2 host's test bundle.
    CARGO_TARGET_DIR=target/lv2-test-plugin cargo build -p studio-lv2-test --target "$TARGET"
    lv2="target/lv2-test-plugin/$TARGET/debug/nervess_test_lv2.dll"
    NERVESS_TEST_LV2_PLUGIN="$(winepath -w "$PWD/$lv2" 2>/dev/null)"
    export NERVESS_TEST_LV2_PLUGIN
    # Plugin editor windows need a display; wine draws on X.
    if [ -z "${DISPLAY:-}" ] && command -v xvfb-run >/dev/null; then
      xvfb-run -a "${run[@]}"
    else
      "${run[@]}"
    fi
  else
    echo "wine not found: compiled for Windows but did not run the tests" >&2
  fi
fi

say "Windows check passed"
