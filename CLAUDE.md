# nervess-studio: how to work here

A DAW for humans and AI agents alike: retro synths and effects, plugin hosting, a dense
professional UI, and an MCP server through which agents compose, edit and mix. Read
`docs/ARCHITECTURE.md` once; `docs/ROADMAP.md` lists what is planned.

## Invariants (do not break these)

- **Every edit is a `studio_core::Command`** executed through `Session::execute` /
  `execute_batch`. The UI, the MCP server and scripts never mutate the project any other way.
  That is what gives undo/redo and a complete action log. New editing feature → new command
  variant in `crates/studio-core/src/command.rs` + a case in `apply` + a test.
- **Non-edits that say something about taste** (play, stop, audition, render, preset browse)
  are logged with `Session::note_event`.
- **Audio-thread code** (`Instrument::render`, `Effect::process`, `Renderer::render_block`) does
  not allocate, lock or block.
- **Devices describe themselves** (`DeviceInfo`, `ParamInfo`): the UI's knobs and the MCP's
  parameter lists are generated from that, so never hardcode a device's params elsewhere.
- **The UI's types mirror the Rust model**: `ui/src/api/types.ts` follows `studio-core` and
  `studio-device`. Change both together.

## Where things go (one owner per file keeps parallel work conflict-free)

- New instrument: `crates/studio-synths/src/<name>.rs` + one line in `REGISTRY` (`lib.rs`).
- New effect: `crates/studio-fx/src/<name>.rs` + one line in `REGISTRY`.
- New DSP block: `crates/studio-dsp/src/<block>.rs` + `pub mod` in `lib.rs`.
- New MCP tools: `crates/studio-mcp/src/tools/<area>.rs` + one line in `tools/mod.rs`.
- UI: one folder per panel under `ui/src/panels/<Panel>/`; shared widgets in
  `ui/src/components/`.
- Device kinds are namespaced: `synth.<name>`, `fx.<name>`, later `clap:<id>`, `vst3:<id>`.

## Checks: keep them light (this is built on a slow 4-core laptop)

Rust is at `~/.cargo/bin`; in a non-interactive shell run `export PATH=$HOME/.cargo/bin:$PATH`.
All checkouts share one target dir and build with 2 jobs (set in `../.cargo/config.toml`), so
cargo may wait on a lock while another build runs: that is expected, wait for it.

- Rust: `cargo test -p <crate you changed>` (plus direct dependents only if you changed a public
  API), and `cargo fmt --all`. Never `cargo build --release`, never the whole workspace's tests
  locally unless you changed `studio-core`. CI runs everything.
- UI (in `ui/`): `pnpm typecheck` and `pnpm vitest run <related test files>`. No dev servers
  or browsers unless the task is specifically about how something looks.
- Write a few focused tests per feature (does it make sound, does it stay in range, does the
  command undo) rather than exhaustive suites. Prefer more working code over more tests.
- DSP tests render short buffers (≤ 1 s at 48 kHz).

## Git

- Branch from `origin/main`, one feature per branch, worktree next to the main checkout:
  `git worktree add ../nervess-studio-<branch> -b <branch> origin/main`.
- Small, focused PRs. Open as a draft; marking it ready runs CI, and a ready PR whose checks
  pass merges itself (squash). If it conflicts or CI fails, rebase on `origin/main`, fix, push.
- If CI fails in code you did not touch, `main` may be broken: check `origin/main` locally and
  fix it in a separate small PR.
- Commit messages and PR text describe the change in this repo's own terms.
