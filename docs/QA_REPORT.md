# QA report

What the cross-cutting test layer covers, what it found, and what is still open. Owned by QA;
other workstreams: add a line under **Open** rather than editing the rest.

## The test layer

| Suite | Where | Runs in CI | What it checks |
| --- | --- | --- | --- |
| Server end to end | `crates/studio-e2e/tests/server_{http,ws,mcp,stdio}.rs`, `smoke.rs` | `rust` (`cargo test --workspace`) | The studio on a free port over a real socket: HTTP edits, undo/redo, atomic batches, render, save/open/new, the action log; WebSocket broadcasts to every client; MCP `initialize`, `tools/list`, calls, errors, and every tool with empty args never panics or hangs; MCP over stdio in-process |
| Command properties | `crates/studio-e2e/tests/commands_prop.rs` | `rust` | Random sequences of commands, batches, undo and redo never panic; undo/redo restore exactly; failures change nothing; the project stays valid and round-trips through JSON |
| Every device renders | `crates/studio-e2e/tests/devices_render.rs` | `rust` | Every registered instrument and effect renders 1 s of notes at defaults, at every parameter's min and max and at every preset, with no NaN, infinity, denormals or runaway level; instruments make sound; effects are silent on silence |
| Sound quality | `crates/studio-qa` (report: `docs/sound-quality.md`, `cargo run -p studio-qa --bin sound-report`) | `rust` | Every built-in device on a bench: aliasing (48 vs 192 kHz), clicks on note on/off and voice steal, DC, stereo phase, envelope timing, zipper noise of every effect parameter, effect gain and aliasing, reverb ringing and RT60, delay times, tuning across the keyboard, sample-rate independence, and each emulation's traits against its hardware's published figures; limits and reasoned exemptions in `limits.rs` |
| UI end to end | `ui/e2e/*.spec.ts` (Playwright, Chromium) | `ui-e2e` | The built UI against a real studio: tracks, synths from the browser, piano-roll drawing, mixer, undo/redo (buttons and keys), save/open/new; after each action the model is checked through `/api/project`; screenshots are attached to the report |

Journeys run against the real app as a producer would use it, and what they found: [qa-report.md](qa-report.md).

Run locally:

```sh
cargo test -p studio-e2e                       # all Rust suites, < 1 min
PROPTEST_CASES=20000 cargo test -p studio-e2e --test commands_prop   # a longer property run
cd ui && pnpm build && pnpm e2e               # needs target/debug/nervess-studio (or STUDIO_BIN)
```

### When you add a `Command` variant

`commands_prop.rs` matches `Command` exhaustively, so a new variant does not compile there until the
generator builds it: add it to `variant_index` and to `build` (pick ids from the project like the
neighbouring variants do), and any new project invariant to `check_valid`. This is deliberate: it
is what keeps every command covered by the undo and round-trip properties.

## Bugs found and fixed

| Bug | Found by | Fix |
| --- | --- | --- |
| `main` red: `clippy::drop_non_drop` in the plugin scan cache test | main health check | #81 |
| `main` did not build: `studio-dsp` listed twice in `studio-engine/Cargo.toml` after two merges | PR CI | #95 |
| Devices added from the UI were named after their kind (`synth.poly`) | Playwright suite | #91 |
| Floats did not round-trip exactly through JSON (projects and commands) | property tests | #90 |
| NaN faders/pans, NaN or infinite loop regions, unchecked `DuplicateClip` starts and clip ends overflowing to infinity were accepted; JSON saved them as `null` and the project could not be opened again | property tests | #93 |
| Offline renders from far before the start, or of absurd lengths, crashed the studio | server suite | #87 |
| `analyze_mix` far into the song aborted the studio | server suite (every-tool pass) | #101 |
| A panicking MCP tool took the whole studio down instead of answering an error | server suite | #94 |
| MCP over stdio dropped lines that are not JSON without the `-32700` parse error JSON-RPC asks for | server suite (stdio) | #197 |
| `POST /api/commands` and MCP `execute` accepted unknown device kinds and effects as instruments (and the reverse) | server suite | #201 |
| `POST /api/render` was the only render not logged as a taste event | server suite | #183 |

