# Developer guide

How nervess-studio is put together and how to add to it. Start with
[`../ARCHITECTURE.md`](../ARCHITECTURE.md) for the one-page overview; [`../ROADMAP.md`](../ROADMAP.md)
lists what is planned, and [`../../CLAUDE.md`](../../CLAUDE.md) holds the working rules these pages
expand on.

| Page | What it covers |
| --- | --- |
| [architecture.md](architecture.md) | Every crate, its dependencies and its main types; the edit flow, the action log, the engine, the server, MCP, files, plugin hosting, the UI |
| [adding-a-synth.md](adding-a-synth.md) | A new built-in instrument in `studio-synths` |
| [adding-an-effect.md](adding-an-effect.md) | A new built-in effect in `studio-fx` |
| [adding-a-dsp-block.md](adding-a-dsp-block.md) | A new building block in `studio-dsp` |
| [adding-a-command.md](adding-a-command.md) | A new `Command` variant: how every edit enters the project |
| [adding-an-mcp-tool.md](adding-an-mcp-tool.md) | A new tool agents can call |
| [adding-a-panel.md](adding-a-panel.md) | A new UI panel |
| [error-log.md](error-log.md) | The dev error log: what is captured, how to read it (HTTP, MCP, `nervess errors`), how to debug with it |
| [testing.md](testing.md) | What to run locally, what CI runs, how PRs merge |

For the agent side (driving the studio over MCP) see [`../agents/`](../agents/README.md).

## Invariants

These hold everywhere; a change that breaks one is wrong even if its tests pass.

- **Every edit is a `studio_core::Command`**, executed through `Session::execute` /
  `Session::execute_batch`. The UI, the MCP server and scripts never mutate the project any
  other way: that is what gives undo/redo and a complete action log. A new editing feature is a
  new variant in `crates/studio-core/src/command.rs`, a case in `apply`, and a test.
- **Non-edits that say something about taste** (play, stop, audition, render, preset browse)
  are logged with `Session::note_event`.
- **Audio-thread code** (`Instrument::render`, `Effect::process`, `Renderer::render_block`)
  does not allocate, lock or block.
- **Devices describe themselves** (`DeviceInfo`, `ParamInfo`): the UI's knobs and the MCP
  parameter lists are generated from that, so a device's parameters are never hardcoded
  elsewhere.
- **The UI's types mirror the Rust model**: `ui/src/api/types.ts` follows `studio-core` and
  `studio-device`. Change both together.

## Where things go

One owner per file keeps parallel work conflict-free:

| Adding | Files |
| --- | --- |
| Instrument | `crates/studio-synths/src/<name>.rs` + one line in `REGISTRY` (`lib.rs`) |
| Effect | `crates/studio-fx/src/<name>.rs` + one line in `REGISTRY` (`lib.rs`) |
| DSP block | `crates/studio-dsp/src/<block>.rs` + `pub mod` (and usually a `pub use`) in `lib.rs` |
| MCP tools | `crates/studio-mcp/src/tools/<area>.rs` + one line in `tools/mod.rs` |
| HTTP routes | `crates/studio-server/src/routes/<area>.rs` + one `.merge(...)` in `routes::app` |
| UI panel | `ui/src/panels/<Panel>/`; shared widgets in `ui/src/components/` |

Device kinds are namespaced: `synth.<name>`, `fx.<name>`, and for hosted plugins `clap:<id>` and
`vst3:<id>`.

## Generated reference

The device pages (`docs/manual/devices/`) and the MCP tool reference (`docs/manual/mcp/`) are
generated from the code's own descriptions (`DeviceInfo`, `ParamInfo`, `Preset`, each `Tool`'s
`description` and `input_schema`). After changing any of those, regenerate them:

```sh
cargo run --manifest-path docs/tools/docgen/Cargo.toml
```

The generator is being added in a parallel change; once it lands, CI checks that the generated
pages are up to date, so commit them with the change that caused them.

## Checking the Windows build

From Linux, the workspace can be type-checked for Windows without a Windows machine (no C cross
compiler is needed):

```sh
rustup target add x86_64-pc-windows-gnu
cargo check --workspace --all-targets --target x86_64-pc-windows-gnu
```
