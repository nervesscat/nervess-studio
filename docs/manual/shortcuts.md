# Keyboard shortcuts

Every binding in the studio. The live, searchable version is the keyboard map: **F1** or `?`
([The window](window.md#keyboard-map)).

How keys resolve:

- **Ctrl** means Cmd on macOS (the UI shows ⌘ and ⌥ there). Letter and digit keys are matched
  by position, so Alt+1 works on any layout.
- **Global** keys work everywhere. **Panel** keys work while that panel has focus (click it, or
  F5 playlist, F7 piano roll, F9 mixer, F6 rack), and win over a global key with the same combo.
- In text fields only the keys marked *in fields* fire; everything else types.
- Keys marked *repeat* keep firing while held.

## Global

### Transport

| Keys | Action |
| --- | --- |
| Space | Play / stop |
| Home | Go to start |
| End | Go to the song end |
| Ctrl+← / Ctrl+→ | Playhead back / forward one bar (*repeat*) |
| Ctrl+L | Loop on / off |
| Shift+R / Ctrl+R | Record, and stop recording ([Recording](recording.md)) |
| Ctrl+M | Metronome on / off (UI only) |
| Ctrl+↑ / Ctrl+↓ | Tempo +1 / −1 BPM (*repeat*) |
| Ctrl+Shift+↑ / Ctrl+Shift+↓ | Tempo +0.1 / −0.1 BPM (*repeat*) |
| T | Tap tempo |

### Edit

| Keys | Action |
| --- | --- |
| Ctrl+Z | Undo (*repeat*) |
| Ctrl+Shift+Z, Ctrl+Y | Redo (*repeat*) |
| Esc | Close the open dialog or keyboard map, else clear the clip selection |

### File

| Keys | Action |
| --- | --- |
| Ctrl+N, Ctrl+Alt+N | New project (browsers usually keep Ctrl+N for a new window; Ctrl+Alt+N always reaches the studio) |
| Ctrl+O | Open project… (*in fields*) |
| Ctrl+S | Save project (*in fields*) |
| Ctrl+Shift+S | Save as… (*in fields*) |
| Ctrl+I | Import MIDI, audio or DAWproject… |
| Ctrl+Shift+E | Export… |

### View

| Keys | Action |
| --- | --- |
| F5 | Focus the playlist |
| F6, Alt+3 | Device rack (again: hide the editor area) |
| F7, Alt+1 | Piano roll (again: hide the editor area) |
| F8, Ctrl+B | Browser on / off |
| F9, Alt+2 | Mixer (again: hide the editor area) |
| F10, Ctrl+Shift+L | Action log on / off |
| Ctrl+F | Search devices and presets (opens the browser) (*in fields*) |
| Ctrl+K, Ctrl+Shift+P | Command palette (*in fields*) |
| F1, ? | Keyboard map |

### Layout

| Keys | Action |
| --- | --- |
| Ctrl+Alt+1 | Layout: arrange |
| Ctrl+Alt+2 | Layout: edit |
| Ctrl+Alt+3 | Layout: mix |
| Ctrl+Shift+F | Hide / show side panes |
| Ctrl+Alt+0 | Reset layout |

## Playlist (focused)

| Keys | Action |
| --- | --- |
| Delete, Backspace | Delete clips |
| Ctrl+D | Duplicate clips after themselves |
| Ctrl+C | Copy clips |
| Ctrl+V | Paste clips at the playhead |
| Ctrl+A | Select all clips |
| ← / → | Nudge clips left / right (*repeat*) |
| Enter | Open clip in piano roll |
| =, + | Zoom in (*repeat*) |
| - | Zoom out (*repeat*) |
| Ctrl+0 | Zoom to fit |
| F | Follow playhead on / off |
| Ctrl+L | Loop the selected clips (else loop on / off) |
| Ctrl+E | Split selected clips at the playhead |
| F2 | Rename clip |
| ↑ / ↓ | Previous / next track (*repeat*) |
| M | Mute selected track |
| S | Solo selected track |
| Alt+T | Add a marker at the playhead |
| [ / ] | Previous / next marker (*repeat*) |
| Alt+L | Loop the section at the playhead |

## Piano roll (focused)

| Keys | Action |
| --- | --- |
| B | Draw tool |
| V | Select tool |
| Delete, Backspace | Delete notes |
| Ctrl+A | Select all notes |
| Ctrl+C | Copy notes |
| Ctrl+X | Cut notes |
| Ctrl+V | Paste at the cursor |
| Ctrl+D | Duplicate after the selection |
| Q | Quantise starts |
| Shift+Q | Quantise starts and ends |
| ↑ / ↓ | Transpose up / down (*repeat*) |
| Shift+↑ / Shift+↓ | Octave up / down (*repeat*) |
| ← / → | Nudge earlier / later (*repeat*) |
| Esc | Deselect notes |

## Mixer (focused)

| Keys | Action |
| --- | --- |
| M | Mute the selected track |
| S | Solo the selected track |
| ← / → | Previous / next track (*repeat*) |

## Keys outside the registry

These are handled by the widget itself, so they are not in the keyboard map.

| Where | Keys | Action |
| --- | --- | --- |
| Device rack (focused) | Delete, Backspace | Remove the selected device |
| Browser list | ↑ / ↓, ← / →, Enter, Shift+Enter | Move, close/open or go to parent, add, add replacing the instrument ([Browser](browser.md#keys-list-focused)) |
| Browser search | ↓ / Enter / Esc | Into the list / add the first match / clear |
| Command palette | ↑ / ↓, Enter, Esc | Move, run, close |
| Keyboard map | Esc, F1 | Clear the filter, then close / close |
| Knobs, faders | ↑ / ↓ / ← / → (Shift: fine), Enter (knob: type a value) | See [Transport](transport.md#knobs-faders-and-number-fields) |
| Number fields | ↑ / ↓ (Shift: ×10), Enter (type) | |
| Name fields, dialogs | Enter / Esc | Confirm / cancel |
| Action log filter | Esc | Clear |

Mouse modifiers (Alt bypasses snap, Ctrl-drag copies, wheel modifiers…) are listed on each
panel's page: [Playlist](playlist.md), [Piano roll](piano-roll.md), [Mixer](mixer.md).
