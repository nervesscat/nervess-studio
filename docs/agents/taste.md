# Following the human's taste

Everything that happens in the studio lands in one action log: every command, rejection, undo,
redo and event, by the human or by an agent, with where it came from. The taste tools read that
log back so you can make music the way this person likes it, instead of the way you would by
default. They read only; `log_feedback` is the one that writes, and only an event.

Tools: `read_actions` (`crates/studio-mcp/src/tools/log.rs`) and `query_actions`,
`list_sessions`, `taste_profile`, `taste_for_device`, `recent_feedback`, `log_feedback`
(`crates/studio-mcp/src/tools/taste.rs`), built on `studio-log` (`query.rs`, `replay.rs`,
`taste.rs`, `taste_md.rs`). The list tools answer objects with a named array: `read_actions` and
`query_actions` answer `{"actions": [...]}`, `list_sessions` answers `{"sessions": [...]}` and
`recent_feedback` answers `{"feedback": [...]}`.

## What gets logged

The log is `actions.jsonl` in the studio's data folder, one JSON object per line, rotated past
32 MiB into `actions.1.jsonl` .. `actions.3.jsonl`. Each entry:

```json
{ "seq": 412, "at_ms": 1762430000000,
  "actor": { "kind": "human", "name": "human" }, "source": "ui",
  "action": "command",
  "command": { "type": "set_param", "device": 7, "param": "cutoff", "value": 640.0 },
  "outcome": { "created": [] },
  "project": "Night Drive", "tempo_bpm": 100.0 }
```

`action` is `command` (with `command` and `outcome`), `rejected` (with `command` and `error`),
`undo`, `redo` or `event` (with `what` and `detail`). `actor.kind` is `human` or `agent`, and an
agent's `name` is the `clientInfo.name` it sent at `initialize`. `source` is `ui`, `mcp`, `api`
or `script`.

Events are the non-edits that say something about taste. The UI logs `play`, `stop`, `seek`,
`loop`, `audition` (a note played in the piano roll), `solo_listen`, `preset_browse` and
`preset_load`; the MCP tools log `preset_load` when they load a preset and `render` when you
render or measure; `log_feedback` logs `feedback`; the server logs `session_start`,
`project_loaded` (both with the full project) and `session_end`.

## The tools

### `taste_profile`: read this first

```json
{ "name": "taste_profile", "arguments": {} }
{ "name": "taste_profile", "arguments": { "format": "json" } }
{ "name": "taste_profile", "arguments": { "save": true } }
```

Everything the log says about the human, learnt by replaying the whole log once. Markdown by
default, short enough to read at the start of a session, with sections *Tempo and time*,
*Notes and key*, *Parts*, *Devices*, *Mix*, *Agent edits*, *What the human said* and *Habits*.
`format: "json"` gives the full `TasteProfile`; `save: true` also writes `taste.md` to the data
folder.

What it learns (`studio-log/src/taste.rs`):

- **Devices** (`devices`, most used first): per kind, how often it was `added` (by the human,
  by agents), `kept` (still there at the end), `removed`, `undone`, the `kept_ratio` and
  `recent_kept_ratio`, `last_used_ms`; per parameter where it `settled` on kept devices
  (`Stats`) and how often the human turned it (`human_tweaks`); per preset how often it was
  `browsed`, `loaded`, `kept` and `removed`.
- **Projects as left** at the end of each working session: `tempo`, `time_signatures`,
  `notes` (range, velocity, lengths, pitch classes, the `overall_key` and per-project `keys`,
  ranges per instrument), the `mix` (track and master levels, pan habits, effects per track,
  common track and master chains).
- **Parts** (`roles`): per role read from track names (`drums`, `bass`, `lead`, `pad`,
  `chords`, `keys`, `pluck`, `vocal`, `fx`...), the instruments, chains, levels, pan and note
  ranges the human uses for it.
