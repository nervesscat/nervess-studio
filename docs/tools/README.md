# Doc tools

`docgen/` writes the generated parts of the manual from the code, so they cannot drift:

- `docs/manual/devices/`: a page per built-in instrument and effect, from its `DeviceInfo` and
  presets (every parameter, range, default, unit, choice; every preset with its tags and values);
- `docs/manual/mcp/`: the MCP reference, from the server's own `tools/list`, `resources/list` and
  `prompts/list`, with an example call per tool. The examples in `docgen/examples.json` run in
  order against a fresh session (`"as": "human"` plays the human's part, `"shown": false` runs a
  call without listing it, `"volatile": true` shows only the result's shape, for measurements).

```sh
cargo run --manifest-path docs/tools/docgen/Cargo.toml             # rewrite the pages
cargo run --manifest-path docs/tools/docgen/Cargo.toml -- --check  # verify only (CI runs this)
```

Run it after changing a device's parameters or presets, or an MCP tool, and commit the result.
A new tool gets a page on its own; add an example for it to `examples.json`.

`docs/manual/shortcuts.md` is generated from the UI's keymap (`ui/src/shortcuts/keymap.ts`) by
`keymapMarkdown()`; a unit test fails when the page is stale. After changing a shortcut, rewrite
it from `ui/`:

```sh
UPDATE_DOCS=1 pnpm vitest run src/shortcuts/keymapDoc.test.ts
```
