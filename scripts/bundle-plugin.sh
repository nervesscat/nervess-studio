#!/usr/bin/env bash
# Nervess Soundbank, the instrument plugin, built in release and laid out the way hosts look for
# it, into build/plugins (or the folder given as the first argument):
#   Nervess Soundbank.vst3/Contents/<arch>/Nervess Soundbank.so   (VST3 bundle)
#   Nervess Soundbank.clap                                         (CLAP file)
# The packages take these from there: the .deb and the Arch package install them into
# /usr/lib/vst3 and /usr/lib/clap (see src-tauri/tauri.conf.json and linux/arch/PKGBUILD).
# Linux only for now; elsewhere it does nothing and says so.
set -euo pipefail
# Usage: scripts/bundle-plugin.sh [output folder]   (the default is build/plugins)
case "${1:-}" in
  -h|--help) echo "usage: scripts/bundle-plugin.sh [output folder]" >&2; exit 0 ;;
  -*) echo "usage: scripts/bundle-plugin.sh [output folder]" >&2; exit 2 ;;
esac
[[ $# -le 1 ]] || { echo "usage: scripts/bundle-plugin.sh [output folder]" >&2; exit 2; }
# A folder given by the caller is relative to the caller's folder: resolve it before the cd below.
if [[ -n "${1:-}" ]]; then out="$(realpath -m -- "$1")"; else out=build/plugins; fi
cd "$(dirname "$0")/.."

if [[ "$(uname -s)" != Linux ]]; then
  echo "plugin: Nervess Soundbank is packaged on Linux only for now; skipped" >&2
  exit 0
fi
case "$(uname -m)" in
  x86_64) arch=x86_64-linux ;;
  aarch64) arch=aarch64-linux ;;
  *) echo "plugin: no VST3 folder for $(uname -m) yet" >&2; exit 1 ;;
esac

cargo build --release --locked -p studio-soundbank-plugin
# The target folder can be moved (CARGO_TARGET_DIR, .cargo/config.toml): ask cargo.
target="$(cargo metadata --no-deps --format-version 1 | sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')"
lib="$target/release/libnervess_soundbank.so"
[[ -f "$lib" ]] || { echo "plugin: $lib was not built" >&2; exit 1; }

# Only the two entries this script writes are replaced: a folder given by hand may hold other files.
rm -rf "$out/Nervess Soundbank.vst3" "$out/Nervess Soundbank.clap"
mkdir -p "$out/Nervess Soundbank.vst3/Contents/$arch"
cp "$lib" "$out/Nervess Soundbank.vst3/Contents/$arch/Nervess Soundbank.so"
cp "$lib" "$out/Nervess Soundbank.clap"
echo "plugin: $out/Nervess Soundbank.vst3 and $out/Nervess Soundbank.clap"
