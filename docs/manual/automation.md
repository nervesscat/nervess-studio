# Automation

Automation makes a value change over the arrangement: a filter that opens over eight bars, a
fade-out on the master, a pan that swings in the bridge. In nervess-studio a value is automated
by an **automation lane**: a list of breakpoints for one target.

Lanes are part of the project: the engine plays them in live playback and in every render and
bounce, they are saved with the project, and every change to them is an undoable command in the
[action log](action-log.md). You draw them in the playlist's automation lanes or the
[piano roll](piano-roll.md)'s automation lane, and agents and scripts write them with
commands (below). With **Write** on in the [device rack](device-rack.md), a knob you move while
the song plays is recorded into its lane.

## In the playlist

Under the tracks, the **automation lanes** (fold them open with their fold button) line up with
the playlist's zoom and scroll. They show the lanes of the selected track, or of the master
with **Master** on: one row per automated target, with its value at the playhead, **On / Off**
and remove. **+ Automate…** adds a lane for any target that has none. Right-clicking a knob or fader
in the [device rack](device-rack.md) or the [mixer](mixer.md) offers **Automate**, which opens its
lane here.

| Gesture | Does |
| --- | --- |
| Click | Adds a point, snapped to the grid (Alt: free). Keep holding to drag it into place; Esc takes it back. |
| Drag a point | Moves it (Shift keeps its beat). |
| Double-click a point, or Enter on it | Types its exact value (`-6`, `2.4k`). |
| Right-click a point | Removes it. |
| Ctrl-drag a segment | Bends its curve; Ctrl-click straightens it. |
| Shift-drag | Selects a range: Delete removes its points, Ctrl+C / Ctrl+X / Ctrl+V copy, cut and paste them. |

## In the piano roll

Under the velocity lane, the **automation lane** (open it with its fold button) shows one
target over the clip's time: the track's volume (on the fader's scale), its pan, or any
parameter of the track's instrument and effects (frequencies on a log scale). Pick the target
in its menu; targets that already have a lane are marked ●.

| Gesture | Does |
| --- | --- |
| Click | Adds a breakpoint (the first one creates the lane). Keep holding to drag it into place; Esc takes it back. |
| Drag a point | Moves it in time and value (Shift keeps its beat). |
| Ctrl-drag between two points | Bends the curve; Ctrl-click straightens it. |
| Double-click or Enter on a point | Types its exact value. |
| Right-click or Delete on a point | Removes it (removing the last one removes the lane). |
| Arrow keys | Move the focused point. |
| On / Off | Turns the lane off without losing its points: the parameter plays its own value. |

Each gesture is one command, so Ctrl+Z undoes it. The line is drawn with the engine's own curve,
so what you see is what plays.
Points are in song beats: the lane belongs to the track (or device), not to the clip.

## What can be automated

| Target | JSON | Values |
| --- | --- | --- |
| A track's volume | `{"type": "track_volume", "track": <track id>}` | dB, like the fader |
| A track's pan | `{"type": "track_pan", "track": <track id>}` | −1 (left) to 1 (right) |
| The master volume | `{"type": "master_volume"}` | dB |
| Any device parameter | `{"type": "device_param", "device": <device id>, "param": "cutoff"}` | the parameter's own range, as its knob shows it (see the [device reference](devices/README.md) for every parameter id) |

There is at most one lane per target.

## How a lane plays

- **Points** are `{"beat": 16, "value": -6}` (beats from the song start; a beat is a quarter
  note in 4/4). Before the first point the lane holds the first value, after the last point the
  last value.
- **Curve**: each point may carry `"curve"` for the segment to the next point: `0` (default) is
  a straight line, towards `1` it starts slow and ends fast, towards `-1` the other way round.
  Two points at the same beat make a step.
- **While playing**, the lane wins over the knob or fader: device parameters are set once per
  audio block when the value changes, volumes and pans ramp smoothly across the block. Values
  are clamped to the target's range.
- **When stopped**, the knob's and fader's own values apply again, so you can still set them
  by hand. A **disabled** lane keeps its points but the target plays its manual value.
- Removing a track or a device removes the lanes that target it; undo brings them back.

## The commands

| Command | Does |
| --- | --- |
| `add_automation_lane` `{target, points?}` | A new lane for a target that has none. |
| `set_automation_points` `{lane, points}` | Replaces every point (sorted by beat). |
| `add_automation_point` `{lane, point}` | Adds one point; a point already at that beat stays before it (a step). |
| `remove_automation_points` `{lane, from, to}` | Removes the points with `from <= beat <= to`. |
| `set_automation_enabled` `{lane, enabled}` | Turns a lane off or on without losing its points. |
| `remove_automation_lane` `{lane}` | Removes the lane. |

## Examples

A filter sweep over bars 1–9 on a device whose id is 12, written to a project file with
[`nervess run`](cli.md) (one undo step):

```sh
cat > sweep.json <<'JSON'
[{"type": "add_automation_lane",
  "target": {"type": "device_param", "device": 12, "param": "cutoff"},
  "points": [{"beat": 0, "value": 300}, {"beat": 32, "value": 8000, "curve": 0.5}]}]
JSON
nervess run song.nervess sweep.json
```

A four-bar fade-out on the master from beat 120, sent to a running studio
(`POST /api/commands` takes `{"commands": [...]}`, applied as one undo step):

```sh
curl -s -X POST http://127.0.0.1:7340/api/commands -H 'content-type: application/json' \
  -d '{"commands":[{"type":"add_automation_lane","target":{"type":"master_volume"},
        "points":[{"beat":120,"value":0},{"beat":136,"value":-60}]}]}'
```

(Add `-H "authorization: Bearer <token>"` if the studio runs with an auth token.)

Or ask an agent: *"fade the master out over the last four bars"* or *"open the bass filter over
the build-up"*. Agents have tools of their own for it, naming tracks, devices and parameters by
name: `list_automation`, `set_automation`, `add_automation_points`, `clear_automation`,
`enable_automation`, and `automate_lfo` (an LFO shape drawn over a span, its cycle in beats or note values) and
`automate_ramp` (a fade or sweep with a curve) (see the [MCP reference](mcp/README.md)). Their lanes play and undo like
yours. Ids of tracks and devices are in `get_project` (MCP) or `GET /api/project`.
