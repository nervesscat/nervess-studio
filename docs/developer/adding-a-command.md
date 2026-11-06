# Adding a command

Every change to a project is a `studio_core::Command` run through `Session::execute` or
`Session::execute_batch`. That single path is what makes every edit undoable, atomic and logged
the same way, whether the human made it in the UI or an agent made it over MCP. So a new editing
feature always starts here: a new variant in `crates/studio-core/src/command.rs`, a case in
`apply`, and a test.

## How commands work

```rust
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Command {
    // ...
    ResizeClip { clip: Id, length: Beats },
    RenameClip { clip: Id, name: String },
    // ...
}

/// Applies a command to the project. On error the project is left unchanged.
pub fn apply(p: &mut Project, cmd: &Command) -> Result<Outcome, CommandError> { /* ... */ }
```

- The serde shape **is** the wire format: `ResizeClip { clip: 7, length: 8.0 }` is
  `{"type": "resize_clip", "clip": 7, "length": 8.0}` in a UI request (`POST /api/commands`), in
  the MCP `execute` tool and in every line of the action log. Keep variants self-describing and
  serialisable, and never rename one that has shipped (old logs and replays use the name).
- `apply` validates first and mutates second, so a failed command leaves the project as it was.
  (`Session` also applies to a clone and swaps it in only on success, but `apply` itself is used
  directly by the MCP `Plan` and the log `Replay`, so keep it clean.)
- Anything the command creates gets its id from `p.alloc_id()` and goes in `out.created`; tools
  and the UI read new ids from the `Outcome`. `apply` must be deterministic: the same command on
  the same project allocates the same ids (the MCP `Plan` and `studio_log::replay` depend on it).
- Errors are `CommandError`: `NoTrack`, `NoClip`, `NoNote`, `NoDevice`, `NoMarker`, or
  `Invalid(String)` with a message a human or agent can act on. Use the helpers at the bottom of
  `command.rs`: `track_mut`, `clip_mut`, `device_mut`, `midi_notes`, `marker_mut`,
  `check_beat`, `check_finite`, `check_span`, `validate_notes`.

## Example: setting an audio clip's gain

`ClipContent::Audio` has a `gain_db` field that no command sets yet. Adding one:

**1. The variant** (in the "Clips" group of `Command`):

```rust
    /// Sets an audio clip's gain in dB (clamped to -144..24).
    SetClipGain {
        clip: Id,
        gain_db: f32,
    },
```

**2. The case in `apply`:**

```rust
        SetClipGain { clip, gain_db } => {
            check_finite(*gain_db)?;
            match &mut clip_mut(p, *clip)?.content {
                ClipContent::Audio { gain_db: g, .. } => *g = gain_db.clamp(-144.0, 24.0),
                ClipContent::Midi { .. } => {
                    return Err(CommandError::Invalid("not an audio clip".into()))
                }
            }
        }
```

**3. A test** in `crates/studio-core/src/tests.rs`, in the style of the ones there
(`notes_go_into_a_clip_and_undo_restores`, `a_failed_command_changes_nothing`): it works, it
undoes, and a bad input changes nothing.

```rust
#[test]
fn clip_gain_sets_and_undoes_and_rejects_midi_clips() {
    let mut s = session();
    let me = Actor::human();
    let t = s
        .execute(&me, Source::Ui, Command::AddTrack {
            name: "Vox".into(), kind: TrackKind::Audio, color: None, index: None,
        })
        .unwrap()
        .created[0];
    let c = s
        .execute(&me, Source::Ui, Command::AddAudioClip {
            track: t, start: 0.0, length: 4.0, source: "vox.wav".into(), name: None,
        })
        .unwrap()
        .created[0];
    s.execute(&me, Source::Ui, Command::SetClipGain { clip: c, gain_db: -6.0 })
        .unwrap();
    assert!(matches!(
        s.project().clip(c).unwrap().content,
        ClipContent::Audio { gain_db, .. } if gain_db == -6.0
    ));
    assert!(s.undo(&me, Source::Ui));
    assert!(matches!(
        s.project().clip(c).unwrap().content,
        ClipContent::Audio { gain_db, .. } if gain_db == 0.0
    ));

    let synth = add_synth_track(&mut s);
    let midi = s
        .execute(&me, Source::Ui, Command::AddMidiClip {
            track: synth, start: 0.0, length: 4.0, name: None,
        })
        .unwrap()
        .created[0];
    let before = s.project().clone();
    assert!(s
        .execute(&me, Source::Ui, Command::SetClipGain { clip: midi, gain_db: -6.0 })
        .is_err());
    assert_eq!(s.project(), &before);
}
```