- **Agents** (`agents`): how each agent's edits fared (below).
- **Feedback** (`feedback`): what the human said, newest last.
- **Span**: how much it learnt from (`entries`, `sessions`, `projects`, `human_actions`,
  `agent_actions`, the human's most used `human_commands` and `human_events`) and `drift`, the
  commands the replay could not reproduce: when `drift > 0`, the figures are approximate.

Every `Stats` has `count`, `min`, `max`, `median`, `mean`, and two recency-weighted figures:
`recent` (the median with newer values weighing more; evidence halves in weight every 30 days,
counted back from the newest entry) and `weight` (how much recent evidence there is). Prefer
`recent` over `median`: it is where the human is now. Trust a figure in proportion to its
`count` and `weight`.

### `taste_for_device`: before choosing or setting up a device

```json
{ "name": "taste_for_device", "arguments": { "kind": "synth.mono" } }
{ "name": "taste_for_device", "arguments": { "kind": "fx" } }
```

The `DeviceTaste` of one kind, or of every kind in a namespace (`synth`, `fx`), with a markdown
`summary`. When there is none, `summary` is "No history with <kind> yet." Use it to pick a kind
the human keeps (`kept_ratio`), start from presets they kept, and set parameters near where
they settle (`params.<id>.settled.recent`), in particular the ones they tweak most.

### `recent_feedback`: at the start of a session and after a round of edits

```json
{ "name": "recent_feedback", "arguments": { "limit": 20 } }
{ "name": "recent_feedback", "arguments": { "agent": "my-agent", "include_kept": true } }
```

Answers `{"feedback": [...]}`, newest first, with two kinds of items:

- `{"type": "said", "seq", "at_ms", "by", "text", "about", "sentiment"}`: what the human said,
  as logged with `log_feedback`;
- `{"type": "edit", "fate", "seq", "at_ms", "agent", "command_type", "commands", "about",
  "decided_by"}`: an agent's step that did not stay as made. `about` names what it touched
  (`fx.delay`, `track 3`); `decided_by` is the seq of the human action that decided it.

Kept edits are left out unless `include_kept: true`; edits an agent took back itself are always
left out.

**Fates.** Each undoable step an agent made ends up as one of:

| Fate | Meaning | What to learn |
| --- | --- | --- |
| `kept` | Still as the agent left it | Fine as it was |
| `adjusted` | The human changed the same value to something else | Right idea, wrong amount: look at where they took it |
| `reverted` | Set back to what it was, or what it created was removed | They did not want it |
| `undone` | The human pressed undo on it | They did not want it, quickly |
| `withdrawn` | Undone by an agent | Not judged |

Per agent, `taste_profile`'s `agents` gives `acceptance` (kept / judged steps), `survival`
((kept + adjusted) / judged), `recent_acceptance`, and the same per command type (`by_command`).
If your `add_effect` steps are often reverted but `set_param` steps kept, add fewer effects and
tune what is there.

### `log_feedback`: when the human tells you something

```json
{ "name": "log_feedback", "arguments": {
  "text": "less reverb on pads, they get muddy", "about": "pad", "sentiment": "dislike"
} }
```

Records what the human said, close to their words, as a `feedback` event (`sentiment` is
`like`, `dislike` or `neutral`; `about` is free text: a device kind, a track, a section, "mix",
"tempo"). Later sessions and other agents see it in `recent_feedback` and the profile. It is for
the human's opinions, not yours. Returns `{"logged": {...}}`.

### `query_actions`: searching the whole log

```json
{ "name": "query_actions", "arguments": { "actor_kind": "human", "device": "synth.poly", "command_types": ["set_param", "set_params"], "limit": 50 } }
{ "name": "query_actions", "arguments": { "actions": ["undo"], "since_ms": 1762400000000 } }
{ "name": "query_actions", "arguments": { "actor_kind": "human", "event_whats": ["preset_load", "audition"] } }
```

Answers `{"actions": [...]}`: entries of the whole log (rotated files included), oldest first,
newest `limit` kept (default 200). Filters (all optional, combined with AND): `actor_kind` (`human`/`agent`), `actor_name`,
`source` (`ui`, `mcp`, `api`, `script`), `actions` (`command`, `rejected`, `undo`, `redo`,
`event`), `command_types` (serde tags such as `set_param`, `add_effect`, `set_notes`),
`event_whats`, `since_ms` / `until_ms` (inclusive Unix ms), `device` (an id, a kind such as
`synth.basic`, or a namespace such as `fx`; ids are matched by what they meant at the time),
`project` (by name). An unknown value is an error ("bad filter: ...").

### `list_sessions`: the log as working sessions

```json
{ "name": "list_sessions", "arguments": { "limit": 5 } }
```

Answers `{"sessions": [...]}`: the log split wherever nothing happened for `gap_minutes` (default
30), newest `limit` (default 20). Each session: `index`, `start_seq` / `end_seq`, `start_ms` / `end_ms`, `entries`,
`by_actor` (`human`, `agent` counts), `by_action`, the `agents` that acted and the `projects`
touched. To read one, pass its `start_ms` and `end_ms` to `query_actions` as `since_ms` and
`until_ms`.

### `read_actions`: the raw tail

```json
{ "name": "read_actions", "arguments": { "limit": 30, "actor": "human" } }
```

Answers `{"actions": [...]}`: the last `limit` entries (default 100) of the live log file, newest
last, optionally only the `human`'s or `agent`s'. Quick for "what just happened" (has the human edited since my last
call?); for anything older use `query_actions`, which also reads the rotated files.

## Using taste well

1. **At the start**: `taste_profile` (markdown) and `recent_feedback`. Note the tempo range,
   keys, the instruments and chains per role, mix levels, and what they said.
2. **Before choosing a sound**: `taste_for_device` for the candidates. Prefer kinds with a high
   `recent_kept_ratio` and presets they kept; avoid ones they keep removing.
3. **When setting parameters**: start near `settled.recent` for the parameters they tweak most.
4. **Name tracks by role** ("Bass", "Pad", "Lead", "Drums"): the profile learns per role from
   track names, so this both uses and feeds it.
5. **Make your edits easy to judge**: one tool call is one undo step, so one musical idea per
   call lets the human undo exactly what they dislike, and lets the profile learn from it.
6. **After a round of edits**: `recent_feedback` again. An `adjusted` edit shows the value they
   wanted; an `undone` or `reverted` one shows what to stop doing.
7. **When the human says something**: `log_feedback`, in their words.
8. **Weigh the evidence**: a short log, a `count` of 1 or `drift > 0` is a hint, not a rule. With
   no history ("Nothing logged yet: no taste to go on."), make sensible choices and ask.
