#!/usr/bin/env bash
# Headless checks of the desktop app's Linux integration, on a virtual X server with a private
# D-Bus session: what a person relies on when running the studio from their desktop.
#   scripts/check-desktop-linux.sh src-tauri/target/debug/nervess-studio-desktop
#   scripts/check-desktop-linux.sh /usr/bin/nervess-studio-desktop      (an installed .deb)
# Checks, each printed as ok/FAIL:
#   - the in-process studio serves the UI and the API;
#   - media keys: the MPRIS player answers playerctl (status, play-pause, stop, title);
#   - one instance: a second launch with a project opens it in the running window;
#   - --new in a second launch starts a new project there (when the app has the flag);
#   - Ctrl+Q with unsaved changes asks instead of quitting.
# Needs xvfb-run, dbus-run-session, xdotool, playerctl and curl (apt-get install xvfb dbus
# xdotool playerctl curl). CHECK_DIR picks where logs and screenshots go (default: a temp dir).
set -uo pipefail
app="${1:?usage: check-desktop-linux.sh <nervess-studio-desktop>}"
app="$(command -v "$app" || echo "$app")"
case "$app" in /*) ;; *) app="$PWD/$app" ;; esac
out="${CHECK_DIR:-$(mktemp -d)}"
mkdir -p "$out"
out="$(cd "$out" && pwd)"

if [ -z "${CHECK_INSIDE:-}" ]; then
  for tool in xvfb-run dbus-run-session xdotool playerctl curl; do
    command -v "$tool" >/dev/null || { echo "check: needs $tool" >&2; exit 2; }
  done
  CHECK_INSIDE=1 CHECK_DIR="$out" exec dbus-run-session -- \
    xvfb-run -a -s "-screen 0 1600x960x24" "$0" "$app"
fi

export XDG_DATA_HOME="$out/data" XDG_CONFIG_HOME="$out/config" NERVESS_STUDIO_NO_AUDIO=1
failures=0
ok() { echo "ok    $1"; }
fail() { echo "FAIL  $1${2:+: $2}"; failures=$((failures + 1)); }

"$app" >"$out/app.log" 2>&1 &
pid=$!
trap 'kill $pid 2>/dev/null; wait 2>/dev/null' EXIT
url=""
for _ in $(seq 1 60); do
  url=$(grep -o 'http://127.0.0.1:[0-9]*' "$out/app.log" | head -1 || true)
  [ -n "$url" ] && break
  kill -0 $pid 2>/dev/null || break
  sleep 1
done
if [ -z "$url" ]; then
  fail "the studio serves" "no server (log: $out/app.log)"
  exit 1
fi
sleep 5 # the window loads the UI

api() { curl -fsS "$url$1" "${@:2}"; }
post() { api "$1" -X POST -H 'content-type: application/json' -d "$2" >/dev/null; }
name() { api /api/project | grep -o '"name":"[^"]*"' | head -1 | cut -d'"' -f4; }
playing() { api /api/transport | grep -o '"playing":[a-z]*' | cut -d: -f2; }

if api / | grep -q 'id="root"' && api /api/project | grep -q '"tracks"'; then
  ok "the studio serves the UI and the API ($url)"
else
  fail "the studio serves the UI and the API"
fi

# Media keys.
p() { playerctl -p nervess_studio "$@" 2>&1; }
if [ "$(p status)" = Stopped ]; then
  p play-pause >/dev/null; sleep 1
  a="$(p status) $(playing)"
  p play-pause >/dev/null; sleep 1
  b="$(p status) $(playing)"
  p stop >/dev/null; sleep 1
  c="$(p status) $(api /api/transport | grep -o '"position_beats":[0-9.]*' | cut -d: -f2)"
  if [ "$a" = "Playing true" ] && [ "$b" = "Paused false" ] && [ "$c" = "Stopped 0.0" ]; then
    ok "media keys: play-pause, pause and stop drive the transport"
  else
    fail "media keys" "got '$a' / '$b' / '$c'"
  fi
else
  fail "media keys" "no MPRIS player nervess_studio ($(p status))"
fi

# One instance: a second launch hands its project over.
post /api/commands '{"commands":[{"type":"set_project_name","name":"Alpha"}]}'
post /api/files/save-as "{\"path\":\"$out/alpha.nervess\"}"
post /api/commands '{"commands":[{"type":"set_project_name","name":"Beta"}]}'
post /api/files/save-as "{\"path\":\"$out/beta.nervess\"}"
p metadata xesam:title | grep -qx Beta && ok "media keys: the title follows the project" ||
  fail "media keys: the title follows the project" "$(p metadata xesam:title)"
timeout 20 "$app" "$out/alpha.nervess" >>"$out/second.log" 2>&1
sleep 3
if [ "$(name)" = Alpha ] && kill -0 $pid 2>/dev/null; then
  ok "one instance: a second launch opens its project in the running window"
else
  fail "one instance" "the project is '$(name)'"
fi

# --new, where the app has it.
if "$app" --help | grep -q -- '--new'; then
  timeout 20 "$app" --new >>"$out/second.log" 2>&1
  sleep 3
  [ "$(name)" = Untitled ] && ok "--new starts a new project in the running window" ||
    fail "--new" "the project is '$(name)'"
fi

# Ctrl+Q with unsaved changes asks.
post /api/commands '{"commands":[{"type":"set_project_name","name":"Unsaved"}]}'
w=$(xdotool search --name "nervess studio" | head -1)
if [ -n "$w" ]; then
  xdotool windowfocus --sync "$w" 2>/dev/null
  xdotool key --window "$w" ctrl+q
  sleep 2
  command -v import >/dev/null && import -window root "$out/quit-prompt.png"
  kill -0 $pid 2>/dev/null && ok "Ctrl+Q with unsaved changes asks instead of quitting" ||
    fail "Ctrl+Q with unsaved changes" "the app quit"
else
  fail "Ctrl+Q with unsaved changes" "no window"
fi

echo "check: $failures failed; logs in $out"
exit $((failures > 0))
