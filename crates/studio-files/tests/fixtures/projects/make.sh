#!/bin/bash
# Rebuilds the old-format project fixtures with the studio-core of the commit that wrote each
# format: applies commands.jsonl (commands that commit did not know are skipped) and saves the
# project as that build did. Run from anywhere inside the repository; needs the full history.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
repo=$(git -C "$here" rev-parse --show-toplevel)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/gen/src"
cp "$here/commands.jsonl" "$work/gen/"
cat > "$work/gen/src/main.rs" <<'RS'
use studio_core::{apply, Command, Project};
fn main() {
    let header = std::env::args().nth(1).as_deref() == Some("v1");
    let mut p = Project::default();
    for line in include_str!("../commands.jsonl").lines() {
        if let Ok(c) = serde_json::from_str::<Command>(line) {
            apply(&mut p, &c).expect(line);
        }
    }
    let text = if header {
        let doc = serde_json::json!({ "format": "nervess-studio", "version": 1, "project": p });
        serde_json::to_string_pretty(&doc).unwrap()
    } else {
        serde_json::to_string_pretty(&p).unwrap()
    };
    println!("{text}");
}
RS
make() { # <commit> <v0|v1> <fixture>
  # A folder per commit: the archive's files carry old times, so cargo would not see a change.
  local core="$work/core-$1"
  mkdir -p "$core"
  git -C "$repo" archive "$1" crates/studio-core | tar -x -C "$core"
  cat > "$core/crates/studio-core/Cargo.toml" <<T
[package]
name = "studio-core"
version = "0.0.0"
edition = "2021"
[dependencies]
serde = { version = "1", features = ["derive"] }
serde_json = { version = "1", features = ["float_roundtrip"] }
thiserror = "2"
T
  cat > "$work/gen/Cargo.toml" <<T
[package]
name = "gen"
version = "0.0.0"
edition = "2021"
[workspace]
[dependencies]
studio-core = { path = "$core/crates/studio-core" }
serde_json = { version = "1", features = ["float_roundtrip"] }
T
  (cd "$work/gen" && cargo run -q -- "$2") > "$here/$3.nervess"
  echo "$3 <- $1"
}
make 87d9782 v0 v0-skeleton     # the first model: no file header
make fc72ff9 v0 v0-device-data  # Device::data
make 089d90f v1 v1-header       # project files get the format header (version 1)
make 5aaefb0 v1 v1-markers
make e20941b v1 v1-sidechain
make 48e075d v1 v1-sends        # return tracks and sends
make 26a47a0 v1 v1-audio-fades
make 546dd06 v1 v1-tempo-map
make d2b65d4 v1 v1-groups
make fe0fd68 v1 v1-freeze
make 88948ec v1 v1-live         # takes, MIDI mappings, metronome
make b63b2c4 v1 v1-latest
