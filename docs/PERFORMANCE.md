# Performance

The studio has to run on a 4-core laptop (a Surface Book 2), so the engine's CPU cost is
tracked here. Numbers come from `crates/studio-bench`:

- `cargo run -p studio-bench --release --bin budget` renders the **stress project** (16
  instrument tracks cycling through every built-in synth, every built-in effect — one per track
  bus, the rest on the master — and dense notes: sixteenths plus a 3-note chord on every beat,
  8 bars, rendered for 20 s so the release tails count) and prints its real-time factor, then the cost of each device on its own. It prints
  Markdown; paste it below when it changes. It also renders an **arrangement project** (16
  tracks of the cheapest synth, 2048 one-bar clips, 57k notes) to show the renderer's own
  cost on a long song.
- `cargo bench -p studio-bench` runs the same work under criterion (`--bench devices`,
  `--bench renderer`).
- `cargo test -p studio-bench` includes the **real-time-safety test**: a counting global
  allocator fails the test if `render_block`, `render_idle`, `release_notes` or `panic`
  allocates or frees while rendering the stress project. A second test sweeps every
  parameter of every built-in synth and effect (both ends, the default, points between),
  plus tempo changes, `reset` and the sidechain path, since `Renderer::apply` runs those
  on the audio thread too. A new device passes it or names the parameter that allocated.

"CPU (one core)" is the share of one core the device needs to keep up in real time at
48 kHz; the real-time factor is how many times faster than real time it renders. Effects are
fed a stereo saw with noise in half-second bursts and silences, so tails and decays to silence
are part of the cost.

Wall-clock numbers on a shared machine move by ±15 %. For a small change to one device,
compare instruction counts instead, which are deterministic: build a tiny binary that calls
`studio_bench::time_instrument` / `time_effect` for one device and run it under
`valgrind --tool=callgrind` before and after.

## Rules of thumb for device code

- Flush denormals: a filter or feedback path decaying to silence makes x87/SSE math up to ~100x
  slower per sample. The renderer holds a `studio_dsp::FlushDenormals` guard (FTZ/DAZ) for
  every block, so devices get this for free; do not add DC offsets to avoid them.
- Update coefficients per block (or every N samples), not per sample; smooth parameters with
  a one-pole, not by recomputing filters.
- No `sin`/`exp`/`pow` per sample per voice when a table or polynomial will do.
- No `f32::round`/`floor`/`fract`/`rem_euclid` per sample: on baseline x86-64 they are calls
  into software libm (and `rem_euclid` into `fmodf`). Use `studio_dsp::math` (exact, inline)
  or a compare-and-subtract phase wrap.
- Nothing on the audio thread allocates, locks or blocks; the safety test checks the renderer.

## Current numbers

Machine: cloud runner, Intel Xeon @ 2.10 GHz, 4 cores (one used). A Surface Book 2
(i7-8650U) is roughly comparable per core.

## Stress project

16 tracks, 3584 notes, 19 effects, 20 s at 48000 Hz, block 256, best of 3.

| Metric | Value |
| --- | --- |
| Wall time | 2.836 s |
| Real-time factor | 7.1x |
| CPU (one core) | 14.2 % |
| Per block (256 frames, 5.33 ms budget) | 756.3 µs |
| Output peak | 0.876 |

## Arrangement project

16 tracks of `synth.gameboy`, 2048 clips, 57344 notes, 20 s from bar 65.

| Metric | Value |
| --- | --- |
| Real-time factor | 39.7x |
| CPU (one core) | 2.5 % |
| Per block | 134.5 µs |

## Instruments (one instance, dense pattern)

| Device | CPU (one core) | Real-time factor |
| --- | ---: | ---: |
| `synth.fm4` | 1.56 % | 64x |
| `synth.prophet` | 1.22 % | 82x |
| `synth.poly` | 1.16 % | 86x |
| `synth.strings` | 0.96 % | 104x |
| `synth.organ` | 0.87 % | 115x |
| `synth.mono` | 0.77 % | 130x |
| `synth.wave` | 0.72 % | 139x |
| `synth.sid` | 0.54 % | 186x |
| `synth.drums` | 0.47 % | 212x |
| `synth.chip` | 0.24 % | 421x |
| `synth.basic` | 0.23 % | 431x |
| `synth.gameboy` | 0.15 % | 679x |

## Effects (one instance, stereo saw + noise bursts)

| Device | CPU (one core) | Real-time factor |
| --- | ---: | ---: |
| `fx.tape` | 1.06 % | 94x |
| `fx.drive` | 0.71 % | 140x |
| `fx.lofi` | 0.53 % | 188x |
| `fx.multiband` | 0.43 % | 231x |
| `fx.ensemble` | 0.39 % | 255x |
| `fx.delay` | 0.24 % | 415x |
| `fx.flanger` | 0.21 % | 472x |
| `fx.vintage_eq` | 0.20 % | 506x |
| `fx.chorus` | 0.17 % | 603x |
| `fx.transient` | 0.16 % | 632x |
| `fx.compressor` | 0.15 % | 651x |
| `fx.deesser` | 0.13 % | 747x |
| `fx.phaser` | 0.13 % | 766x |
| `fx.limiter` | 0.08 % | 1282x |
| `fx.gate` | 0.06 % | 1599x |
| `fx.filter` | 0.05 % | 2126x |
| `fx.eq` | 0.03 % | 3384x |
| `fx.utility` | 0.01 % | 7477x |
| `fx.bitcrush` | 0.01 % | 9437x |

## History

| Change | Stress project RTF (20 s, with tails) |
| --- | ---: |
| Baseline (bench crate added) | 4.5x |
| Flush denormals on the audio thread | 6.8x |
| Sorted note index per track (arrangement: 155 -> 135 µs per block) | 7.1x |
