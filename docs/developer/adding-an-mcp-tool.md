# Adding an MCP tool

Agents drive the studio through the tools in `crates/studio-mcp/src/tools/`. A tool is a name, a
description, a JSON Schema for its arguments and a function. Tools never change the project
directly: they build `Command`s and run them through the session, so an agent's edit is
undoable and logged exactly like the human's.

## The `Tool` struct

From `crates/studio-mcp/src/lib.rs`:

```rust
/// What a tool call can reach.
pub struct Ctx<'a> {
    pub session: &'a mut Session,
    /// The calling agent, as the action log records it.
    pub actor: Actor,
    /// Where renders and the action log live.
    pub data_dir: PathBuf,
}

pub type ToolFn = fn(&mut Ctx, &Value) -> Result<Value, String>;

pub struct Tool {
    pub name: &'static str,
    pub description: &'static str,
    /// JSON Schema of the arguments.
    pub input_schema: fn() -> Value,
    pub call: ToolFn,
}
```

`handle` answers `tools/list` from `tools::all()` and runs `tools/call` by name. An `Ok(value)`
goes back as `structuredContent` (plus the same as pretty JSON text); an `Err(message)` as text
with `isError: true`. So **error messages are for the agent**: say what was wrong and what would
be right ("`pan` = 2 is outside -1..1", "no track named \"Drums\"; tracks: 1 \"Bass\"").

The `description` is the tool's manual. Agents choose tools and shape arguments from it alone,
so say what it does, the units, the defaults, the accepted shapes (ids or names, beats or
`"bar.beat"`), and that it is undoable if it edits.

## The helpers

- **`args.rs`**: typed argument readers whose errors name the argument: `f64`, `opt_f64`,
  `f64_or`, `u64`, `opt_u64`, `opt_i64`, `str`, `opt_str`, `opt_bool`, `bool_or`, `has`, and
  `opt` / `req` to deserialise any shape. `in_range(key, v, lo, hi)` checks a range.
- **`resolve.rs`**: let agents say names instead of ids. `track_arg(p, args, "track")`,
  `clip_arg(p, args, "clip")`, `device_arg(p, args, "device")` accept an id or a name
  (case-insensitive; an ambiguous name is an error listing the ids). Devices also take paths:
  `"Bass"` (its instrument), `"Bass/Delay"` or `"Bass/fx.delay"` or `"Bass/2"` (an effect by
  name, kind or 1-based position), `"master/Limiter"`. `devices(p)` and `locate(p, id)` say
  where every device sits. Reuse `DEVICE_DOC` from `tools/devices.rs` in schemas that take a
  device.
- **`notation.rs`**: `position_arg` (beats or `"bar.beat"`), `length_arg` (beats, `"1/8"`,
  `"2 bars"`), `notes_arg` (note text, note arrays or step grids), `format_position`,
  `format_notes`, `beats_per_bar`. **`pitch.rs`**: note names. **`catalog.rs`**: device kinds by
  key, short name or search words (`resolve_kind`), presets (`preset`, `preset_params`).
- **`plan.rs`**: commands as one undo step.
  - `Plan::new(ctx)`, then `plan.push(command)` or `plan.create(command) -> Id`: each is applied
    at once to a scratch copy of the project, so it is validated early and the ids it creates
    are known for the next command (add a track, then an instrument on it, then a clip).
    `plan.project()` is the project as it will be.
  - `plan.commit(ctx)` runs them all with `Session::execute_batch(&ctx.actor, Source::Mcp, ..)`:
    one undo step, logged like any edit. `apply` is deterministic, so the session allocates the
    ids the scratch copy did.
  - `run(ctx, commands)` when no ids are needed in between.
  - `reply(ctx, value)` adds the new `revision` to an editing tool's result.

## Rules

- **Edits go through commands**, always via `Plan` / `run` (or `ctx.session.execute_batch`).
  If no command can express what the tool needs, add one first
  ([adding-a-command.md](adding-a-command.md)).
- **One tool call is one undo step**, so the human can take back an agent's whole move with one
  undo, and the taste profile can judge it as one step.
- **Non-edits that say something about taste are logged** with `ctx.session.note_event`, as the
  existing tools do: `render_and_analyze`, `analyze_mix` and `spectrum` log `render`; loading a
  preset logs `preset_load` (`tracks::note_preset`); `log_feedback` logs `feedback`.
- **Read-only tools** read `ctx.session.project()`, `studio_engine` renders of a clone, or the
  log (`ctx.data_dir.join("actions.jsonl")`), and never touch the session's project.
- Tool names are unique (`testing.rs` checks); use `verb_noun` like the rest.