The device suite found no device bugs. Notes from it: without the renderer's `FlushDenormals`
guard (#85) about 15 devices put out denormals as their filters decay (chip, organ, poly, filter,
phaser, multiband...), so devices must keep being run under the guard; `fx.chorus`, `fx.lofi` and
`fx.tape` make noise from silence by design (the suite's `NOISY` list); `fx.drive` with bias
("Crunch", "Wavefold Synth") puts out a ~0.03 thump for a few ms while its 10 Hz DC blocker
settles (`crates/studio-fx/src/drive.rs`); the highest peaks at defaults/presets are
`synth.gameboy` "Chord Arp" (1.92) and `fx.transient` "Parallel Smack" (2.75).

## Open

### Long MCP renders freeze the UI

`routes/mcp.rs` (`post_mcp`) runs every tool while holding the studio lock, so a long render or
analysis blocks every HTTP and WebSocket request until it finishes. Measured in a debug test
build: `spectrum {"seconds": 20}` 7.7 s, `analyze_mix {"seconds": 20}` with two tracks over 10 s;
at the allowed 600 s that is minutes.
Repro: start the studio, add a track with notes, call MCP `tools/call analyze_mix
{"seconds": 600}` and at the same time `GET /api/project`: the GET waits for the render.
Suggested fix: clone the project under the lock and render in `spawn_blocking`, or lower the caps.

### Floats in `/api/project` and `actions.jsonl` differ in the last digits

Some `f32` values read `0.800000011920929` in one and `0.8` in the other (f32 widened to f64 on one
path). Harmless for playback; tests compare at f32 precision. Worth one serialisation path.

### CI on `main` only runs for some merges

The `automerge` job merges with `GITHUB_TOKEN`, and pushes made with that token do not trigger
workflows, so a merge by automerge gets no `push: [main]` run. Only merges made another way (by
hand or with another token) run CI on `main`. Until mid-afternoon `main` had one push run, and it
broke twice (#81, #95); both times it showed up only as red CI on unrelated PRs.
Repro: `list_workflow_runs` with `event=push, branch=main`; compare it with the merged PRs.
Suggested fix (needs the owner): merge with a GitHub App token or PAT so every merge is tested on
`main`, or add a `schedule:` trigger.

### Two PRs that each pass can still break `main`

CI tests a PR against the base it was pushed on. A PR that is green on a base 20 merges old can
still conflict semantically. Today: the duplicate dependency fixed in #95, and #99 (the property
tests, with their exhaustive `Command` match) merging seconds after #100 (which added
`SetAudioClip`), so `studio-e2e` stopped compiling until #213. A merge queue, or
requiring branches to be up to date before merging, would close this. Until then the QA health
check (fmt, clippy, workspace tests, UI typecheck/test/build every ~20 min) is the backstop.

### GitHub Actions stopped for ~4.5 hours

From about 12:46 to 17:20 UTC every workflow run failed within ~4 s: jobs got no runner, no steps
and no logs (likely an account-level Actions limit after ~500 runs in the day), so nothing could
merge. Each push during an outage spends a run that cannot pass; with this many agents it is
worth keeping CI lean (path filters, caches) and not re-pushing to "kick" CI.

### Shared `CARGO_TARGET_DIR` across worktrees gives stale builds

Worktrees of the same workspace that share one target dir also share the artifacts of path crates,
so building crate X in worktree A can overwrite the build of X from worktree B's sources.
Repro: two worktrees with different edits to `studio-dsp`, same `CARGO_TARGET_DIR`; build A, then
test in B without touching B's files: B runs A's `studio-dsp`.
Workaround: one target dir per worktree for experiments (or `cargo clean -p <crate>`).
