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
- `cargo run -p studio-bench --release --bin demos` renders every song under `demos/` and
  prints its CPU (share of one core, 1 thread by default, `--threads N`) with a hash of the
  output's bits: a performance change that prints the same hashes left the audio bit-identical.
  `--dump DIR` writes the raw output for comparing a change that does move the sound.
  `--realtime` plays each demo through the realtime engine (pool, meters, master analysis) at
  real-time pace and reports the whole process's CPU, which is what a laptop's activity monitor
  shows while a song plays.
- `cargo bench -p studio-bench` runs the same work under criterion (`--bench devices`,
  `--bench renderer`).
- Tracks render in parallel: `Renderer::set_threads` / `set_realtime_threads` (the realtime
  output and offline `render` use `default_threads()`: `NERVESS_AUDIO_THREADS`, else the
  machine's parallelism up to 4). Sends, returns and the master chain stay on the audio
  thread. The budget reports the stress project both ways.
- `cargo test -p studio-bench` includes the **real-time-safety test**: a counting global
  allocator fails the test if `render_block`, `render_idle`, `release_notes` or `panic`
  allocates or frees while rendering the stress project. A second test sweeps every
  parameter of every built-in synth and effect (both ends, the default, points between),
  plus tempo changes, `reset` and the sidechain path, since `Renderer::apply` runs those
  on the audio thread too. A new device passes it or names the parameter that allocated.

- `cargo test -p studio-bench --test scale` holds a **scale project** to a budget: 100
  instrument tracks cycling through every built-in synth, each with 4 effects cycling through
  every built-in effect (500 devices), a note a beat and a chord a bar. On the realtime pool
  it must render at 0.8x real time or better (best of three; about 1.2x on 4 threads today, in
  the test profile). One parameter edit must prepare in under 50 ms on the control side (0.6 ms
  today) and apply in under 2 ms on the audio thread (0.05 ms). Its callback must not allocate
  or make a system call.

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
- No integer `%` by a runtime length per sample (a division): size rings to a power of two and
  mask, or copy whole blocks.
- An LFO read at offsets (`value_at`) is advanced with `Lfo::advance`, not `next`, which also
  evaluates (and throws away) a sine.
- Many voices or filters with independent state: run them side by side, one sample at a time
  across all of them, not one after another. Each IIR recurrence waits on its last sample, so
  in turn the CPU idles; side by side the chains overlap (and flat arrays vectorise). Keep the
  per-voice arithmetic and the summation order and the output stays bit-identical.

## Current numbers

Machine: cloud runner, Intel Xeon @ 2.10 GHz, 4 cores (one used). A Surface Book 2
(i7-8650U) is roughly comparable per core.

## Stress project

16 tracks, 3584 notes, 23 effects, 20 s at 48000 Hz, block 256, best of 3.

| Metric | Value |
| --- | --- |
| Wall time | 4.392 s |
| Real-time factor | 4.6x |
| CPU (one core) | 22.0 % |
| Per block (256 frames, 5.33 ms budget) | 1171.3 µs |
| Output peak | 0.492 |
| Real-time factor, 4 threads | 8.1x (1.78x faster) |
| Per block, 4 threads | 658.5 µs |

## Arrangement project

16 tracks of `synth.gameboy`, 2048 clips, 57344 notes, 20 s from bar 65.

| Metric | Value |
| --- | --- |
| Real-time factor | 35.1x |
| CPU (one core) | 2.8 % |
| Per block | 151.7 µs |

## Instruments (one instance, dense pattern)

| Device | CPU (one core) | Real-time factor |
| --- | ---: | ---: |
| `synth.dx` | 1.44 % | 70x |
| `synth.fm4` | 1.43 % | 70x |
| `synth.prophet` | 1.17 % | 85x |
| `synth.poly` | 1.14 % | 88x |
| `synth.strings` | 0.77 % | 129x |
| `synth.organ` | 0.68 % | 146x |
| `synth.wave` | 0.57 % | 176x |
| `synth.mono` | 0.56 % | 177x |
| `synth.drums` | 0.46 % | 217x |
| `synth.sid` | 0.41 % | 241x |
| `synth.sampler` | 0.33 % | 307x |
| `synth.chip` | 0.23 % | 427x |
| `synth.basic` | 0.23 % | 436x |
| `synth.gameboy` | 0.14 % | 733x |

## Effects (one instance, stereo saw + noise bursts)

| Device | CPU (one core) | Real-time factor |
| --- | ---: | ---: |
| `fx.exciter` | 1.68 % | 60x |
| `fx.hall` | 1.34 % | 75x |
| `fx.vintage_eq` | 1.11 % | 90x |
| `fx.tape` | 1.07 % | 94x |
| `fx.drive` | 0.61 % | 164x |
| `fx.plate` | 0.57 % | 176x |
| `fx.spring` | 0.56 % | 180x |
| `fx.lofi` | 0.46 % | 219x |
| `fx.ensemble` | 0.44 % | 226x |
| `fx.multiband` | 0.35 % | 286x |
| `fx.delay` | 0.24 % | 414x |
| `fx.flanger` | 0.22 % | 463x |
| `fx.transient` | 0.19 % | 514x |
| `fx.compressor` | 0.17 % | 577x |
| `fx.deesser` | 0.15 % | 647x |
| `fx.chorus` | 0.14 % | 717x |
| `fx.phaser` | 0.13 % | 776x |
| `fx.limiter` | 0.09 % | 1070x |
| `fx.gate` | 0.06 % | 1593x |
| `fx.filter` | 0.05 % | 1934x |
| `fx.eq` | 0.03 % | 3325x |
| `fx.utility` | 0.01 % | 7047x |
| `fx.bitcrush` | 0.01 % | 11484x |

## History

| Change | Stress project RTF (20 s, with tails) |
| --- | ---: |
| Baseline (bench crate added) | 4.5x |
| Flush denormals on the audio thread | 6.8x |
| Sorted note index per track (arrangement: 155 -> 135 µs per block) | 7.1x |
| Tracks render in parallel, 4 threads (stress project now has more devices: 4.6x on 1 thread) | 8.1x |