**4. Run the tests.** `studio-core` is the one crate whose changes justify the whole
workspace's tests locally, since everything depends on it:

```sh
export PATH=$HOME/.cargo/bin:$PATH
cargo test -p studio-core
cargo test --workspace   # after a studio-core change only
cargo fmt --all
```

## What else to touch

The variant and `apply` are the change; these keep the rest of the studio in step with it.

- **The MCP `execute` description.** `COMMANDS_DOC` in `crates/studio-mcp/src/tools/project.rs`
  lists every command type with its fields, as agents read it. Add the new one there
  (`set_clip_gain{clip,gain_db}`). If agents should reach it more ergonomically (names instead
  of ids, one call), add or extend a tool: [adding-an-mcp-tool.md](adding-an-mcp-tool.md).
- **The UI.** In `ui/src/api/types.ts`, `Command` is deliberately loose
  (`{ type: string; [field: string]: unknown }`), so a new variant needs no type change; panels
  send it with `useStudio.getState().run({ type: "set_clip_gain", clip, gain_db: -6 })`. What
  *does* need mirroring is the model: a new or changed field on `Project`, `Track`, `Clip`,
  `Device`... must change in `types.ts` in the same PR. The action log panel
  (`ui/src/panels/ActionLog/describe.ts`, `describeCommand`) turns commands into sentences; add a
  case so the log reads well.
- **The engine.** If the new state should be heard, make the renderer
  (`crates/studio-engine/src/renderer.rs`) use it, through `Syncer::prepare` (control side) and
  never by allocating in `render_block`.
- **Saved projects.** A command that only changes existing fields needs nothing. A new model
  field needs `#[serde(default)]` (as `Project::markers` has) so older project files and logs
  still load; a breaking model change needs a format version bump and a migration in
  `crates/studio-files/src/project.rs`.
- **The action log** needs nothing: `studio_log::query` matches commands by their serde tag and
  devices by a `device` field, so new variants are covered without listing them, and `Replay`
  re-applies them with `apply`.
- **Generated docs.** If you changed a tool description, regenerate:
  `cargo run --manifest-path docs/tools/docgen/Cargo.toml` (being added in a parallel change; CI
  checks the output is current).

## Not an edit? Log an event instead

Some actions change nothing in the project but say something about taste: playing, stopping,
seeking, auditioning a note, browsing or loading a preset, rendering. Those are not commands;
they are events, logged with `Session::note_event` and read back by the taste profile:

```rust
ctx.session.note_event(
    &actor,
    Source::Mcp,
    "preset_load",
    json!({ "device": device, "kind": kind, "preset": preset }),
);
```

Events in use: `play`, `stop`, `seek`, `loop`, `audition`, `preset_browse`, `preset_load`,
`render`, `feedback`, and the server's `session_start`, `session_end` and `project_loaded`
(which carry a full project snapshot for the log replay). From the UI, call
`useStudio.getState().note(what, detail)` (it posts to `/api/event`); from a server route,
`session.note_event(&Actor::human(), Source::Ui, ..)`. Reuse an existing `what` when it fits:
`studio-log`'s taste code looks for those names (for example `preset_load` with
`{device, kind, preset}` ties a preset to a device's life).
