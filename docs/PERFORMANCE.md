# Performance

The studio has to run on a 4-core laptop (a Surface Book 2), so the engine's CPU cost is
tracked here. Numbers come from `crates/studio-bench`:

- `cargo run -p studio-bench --release --bin budget` renders the **stress project** (16
  instrument tracks cycling through every built-in synth, every built-in effect — one per track
  bus, the rest on the master — and dense notes: sixteenths plus a 3-note chord on every beat,
  8 bars) and prints its real-time factor, then the cost of each device on its own. It prints
  Markdown; paste it below when it changes.
- `cargo bench -p studio-bench` runs the same work under criterion (`--bench devices`,
  `--bench renderer`).
- `cargo test -p studio-bench` includes the **real-time-safety test**: a counting global
  allocator fails the test if `render_block`, `render_idle`, `release_notes` or `panic`
  allocates or frees while rendering the stress project.

"CPU (one core)" is the share of one core the device needs to keep up in real time at
48 kHz; the real-time factor is how many times faster than real time it renders. Effects are
fed a stereo saw with noise in half-second bursts and silences, so tails and decays to silence
are part of the cost.

## Rules of thumb for device code

- Flush denormals: a filter or feedback path decaying to silence makes x87/SSE math up to ~100x
  slower per sample.
- Update coefficients per block (or every N samples), not per sample; smooth parameters with
  a one-pole, not by recomputing filters.
- No `sin`/`exp`/`pow` per sample per voice when a table or polynomial will do.
- Nothing on the audio thread allocates, locks or blocks; the safety test checks the renderer.

## Current numbers

Machine: cloud runner, Intel Xeon @ 2.10 GHz, 4 cores (one used). A Surface Book 2
(i7-8650U) is roughly comparable per core.

## Stress project

16 tracks, 3584 notes, 19 effects, 10 s at 48000 Hz, block 256, best of 3.

| Metric | Value |
| --- | --- |
| Wall time | 1.466 s |
| Real-time factor | 6.8x |
| CPU (one core) | 14.7 % |
| Per block (256 frames, 5.33 ms budget) | 782.1 µs |
| Output peak | 0.816 |

## Instruments (one instance, dense pattern)

| Device | CPU (one core) | Real-time factor |
| --- | ---: | ---: |
| `synth.drums` | 1.49 % | 67x |
| `synth.fm4` | 1.36 % | 73x |
| `synth.prophet` | 1.23 % | 81x |
| `synth.poly` | 0.98 % | 102x |
| `synth.strings` | 0.98 % | 102x |
| `synth.wave` | 0.71 % | 140x |
| `synth.organ` | 0.67 % | 149x |
| `synth.mono` | 0.58 % | 173x |
| `synth.sid` | 0.55 % | 180x |
| `synth.basic` | 0.18 % | 548x |
| `synth.chip` | 0.18 % | 565x |
| `synth.gameboy` | 0.14 % | 694x |

## Effects (one instance, stereo saw + noise bursts)

| Device | CPU (one core) | Real-time factor |
| --- | ---: | ---: |
| `fx.multiband` | 6.33 % | 16x |
| `fx.tape` | 5.24 % | 19x |
| `fx.drive` | 0.92 % | 109x |
| `fx.deesser` | 0.84 % | 119x |
| `fx.phaser` | 0.78 % | 128x |
| `fx.delay` | 0.63 % | 158x |
| `fx.filter` | 0.62 % | 160x |
| `fx.lofi` | 0.45 % | 224x |
| `fx.flanger` | 0.40 % | 248x |
| `fx.ensemble` | 0.32 % | 313x |
| `fx.vintage_eq` | 0.19 % | 513x |
| `fx.chorus` | 0.17 % | 589x |
| `fx.transient` | 0.15 % | 660x |
| `fx.compressor` | 0.11 % | 879x |
| `fx.limiter` | 0.07 % | 1383x |
| `fx.gate` | 0.05 % | 2096x |
| `fx.eq` | 0.02 % | 4315x |
| `fx.utility` | 0.01 % | 9027x |
| `fx.bitcrush` | 0.01 % | 9112x |

## History

| Change | Stress project RTF |
| --- | ---: |
| Baseline (bench crate added) | 6.8x |