## Example: an `add_marker` tool

There is a `Command::AddMarker` but no tool for it yet (agents can only reach it through
`execute`). A new area module, `crates/studio-mcp/src/tools/markers.rs`:

```rust
//! Arrangement markers: section starts agents can place by bar.

use crate::notation::{beats_per_bar, format_position, position_arg};
use crate::plan::{reply, run};
use crate::{args, Ctx, Tool};
use serde_json::{json, Value};
use studio_core::Command;

pub fn tools() -> Vec<Tool> {
    vec![Tool {
        name: "add_marker",
        description: "Add an arrangement marker (a section start such as \"Intro\" or \"Drop\") at `at`: beats or \"bar.beat\" (\"9.1\" is bar 9). A section runs to the next marker; analyze_mix reports levels per section. Undoable.",
        input_schema: || json!({ "type": "object", "properties": {
            "at": { "type": ["number", "string"], "description": "Beats, or \"bar.beat\" (1-based)" },
            "name": { "type": "string", "description": "Default \"Marker <n>\"" },
            "color": { "type": "string", "description": "Hex colour, e.g. #4ea1d3" },
        }, "required": ["at"] }),
        call: add_marker,
    }]
}

fn add_marker(ctx: &mut Ctx, a: &Value) -> Result<Value, String> {
    let bpb = beats_per_bar(ctx.session.project().time_signature);
    let beat = position_arg(a, "at", bpb)?
        .ok_or("missing argument `at` (beats or \"bar.beat\")")?;
    let outcomes = run(
        ctx,
        vec![Command::AddMarker {
            beat,
            name: args::opt_str(a, "name")?.map(String::from),
            color: args::opt_str(a, "color")?.map(String::from),
        }],
    )?;
    Ok(reply(
        ctx,
        json!({ "marker": outcomes[0].created[0], "at": format_position(beat, bpb) }),
    ))
}
```

Register it in `crates/studio-mcp/src/tools/mod.rs`, one `pub mod` and one line in `all()`:

```rust
pub mod markers;

pub fn all() -> Vec<Tool> {
    let mut v = Vec::new();
    // ...
    v.extend(markers::tools());
    v
}
```

A tool that belongs to an existing area goes in that module's `tools()` instead.

## Tests

`crates/studio-mcp/src/testing.rs` gives a fresh studio driven through `handle`, the way a
client sends requests:

- `Studio::new()`: an empty project and its own temp data dir.
- `s.call(tool, args) -> Result<Value, String>`: `Ok(structuredContent)` or the error text.
- `s.ok(tool, args) -> Value`: a call that must succeed.
- `s.rpc(method, params)`: any JSON-RPC method; `s.project()`: the project now.

Each tool module tests itself this way, at the bottom of the file:

```rust
#[cfg(test)]
mod tests {
    use crate::testing::Studio;
    use serde_json::json;

    #[test]
    fn adds_a_marker_at_a_bar_and_undoes() {
        let mut s = Studio::new();
        let v = s.ok("add_marker", json!({ "at": "9.1", "name": "Drop" }));
        assert_eq!(v["at"], "9.1");
        assert_eq!(s.project().markers[0].beat, 32.0);
        assert!(s.call("add_marker", json!({ "at": -1 })).is_err());
        s.ok("undo", json!({}));
        assert!(s.project().markers.is_empty());
    }
}
```

Tools that need a project set one up with other tools first, as
`crates/studio-mcp/src/tools/render.rs` does:

```rust
s.ok("create_track", json!({ "name": "Lead", "instrument": "basic", "notes": "C4 E4 G4 C5" }));
```

Test what an agent relies on: it does what it says, a bad argument is an error that names it,
and an edit is one undo step. Then:

```sh
export PATH=$HOME/.cargo/bin:$PATH
cargo test -p studio-mcp markers
cargo fmt --all
```

## After it works

- **Regenerate the MCP reference**: `docs/manual/mcp/` is generated from every tool's
  `description` and `input_schema`:
  `cargo run --manifest-path docs/tools/docgen/Cargo.toml` (the generator is being added in a
  parallel change; CI checks that the generated pages are current).
- If the tool changes how an agent should start, update `guide::INSTRUCTIONS`
  (`crates/studio-mcp/src/guide.rs`), the text every client receives with `initialize`, and the
  agent guide in [`../agents/`](../agents/README.md).
- Resources (`resources.rs`, `Resource { uri, name, description, mime_type, read }`) and
  prompts (`prompts.rs`, `Prompt { name, description, arguments, render }`) are added the same
  way: one entry in their `all()`.
