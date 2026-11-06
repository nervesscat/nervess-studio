# studio-engine

Turns a `studio_core::Project` into sound, offline or in real time. This page is the contract
for whoever embeds the engine (the server, the desktop shell, tests).

## Offline

```rust
let audio: Stereo = studio_engine::render(&project, 48_000, from_beats, Some(seconds));
// With audio clips or frozen tracks, give the sample cache the project's folder:
let mut syncer = Syncer::new(48_000.0);
syncer.samples().set_base_dir(Some(project_dir));
let audio = studio_engine::render_with(&mut syncer, &project, 0.0, None);
```

`render` follows the tempo map, plays audio clips, routes groups, sends/returns and sidechains,
and applies delay compensation exactly as playback does. `analysis::analyze` measures the result;
`wav::write` saves it.

## Realtime

```rust
let engine = AudioEngine::start()?;          // feature "realtime": default cpal output
// or, without a device (tests, custom callbacks):
let (mut controller, mut processor) = studio_engine::realtime::channel(48_000.0);
```

`AudioEngine` derefs to a `Controller`. The `Processor` belongs to the audio callback
(`processor.process(&mut interleaved, channels)`); it never allocates, locks or blocks.

On the control side (any thread that owns the `Controller`):

| Call | When |
| --- | --- |
| `set_sample_dir(Some(dir))` | when a project is opened or saved somewhere new, before `set_project` |
| `set_project(&project)` | after every change (each executed command, undo, redo, open). Only what changed is sent; devices are built here, not on the audio thread |
| `play()`, `play_after(beats)`, `stop()`, `stop_and_return()`, `seek(beats)` | transport; `play_after` counts in, `stop_and_return` goes back to where playback started |
| `note_on/note_off(track, pitch, ..)`, `pitch_bend`, `mod_wheel` | live input (keyboard, MIDI in, piano roll preview) |
| `panic()` | all notes off, tails cleared |
| `set_hook(Some(hook))` | metronome / input monitoring (`LiveHook`) |
| `poll()` | **regularly** (e.g. every 50–100 ms): drops what the audio thread let go of and flushes queued messages |

Reading state (cheap, lock-free, from any thread): `controller.monitor()` gives a `Monitor`
(cloneable, `Send`) with `transport()` → `TransportState { playing, counting_in,
position_beats, cpu_load, xruns }` and `meters()` → `MeterFrame` (peak/RMS per track and
master, with clip flags). Stream these over the socket at UI frame rate.

Position is in beats. For a time display use `project.beats_to_seconds(position)`, which
follows tempo changes. `Renderer::latency()` reports the delay compensation in frames.

## Audio files

Audio clips name WAV files relative to the project folder (or absolute); they are decoded off
the audio thread and cached. `controller.samples().error(source)` says why a clip is silent;
`samples().forget(source)` reloads a file that changed on disk.

## Invariants

- Audio-thread code (`Processor::process`, `Renderer::render_block`, device `render`/`process`)
  does not allocate, lock or block. Anything that does belongs in `Syncer::prepare`.
- Tests never open an audio device: drive `realtime::channel` directly.
