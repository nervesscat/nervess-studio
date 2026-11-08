# Demo songs

Six songs made entirely through the MCP server (see `scripts/`), by an agent acting as a producer.
Each folder holds the project (`.nervess`), the `analyze_mix` measurements (`analysis.json`), a
README about the sounds, and a small Opus preview (40 kb/s).

| Demo | Style | Length | Loudness | Peak |
| --- | --- | --- | --- | --- |
| [synthwave-neon-drive](synthwave-neon-drive/) | synthwave, 100 bpm, A minor | 2:07 | −14.1 LUFS | −1.0 dBFS |
| [chiptune-pixel-quest](chiptune-pixel-quest/) | NES / Game Boy chiptune, 150 bpm, C major | 1:40 | −12.7 LUFS | −1.0 dBFS |
| [funk-night-shift-boogie](funk-night-shift-boogie/) | 80s funk / boogie, 112 bpm, E dorian | 1:45 | −15.2 LUFS | −1.0 dBFS |
| [lofi-rainy-window](lofi-rainy-window/) | lo-fi beat, 82 bpm, F major | 2:11 | −15.2 LUFS | −1.0 dBFS |
| [ambient-glass-horizon](ambient-glass-horizon/) | ambient, 70 bpm, D lydian | 2:05 | −15.0 LUFS | −1.0 dBFS |
| [acid-warehouse-303](acid-warehouse-303/) | acid house, 124 bpm, A minor | 2:21 | −15.0 LUFS | −1.0 dBFS |

They double as an end-to-end regression test: `crates/studio-server/tests/demos.rs` opens each
project, renders it, and checks it is not silent, not clipping, and has no silent stretch in any
marker section.

To rebuild one, start the studio (`cargo run -p studio-server -- --data /tmp/studio-data`) and
run `python3 demos/scripts/<demo>.py`, or `demos/scripts/build_all.sh` for all of them. The scripts need only Python's standard library. Each
script makes a new project, writes the parts with the music tools (`write_chords`,
`write_bassline`, `write_arpeggio`, `write_drums`, `create_track` / `add_clip` with note text),
adds effects and sets the mix. It then judges the result with `analyze_mix` and saves it here
with `save_project`.

Rendered output depends on the instruments, so levels drift a little as synths change. The
regression test checks the invariants above, not exact numbers.
