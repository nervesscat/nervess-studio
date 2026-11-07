#!/usr/bin/env bash
# Launches the desktop app under Wayland, on a headless Weston with a HiDPI output (scale 2 by
# default), and checks that it comes up there: the window is a native Wayland client (not
# XWayland), the in-process studio answers the API, and the screenshot is drawn at the output's
# scale. Exits non-zero, with the app's log, if not.
#   scripts/smoke-wayland.sh src-tauri/target/debug/nervess-studio-desktop [scale]
#   scripts/smoke-wayland.sh path/to/nervess-studio_<v>_amd64.AppImage 2
# Needs weston (apt-get install weston; it brings weston-screenshooter), curl and ImageMagick.
# SMOKE_DIR picks where the log and screenshot go (default: a new temp dir).
set -euo pipefail
app="${1:?usage: smoke-wayland.sh <nervess-studio-desktop or AppImage> [scale]}"
scale="${2:-2}"
out="${SMOKE_DIR:-$(mktemp -d)}"
mkdir -p "$out"
out="$(cd "$out" && pwd)"
export XDG_RUNTIME_DIR="$out/runtime"
mkdir -p "$XDG_RUNTIME_DIR"
chmod 700 "$XDG_RUNTIME_DIR"
socket="nervess-smoke-$$"
# Logical size; the output has scale × as many pixels.
width=1600 height=960

cat >"$out/weston.ini" <<INI
[core]
shell=desktop-shell.so
[shell]
panel-position=none
[output]
name=headless
scale=$scale
INI

pids=()
cleanup() { for p in "${pids[@]}"; do kill "$p" 2>/dev/null || true; done; wait 2>/dev/null || true; }
trap cleanup EXIT

# --debug lets weston-screenshooter take the screenshot.
weston --backend=headless --renderer=pixman --width=$width --height=$height \
  --socket="$socket" --config="$out/weston.ini" --debug >"$out/weston.log" 2>&1 &
pids+=($!)
for _ in $(seq 1 20); do [ -S "$XDG_RUNTIME_DIR/$socket" ] && break; sleep 0.5; done
[ -S "$XDG_RUNTIME_DIR/$socket" ] || { echo "smoke: weston did not start"; cat "$out/weston.log"; exit 1; }

flags=()
case "$app" in *.AppImage) flags=(--appimage-extract-and-run) ;; esac
# No DISPLAY: GTK must use Wayland, so a fallback to X11 fails instead of passing.
env -u DISPLAY WAYLAND_DISPLAY="$socket" GDK_BACKEND=wayland \
  XDG_DATA_HOME="$out/data" XDG_CONFIG_HOME="$out/config" NERVESS_STUDIO_NO_AUDIO=1 \
  "$app" "${flags[@]}" >"$out/app.log" 2>&1 &
app_pid=$!
pids+=($app_pid)

fail() {
  echo "smoke: $1" >&2
  echo "smoke: the app's log:" >&2
  grep -v '^ALSA' "$out/app.log" >&2 || true
  exit 1
}

url=""
for _ in $(seq 1 60); do
  url=$(grep -o 'http://127.0.0.1:[0-9]*' "$out/app.log" | head -1 || true)
  [ -n "$url" ] && break
  kill -0 "$app_pid" 2>/dev/null || fail "the app exited before serving"
  sleep 1
done
[ -n "$url" ] || fail "no server after 60 s"
curl -fsS "$url/api/project" | grep -q '"tracks"' || fail "$url/api/project failed"
sleep 6 # let the window load the UI

(cd "$out" && WAYLAND_DISPLAY="$socket" weston-screenshooter) >>"$out/weston.log" 2>&1 ||
  fail "no screenshot (weston-screenshooter)"
shot=$(ls -t "$out"/wayland-screenshot-*.png | head -1)
mv "$shot" "$out/screenshot.png"
size=$(identify -format '%wx%h' "$out/screenshot.png")
[ "$size" = "$((width * scale))x$((height * scale))" ] ||
  fail "the screenshot is $size, not the output's $((width * scale))x$((height * scale))"
# The UI is dark and the window fills the output: a mostly light picture means it never drew.
mean=$(convert "$out/screenshot.png" -colorspace Gray -format '%[fx:mean]' info:)
awk -v m="$mean" 'BEGIN { exit !(m < 0.4) }' || fail "the window looks empty (mean grey $mean)"
kill -0 "$app_pid" 2>/dev/null || fail "the app exited"
echo "smoke: ok under Wayland at scale $scale ($url); log and screenshot in $out"
