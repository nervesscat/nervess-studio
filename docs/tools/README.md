# Doc tools

`docgen/` writes the generated parts of the manual from the code, so they cannot drift:

- `docs/manual/devices/`: a page per built-in instrument and effect, from its `DeviceInfo` and
  presets (every parameter, range, default, unit, choice; every preset with its tags and values);
- `docs/manual/mcp/`: the MCP reference, from the server's own `tools/list`, `resources/list` and
  `prompts/list`, with an example call per tool. The examples in `docgen/examples.json` run in
  order against a fresh session (`"as": "human"` plays the human's part, `"shown": false` runs a
  call without listing it, `"volatile": true` shows only the result's shape, for measurements; `"steady": {"/pointer": value}`
pins a clock reading the call takes; `{"human_request": "text"}` posts a request to the agents'
inbox as the human). The transport, live and file tools run against a stand-in host: its
transport keeps a playhead, its meters are silent and auditions play nothing.

```sh
cargo run --manifest-path docs/tools/docgen/Cargo.toml             # rewrite the pages
cargo run --manifest-path docs/tools/docgen/Cargo.toml -- --check  # verify only
```

`cargo test --workspace` runs the same check (`crates/studio-e2e/tests/generated_docs.rs`
compiles the generator in), so a change that leaves the pages stale fails the tests.

Run it after changing a device's parameters or presets, or an MCP tool, and commit the result.
A new tool gets a page on its own; add an example for it to `examples.json`.
