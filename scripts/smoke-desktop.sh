#!/usr/bin/env bash
# Launches a built desktop bundle headless and checks that it comes up: the in-process studio
# starts, serves the bundled UI and answers the API. Exits non-zero, with the app's log, if not.
#   scripts/smoke-desktop.sh path/to/nervess-studio_<v>_amd64.AppImage
#   scripts/smoke-desktop.sh /usr/bin/nervess-studio-desktop     (an installed .deb)
# Needs xvfb-run (apt-get install xvfb) and curl. A screenshot lands next to the log when
# ImageMagick's `import` is installed. SMOKE_DIR picks where (default: a new temp dir).
set -euo pipefail
app="${1:?usage: smoke-desktop.sh <AppImage or nervess-studio-desktop>}"
out="${SMOKE_DIR:-$(mktemp -d)}"
mkdir -p "$out"
export SMOKE_APP="$app" SMOKE_OUT="$out"

# Runs inside the virtual X server.
check() {
  local log="$SMOKE_OUT/app.log" flags=() url="" status=0 pid
  case "$SMOKE_APP" in *.AppImage) flags=(--appimage-extract-and-run) ;; esac
  XDG_DATA_HOME="$SMOKE_OUT/data" NERVESS_STUDIO_NO_AUDIO=1 \
    "$SMOKE_APP" "${flags[@]}" >"$log" 2>&1 &
  pid=$!
  for _ in $(seq 1 60); do
    url=$(grep -o 'http://127.0.0.1:[0-9]*' "$log" | head -1 || true)
    [ -n "$url" ] && break
    kill -0 "$pid" 2>/dev/null || { echo "smoke: the app exited before serving"; return 1; }
    sleep 1
  done
  [ -n "$url" ] || { echo "smoke: no server after 60 s"; kill "$pid"; return 1; }
  grep -q 'UI not built' "$log" && { echo "smoke: the bundle has no UI"; status=1; }
  curl -fsS "$url/" | grep -q 'id="root"' || { echo "smoke: $url/ is not the UI"; status=1; }
  curl -fsS "$url/api/project" | grep -q '"tracks"' || { echo "smoke: $url/api/project failed"; status=1; }
  sleep 5 # let the window load the page before the screenshot
  if command -v import >/dev/null; then import -window root "$SMOKE_OUT/screenshot.png" || true; fi
  kill "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
  [ "$status" = 0 ] && echo "smoke: ok ($url)"
  return "$status"
}

# xvfb-run is a POSIX sh script, so this script runs itself again inside it.
if [ -n "${SMOKE_INSIDE:-}" ]; then
  check
  exit
fi
if SMOKE_INSIDE=1 xvfb-run -a -s "-screen 0 1600x960x24" "$0" "$app"; then
  echo "smoke: log and screenshot in $out"
else
  echo "smoke: FAILED; the app's log:" >&2
  grep -v '^ALSA' "$out/app.log" >&2 || true
  exit 1
fi
