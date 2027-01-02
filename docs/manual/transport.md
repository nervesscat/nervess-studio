# Transport bar

The bar across the top, left to right.

| Control | What it does |
| --- | --- |
| **File** menu | New, Open…, Recent (last 8), Save, Save as…, Import MIDI, audio or DAWproject…, Export MIDI, Export audio…, Keyboard shortcuts. See [Files](files.md). |
| **View** menu | Every panel toggle and [layout preset](window.md#layout-presets), with keys. |
| Project name | Hover: the file path (or "Not saved yet"). Double-click to rename (Enter / Esc). `●` = unsaved changes. |
| ↶ ↷ | Undo (Ctrl+Z) / Redo (Ctrl+Shift+Z or Ctrl+Y). Greyed out when there is nothing to undo or redo. |
| ⏮ | Go to start (Home). End jumps to the song end: the end of the last clip, or the loop end if later. The playlist scrolls to the playhead when it is sent out of view. |
| ▶ / ❚❚ | Play / stop (Space). |
| ■ | Stop; pressed again while stopped, back to the start. |
| ● | Record (Shift+R, or Ctrl+R): records the armed tracks after the count-in; press again to stop. Mode, quantise and punch sit beside it ([Recording](recording.md)). |
| ⟲ | Loop on / off (Ctrl+L). Off removes the loop region; on restores the last one, else the first 4 bars. Hover shows the region in beats. Draw or edit the region on the [playlist ruler](playlist.md#ruler-seek-loop-region-markers). |
| Position | `bar:beat:tick` (96 ticks per beat) over clock time `m:ss.cs`. Click to type a position (`5`, `5:3`, `5.3.48`), Enter seeks, Esc cancels. |
| Tempo (BPM) | 20–999, 0.1 steps. Drag up/down, mouse wheel, or click it and type (`128`, `128.5`, `128 bpm`). Ctrl+↑/↓ ±1, Ctrl+Shift+↑/↓ ±0.1. In a song with [tempo changes](playlist.md) it shows and sets the tempo at the playhead; so does the time signature. |
| **TAP** | Tap tempo (also T, from anywhere unless the focused panel uses T). Shows the tapped tempo; it is set 0.6 s after you stop tapping (one undo step). A gap over 2 s starts a new count. |
| Time signature | Numerator 1–32 (drag or type) / denominator 1, 2, 4, 8, 16, 32. |
| **SNAP** | The snap grid shared by the playlist and its gestures: Auto (follows zoom), None, Bar, Beat, 1/2, 1/3, 1/4, 1/6, 1/8, 1/16 beat. Hold Alt while dragging to bypass it. |
| ♩ | Metronome on / off (Ctrl+M). Count-in and pre-roll bars are set in its menu. |
| **MASTER** knob + meter | Master volume, −60 to +6 dB (double-click: 0 dB). The meter shows master level. |
| ? | Keyboard map (F1). |

Tempo, time signature, loop region, master volume and the project name are edits: undoable,
and in the action log. Play, stop, seek and loop toggles are logged as events.

## Playback

Play, stop and seek drive the studio's **realtime engine**: the project plays through your
default audio output, the playhead follows the tempo map and wraps inside the loop region, and
every connected UI follows it, with live per-track and master meters. Edits are heard as you
make them.

With no audio device (a headless machine, CI), or when started with `--no-audio` or
`NERVESS_STUDIO_NO_AUDIO=1`, the same engine runs on a silent clock at real-time pace: the
playhead, loop and meters behave as on a device, and nothing reaches a sound card. To hear the
project there, [export it](files.md#export-audio). `GET /api/audio` reports the output
device, sample rate, whether the silent clock is in use, the CPU load and xruns.

## Knobs, faders and number fields

The same gestures everywhere (transport, mixer, rack, track headers):

| Gesture | Knob / fader / slider | Number field |
| --- | --- | --- |
| Drag up / down | change (Shift: fine) | change (Shift: fine) |
| Mouse wheel | step (Shift: fine) | one step (Shift: ×10) |
| Arrow keys (focused) | step (Shift: fine) | ↑/↓ one step (Shift: ×10) |
| Double-click | back to default | type a value (Enter or a click elsewhere commits, Esc cancels) |
| Ctrl-click or Enter | type a value, as in a number field | Enter, or just the number: type a value |
| Double-click the readout (fader, slider) | type a value | — |

A typed number takes the unit you see: `250` on a decay that reads `300 ms` is 250 ms. Write another
unit to use it (`2 s`, `2.4k`).

One gesture is one command (one undo step), sent when you let go or when the wheel/keys settle.
