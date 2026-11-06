# Performance

The studio has to run on a 4-core laptop (a Surface Book 2), so the engine's CPU cost is
tracked here. Numbers come from `crates/studio-bench`:

- `cargo run -p studio-bench --release --bin budget` renders the **stress project** (16
  instrument tracks cycling through every built-in synth, every built-in effect — one per track
  bus, the rest on the master — and dense notes: sixteenths plus a 3-note chord on every beat,
  8 bars, rendered for 20 s so the release tails count) and prints its real-time factor, then the cost of each device on its own. It prints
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
  slower per sample. The renderer holds a `studio_dsp::FlushDenormals` guard (FTZ/DAZ) for
  every block, so devices get this for free; do not add DC offsets to avoid them.
- Update coefficients per block (or every N samples), not per sample; smooth parameters with
  a one-pole, not by recomputing filters.
- No `sin`/`exp`/`pow` per sample per voice when a table or polynomial will do.
- Nothing on the audio thread allocates, locks or blocks; the safety test checks the renderer.

## Current numbers

Machine: cloud runner, Intel Xeon @ 2.10 GHz, 4 cores (one used). A Surface Book 2
(i7-8650U) is roughly comparable per core.

## Stress project

16 tracks, 3584 notes, 19 effects, 20 s at 48000 Hz, block 256, best of 3.

| Metric | Value |
| --- | --- |
| Wall time | 2.937 s |
| Real-time factor | 6.8x |
| CPU (one core) | 14.7 % |
| Per block (256 frames, 5.33 ms budget) | 783.2 µs |
| Output peak | 0.880 |

## Instruments (one instance, dense pattern)

| Device | CPU (one core) | Real-time factor |
| --- | ---: | ---: |
| `synth.fm4` | 1.55 % | 65x |
| `synth.prophet` | 1.13 % | 88x |
| `synth.poly` | 1.00 % | 100x |
| `synth.strings` | 0.90 % | 112x |
| `synth.organ` | 0.81 % | 123x |
| `synth.mono` | 0.57 % | 174x |
| `synth.wave` | 0.57 % | 177x |
| `synth.drums` | 0.47 % | 212x |
| `synth.sid` | 0.45 % | 220x |
| `synth.basic` | 0.18 % | 552x |
| `synth.chip` | 0.18 % | 561x |
| `synth.gameboy` | 0.11 % | 870x |

## Effects (one instance, stereo saw + noise bursts)

| Device | CPU (one core) | Real-time factor |
| --- | ---: | ---: |
| `fx.drive` | 0.95 % | 105x |
| `fx.tape` | 0.81 % | 124x |
| `fx.lofi` | 0.50 % | 199x |
| `fx.ensemble` | 0.36 % | 279x |
| `fx.multiband` | 0.35 % | 283x |
| `fx.delay` | 0.23 % | 433x |
| `fx.vintage_eq` | 0.22 % | 451x |
| `fx.transient` | 0.19 % | 515x |
| `fx.flanger` | 0.18 % | 562x |
| `fx.compressor` | 0.13 % | 746x |
| `fx.chorus` | 0.13 % | 781x |
| `fx.deesser` | 0.12 % | 812x |
| `fx.phaser` | 0.12 % | 863x |
| `fx.limiter` | 0.09 % | 1071x |
| `fx.gate` | 0.06 % | 1782x |
| `fx.filter` | 0.05 % | 2058x |
| `fx.eq` | 0.03 % | 3819x |
| `fx.utility` | 0.01 % | 7024x |
| `fx.bitcrush` | 0.01 % | 11697x |

## History

| Change | Stress project RTF (20 s, with tails) |
| --- | ---: |
| Baseline (bench crate added) | 4.5x |
| Flush denormals on the audio thread | 6.8x |
