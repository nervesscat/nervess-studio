#!/usr/bin/env bash
# Rebuild every demo against a running studio (cargo run -p studio-server -- --data <dir>).
set -euo pipefail
cd "$(dirname "$0")"
for s in synthwave chiptune funk lofi ambient acid; do
  echo "== $s"
  python3 "$s.py"
done
