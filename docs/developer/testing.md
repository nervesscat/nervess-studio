# Testing

The studio is built on a slow 4-core laptop, so local checks stay light and CI runs everything.
Test what matters for each feature (does it make sound, does it stay in range, does the command
undo) with a few focused tests rather than exhaustive suites.

## Locally: the light policy

Rust is at `~/.cargo/bin`; in a non-interactive shell first run
`export PATH=$HOME/.cargo/bin:$PATH`. All checkouts share one target dir and build with two jobs
(set in `../.cargo/config.toml`, next to the checkouts), so cargo may wait on a lock while
another build runs: that is expected, wait for it.

| You changed | Run |
| --- | --- |
| One Rust crate | `cargo test -p <crate>` and `cargo fmt --all` |
| A crate's public API | also `cargo test -p <dependent>` for its direct dependents |
| `studio-core` | `cargo test --workspace` (everything depends on it) |
| The UI | in `ui/`: `pnpm typecheck` and `pnpm vitest run <related test files>` |

Never `cargo build --release` locally, and never the whole workspace's tests unless you changed
`studio-core`. No dev servers or browsers unless the task is about how something looks.

DSP tests render short buffers: at most 1 s at 48 kHz.

## Rust tests per crate

Unit tests live next to the code, in `#[cfg(test)] mod tests` at the bottom of each module.

| Crate | What its tests check | Pattern |
| --- | --- | --- |
| `studio-core` | Commands apply, validate and undo; failed commands change nothing | `crates/studio-core/src/tests.rs`: a `Session`, `execute`, `undo`, compare projects |
| `studio-dsp` | Each block's known response (DC through a low pass, convergence) | In each module, e.g. `onepole.rs` |
| `studio-synths` | A note makes sound, release ends it, presets use real params in range and sound | In each module, e.g. `basic.rs`, `mono.rs` |
| `studio-fx` | Impulse and timing tests, bounded feedback, tails that die, presets in range | e.g. `delay.rs`, `limiter.rs` |
| `studio-engine` | Offline renders: a clip renders and silence follows; bounds on render ranges | `crates/studio-engine/src/lib.rs` tests |
| `studio-log` | Append, read back, rotation, sequence continuity; queries, replay, taste | In each module |
| `studio-mcp` | Every tool through `handle`, the way a client calls it | `testing::Studio` (`call`, `ok`, `rpc`), see [adding-an-mcp-tool.md](adding-an-mcp-tool.md) |
| `studio-files` | Save/open round trips, migrations, MIDI import/export, bounce | In each module |
| `studio-host` | CLAP and VST3 hosting against in-process fake plugins (`clap/fake.rs`, `vst3/fake.rs`); CLAP and LV2 against the in-tree test plugins (`studio-clap-test`, `studio-lv2-test`, built by the tests into their own target dirs), in process and through the sandbox host | No plugin files needed |
| `studio-server` | Routes and options, a real server on a free port | `crates/studio-server/src/tests.rs`, `lib.rs` (`start` with `port: 0`) |

### `studio-e2e`

`crates/studio-e2e` holds cross-cutting tests that span crates; nothing in it ships (its library
is empty, every dependency is a dev-dependency). Today `tests/smoke.rs` starts the server with
`studio_server::start` on a free port and checks `GET /api/project` over a real socket. The
crate's docs plan more files there: `server_*` (HTTP, WebSocket and MCP end to end),
`commands_prop` (proptest: undo is exact, random edits never panic, serde round-trips) and
`devices_render` (every registered device renders cleanly). It has `reqwest`,
`tokio-tungstenite` and `proptest` ready for them.

```sh
cargo test -p studio-e2e
```

### `studio-bench`

`crates/studio-bench` is the performance harness: a stress project of 16 instrument tracks
cycling through every built-in synth, with every built-in effect on a bus, and dense notes.

- `cargo test -p studio-bench` includes `tests/realtime_safety.rs`: a counting global allocator
  fails the test if `render_block`, `render_idle`, `release_notes` or `panic` allocates or frees
  while rendering the stress project. This is how "audio-thread code does not allocate" is
  enforced for every registered device.
- `tests/rt_guard.rs` runs the realtime callback (`Processor::process`) for every device and
  preset at 44.1/48/96 kHz and buffer sizes 16..2048 under `studio_bench::rt::guarded`, which
  counts allocations and (Linux x86_64) traps every system call with a seccomp filter: a lock
  that waits, a sleep, I/O or `mmap` on the audio thread fails it, naming the call.
