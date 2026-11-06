#!/usr/bin/env bash
# One command for UI work: the studio server and Vite's dev server together. Ctrl-C stops both;
# if either exits, the other is stopped too.
#   PORT      the studio's port (default 7340); Vite proxies /api, /ws and /mcp to it
#   UI_PORT   Vite's port (default 5173)
#   PROFILE   cargo profile flag for the server: PROFILE=--release (or `make dev PROFILE=--release`)
#             for a fully optimised server; the default dev profile is already optimised enough
#             for real-time audio (see [profile.dev] in Cargo.toml)
#   STUDIO_ARGS extra server options, e.g. "--project song.nervess --data /tmp/ns"
set -euo pipefail
cd "$(dirname "$0")/.."
PORT="${PORT:-7340}"
UI_PORT="${UI_PORT:-5173}"

command -v cargo >/dev/null || { echo "dev: cargo not found (install Rust via rustup)" >&2; exit 1; }
command -v pnpm >/dev/null || { echo "dev: pnpm not found (corepack enable)" >&2; exit 1; }
[ -d ui/node_modules ] || (cd ui && pnpm install --frozen-lockfile)

# Build first, so the server's compile does not race Vite's start-up output, then run the binary
# itself (not `cargo run`, which would leave it running if cargo is killed).
# shellcheck disable=SC2086
cargo build -p studio-server ${PROFILE:-}
target="$(cargo metadata --format-version 1 --no-deps | sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')"
case "${PROFILE:-}" in *release*) bin="$target/release/nervess-studio" ;; *) bin="$target/debug/nervess-studio" ;; esac

pids=()
# Stops a process and everything it started (pnpm runs vite as a child).
kill_tree() {
  local c
  for c in $(pgrep -P "$1" 2>/dev/null); do kill_tree "$c"; done
  kill "$1" 2>/dev/null || true
}
stop() {
  trap - INT TERM EXIT
  for p in "${pids[@]}"; do kill_tree "$p"; done
  wait 2>/dev/null || true
}
trap stop INT TERM EXIT

# shellcheck disable=SC2086
"$bin" --port "$PORT" ${STUDIO_ARGS:-} &
pids+=($!)
(cd ui && STUDIO_URL="http://127.0.0.1:$PORT" exec pnpm exec vite --port "$UI_PORT" --strictPort) &
pids+=($!)

echo "dev: studio on http://127.0.0.1:$PORT (MCP at /mcp), UI on http://localhost:$UI_PORT"
wait -n