- `tests/soak.rs` is the **soak test**: the realtime engine runs flat out (about 25x real time)
  on a guarded audio thread while the control side fires random play/stop/seek/count-in/loop,
  live notes, panic, monitoring and project edits (tracks, clips, notes, devices, parameters,
  tempo, undo/redo) at it. It fails on a panic, an allocation or system call on the audio
  thread, a non-finite block, a bad transport position or a silent run. `cargo test` runs it
  for 4 s; `make soak` runs it for 10 minutes (an hour or more of audio) across five
  rate/buffer pairs. `SOAK_SECONDS=3600 make soak` soaks longer; the seed is printed, and
  `SOAK_SEED=<seed>` replays a failing run.
- `crates/studio-e2e/tests/server_stress.rs` runs eight HTTP clients at once against a real
  server: edits, undo/redo, transport changes and reads, as a human in the UI and a few agents
  would. Every request must answer within the client's 10 s timeout (no deadlock), none may
  fail with a 5xx, and afterwards the project reads back and an edit lands. `cargo test` runs
  it for 4 s; `make soak` runs it for 2 minutes after the engine soak
  (`SERVER_STRESS_SECONDS`).
- `cargo run -p studio-bench --release --bin budget` prints the real-time factor and per-device
  costs as Markdown for [`../PERFORMANCE.md`](../PERFORMANCE.md); `cargo bench -p studio-bench`
  runs the criterion benches (`--bench devices`, `--bench renderer`). These are release builds:
  leave them to a machine with time for them, not the laptop.

## UI tests

In `ui/`:

- `pnpm typecheck`: `tsc --noEmit` over the whole UI.
- `pnpm vitest run <files>`: unit tests, `src/**/*.test.{ts,tsx}` in a Node environment
  (`vite.config.ts`). They test pure modules: panel helpers (`panels/Mixer/helpers.test.ts`,
  `panels/PianoRoll/geometry.test.ts`), layout (`layout/keymap.test.ts`), shortcuts, the store
  (`store.test.ts`). `pnpm test` runs them all (CI does).
- `pnpm e2e`: the Playwright suite in `ui/e2e/` (`tracks`, `mixer`, `pianoroll`, `undo`,
  `files` specs) against the built UI served by a real studio process in headless Chromium.
  `playwright.config.ts` starts the studio with `--port 7351 --data <fresh temp dir> --ui dist`,
  from `STUDIO_BIN`, else `../target/debug/nervess-studio`, else `cargo run -p studio-server`.
  Run `pnpm build` first. Tests share one studio and run one at a time. CI runs this; locally
  only when the work is about UI flows.

## CI: `.github/workflows/ci.yml`

Draft PRs get no CI at all (the `changes` job skips them). On a ready PR, a push to `main` or a
manual run:

| Job | Runs when | Does |
| --- | --- | --- |
| `changes` | always | `dorny/paths-filter`: `rust` if `crates/**`, `Cargo.*` or the workflows changed; `ui` if `ui/**` or the workflows changed |
| `rust` | Rust changed (or not a PR) | `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D clippy::correctness -D clippy::suspicious`, `cargo test --workspace` |
| `windows` | Rust changed | `cargo test -p studio-files -p studio-server` on Windows; reported, not gating (`continue-on-error`) |
| `ui` | UI changed | `pnpm install --frozen-lockfile`, `pnpm typecheck`, `pnpm test`, `pnpm build` |
| `ui-e2e` | UI or Rust changed | `cargo build -p studio-server`, `pnpm build`, Playwright Chromium, `pnpm e2e`; uploads the report on failure |
| `automerge` | after the above, on a ready PR from this repo | merges when every job that ran passed (skipped counts as passed) |

Once the doc generator (`docs/tools/docgen`) lands, CI also checks that `docs/manual/devices/`
and `docs/manual/mcp/` are what `cargo run --manifest-path docs/tools/docgen/Cargo.toml`
produces, so regenerate them after changing a device or a tool.

## From branch to merge

1. Branch from `origin/main` in a worktree next to the main checkout:
   `git worktree add ../nervess-studio-<branch> -b <branch> origin/main`. One feature per
   branch, small and focused.
2. Run the light checks above, then open the PR **as a draft**: no CI runs on drafts.
3. Mark it **ready for review**. That runs CI, and a ready PR whose checks pass **merges
   itself** (squash, via the `automerge` job).
4. If it conflicts or CI fails, rebase on `origin/main`, fix, push; CI runs again.
5. If CI fails in code you did not touch, `main` may be broken: check `origin/main` locally and
   fix it in a separate small PR.

Commit messages and PR text describe the change in the repo's own terms (commands, devices,
tools, panels).
