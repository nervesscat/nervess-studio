# Keyboard shortcuts

<!-- Generated from the keymap (ui/src/shortcuts/keymap.ts); do not edit. Regenerate with
     `UPDATE_DOCS=1 pnpm vitest run src/shortcuts/keymapDoc.test.ts` in ui/. -->

Every binding in the studio. The live, searchable version is the keyboard map: **F1** or `?`
([The window](window.md#keyboard-map)).

How keys resolve:

- **Ctrl** means Cmd on macOS (the UI shows ⌘ and ⌥ there). Letter and digit keys are matched
  by position, so Alt+1 works on any layout.
- **Global** keys work everywhere. **Panel** keys work while that panel has focus (click it, or
  F5 playlist, F7 piano roll, F9 mixer, F6 rack), and win over a global key with the same combo.
- In text fields only the studio-wide F keys and the keys marked *in fields* fire; everything else types.
- Keys marked *repeat* keep firing while held.

## Global

### Transport

| Keys | Action |
| --- | --- |
| Space | Play / stop |
| Home | Go to start |
| End | Go to the song end |
| Ctrl+← | Playhead back one bar (*repeat*) |
| Ctrl+→ | Playhead forward one bar (*repeat*) |
| Ctrl+L | Loop on / off |
| Shift+R, \*, Ctrl+R | Record / stop recording (see [Recording](recording.md)) |
| Shift+Alt+R | Capture MIDI (what was just played) |
| Ctrl+M | Metronome on / off |
| Ctrl+↑ | Tempo +1 BPM (*repeat*) |
| Ctrl+↓ | Tempo −1 BPM (*repeat*) |
| Ctrl+Shift+↑ | Tempo +0.1 BPM (*repeat*) |
| Ctrl+Shift+↓ | Tempo −0.1 BPM (*repeat*) |
| T | Tap tempo |

### Edit

| Keys | Action |
| --- | --- |
| Ctrl+Z | Undo (a drag under way first) (*repeat*) |
| Ctrl+Shift+Z, Ctrl+Y | Redo (*repeat*) |
| Esc | Close sheet / clear selection (a drag under way first, then the open dialog or keyboard map, then the clip selection) |
| Shift+F10, Menu | Open the menu of the focused item |
| Ctrl+Alt+Z | Undo history |
| Ctrl+Shift+A | Ask the agent… (a note to the agent's inbox) (*in fields*) |

### File

| Keys | Action |
| --- | --- |
| Ctrl+N, Ctrl+Alt+N | New project (browsers usually keep Ctrl+N for a new window; Ctrl+Alt+N always reaches the studio) |
| Ctrl+O | Open project… (*in fields*) |
| Ctrl+S | Save project (*in fields*) |
| Ctrl+Shift+S | Save as… (*in fields*) |
| Ctrl+I | Import MIDI, audio or DAWproject… (*in fields*) |
| Ctrl+Shift+E | Export… (*in fields*) |
| Ctrl+, | Preferences… (*in fields*) |

### View

| Keys | Action |
| --- | --- |
| F5 | Focus playlist |
| Ctrl+F6 | Focus the next panel (*in fields*) |
| Ctrl+Shift+F6 | Focus the previous panel (*in fields*) |
| Ctrl+Alt+T | Next colour theme |
| F6, Alt+3 | Device rack (again: hide the editor area) |
| F7, Alt+1 | Piano roll (again: hide the editor area) |
| Alt+4 | Presets (again: hide the editor area) |
| Alt+9 | Taste profile (again: hide the editor area) |
| Alt+0 | Routing (again: hide the editor area) |
| F8, Ctrl+B | Browser on / off |
| F9, Alt+2 | Mixer (again: hide the editor area) |
| Alt+M | Meters (again: hide the editor area) |
| F10, Ctrl+Shift+L | Action log on / off |
| Alt+5 | Agent panel (again: fold it) |
| Alt+6 | Input (MIDI, audio, mappings) (again: hide the editor area) |
| Alt+7 | Controllers (scripts, test, what the knobs control) (again: hide the editor area) |
| Alt+8 | MIDI monitor (again: hide the editor area) |
| Ctrl+F | Search devices and presets (opens the browser) (*in fields*) |
| Ctrl+K, Ctrl+Shift+P | Command palette (*in fields*) |
| F1, ? | Keyboard map |

### Layout

| Keys | Action |
| --- | --- |
| Ctrl+Alt+1 | Workspace: Arrange |
| Ctrl+Alt+2 | Workspace: Edit |
| Ctrl+Alt+3 | Workspace: Mix |
| Ctrl+Alt+4 | Workspace: Sound design |
| Ctrl+Shift+F | Hide / show side panes |
| Ctrl+Alt+0 | Reset layout |
| Ctrl+Shift+Enter | Maximise / restore the editor area |
| Ctrl+Alt+S | Swap the side panes (browser ⇄ log) |

### Help

| Keys | Action |
| --- | --- |
| Ctrl+Alt+A | Connect an agent… |

## Playlist (focused)

### Playlist

| Keys | Action |
| --- | --- |
| Delete, Backspace | Delete clips |
| Ctrl+D | Duplicate clips after themselves |
| Ctrl+C | Copy clips |
| Ctrl+X | Cut clips |
| Ctrl+V | Paste clips at the playhead (onto the selected track) |
| Ctrl+A | Select all clips |
| ← | Nudge clips left (*repeat*) |
| → | Nudge clips right (*repeat*) |
| Enter | Open clip in piano roll |
| =, + | Zoom in (*repeat*) |
| - | Zoom out (*repeat*) |
| Ctrl+0 | Zoom to fit |
| F | Follow playhead on / off |
| Alt+R | Ripple editing on / off |
| Shift+T | Take lanes of the selected clips: show / hide |
| Ctrl+L | Loop the selected clips (else loop on / off) |
| Insert, N | New clip at the playhead (on the selected track) |
| Ctrl+E | Split selected clips at the playhead |
| Ctrl+J | Join the selected clips of a track |
| F2 | Rename the selected clip or track |
| ↑ | Previous track (*repeat*) |
| ↓ | Next track (*repeat*) |
| M | Mute selected track |
| S | Solo selected track |

### Tracks

| Keys | Action |
| --- | --- |
| Ctrl+G | Group the selected track (or the selected clips' tracks) |
| Ctrl+Shift+G | Ungroup: dissolve a group, or take a track out of one |
| Alt+G | Fold / unfold the selected group |
| Ctrl+Alt+D | Duplicate the selected track (devices, clips and mixer) |
| A | Show / hide the selected track's automation |

### Markers

| Keys | Action |
| --- | --- |
| Alt+T | Add a marker at the playhead |
| [ | Previous marker (*repeat*) |
| ] | Next marker (*repeat*) |
| Alt+L | Loop the section at the playhead |

### Time

| Keys | Action |
| --- | --- |
| Ctrl+Insert | Insert time: a gap the loop's length at its start (else a bar at the playhead) |
| Ctrl+Delete | Remove time: the loop region (else the section at the playhead) |
| Ctrl+Shift+D | Duplicate time: repeat the loop region (else the section) after itself |

## Piano roll (focused)

### Piano roll

| Keys | Action |
| --- | --- |
| Delete, Backspace | Delete notes |
| Ctrl+A | Select all notes |
| Ctrl+I | Invert note selection |
| Ctrl+C | Copy notes |
| Ctrl+X | Cut notes |
| Ctrl+V | Paste at the cursor |
| Ctrl+D | Duplicate after the selection |
| Ctrl+L | Loop the selected notes (or the clip) |
| Q | Quantise starts |
| Shift+Q | Quantise starts and ends |
| Alt+Q | Quantise… |
| Alt+H | Humanise… |
| G | Glue touching notes of the same pitch |
| Ctrl+E | Chop notes into grid-length pieces |
| ↑ | Transpose up (a scale step when locked) (*repeat*) |
| ↓ | Transpose down (a scale step when locked) (*repeat*) |
| Shift+↑ | Octave up (*repeat*) |
| Shift+↓ | Octave down (*repeat*) |
| ← | Nudge earlier (*repeat*) |
| → | Nudge later (*repeat*) |
| Alt+← | Nudge earlier by a tick (*repeat*) |
| Alt+→ | Nudge later by a tick (*repeat*) |
| Shift+← | Shorten by a grid step (*repeat*) |
| Shift+→ | Lengthen by a grid step (*repeat*) |
| Alt+↑ | Velocity up 5% (*repeat*) |
| Alt+↓ | Velocity down 5% (*repeat*) |
| ] | Select the next note (*repeat*) |
| [ | Select the previous note (*repeat*) |
| F | Zoom to fit the selection (or the notes) |
| Esc | Cancel the gesture in progress, else deselect notes |
| Shift+M | Mute / unmute notes |
| B | Draw tool |
| P | Paint tool |
| V | Select tool |
| C | Slice tool |
| U | Glue tool |
| T | Mute tool |

### Audio clip editor

| Keys | Action |
| --- | --- |
| Delete, Backspace | Delete envelope point |
| Esc | Deselect envelope point |

## Mixer (focused)

| Keys | Action |
| --- | --- |
| M | Mute the selected track |
| S | Solo the selected track |
| F2 | Rename the selected track |
| ← | Previous track (*repeat*) |
| → | Next track (*repeat*) |
| Shift+0 | Store the console as a new scene |
| ↑ | Fader up 1 dB (*repeat*) |
| ↓ | Fader down 1 dB (*repeat*) |
| Shift+↑ | Fader up 0.1 dB (*repeat*) |
| Shift+↓ | Fader down 0.1 dB (*repeat*) |
| 0 | Fader to unity (0 dB) |
| A | Arm the selected track |
| Shift+S | Clear every solo |
| Shift+M | Clear every mute |

## Device rack (focused)

| Keys | Action |
| --- | --- |
| ← | Previous device (*repeat*) |
| → | Next device (*repeat*) |
| Alt+← | Move the effect earlier |
| Alt+→ | Move the effect later |
| B | Bypass / enable the device |
| [ | Previous preset (*repeat*) |
| ] | Next preset (*repeat*) |

## Keys outside the registry

These are handled by the widget itself, so they are not in the keyboard map.

| Where | Keys | Action |
| --- | --- | --- |
| Device rack (focused) | Delete, Backspace | Remove the selected device; on a step, a pad, a zone or a band of an EQ: clear that |
| Drum steps (focused) | Arrows, Space / Enter (Shift: accent), A, Delete / Backspace | Walk the steps, set or clear one, accent, clear |
| Menu bar | Alt+F / E / V / I / K / R / H, ← / → while open | Open File, Edit, View, Insert, Track, Transport or Help; move along the bar |
| Automation lane (focused) | Delete, Backspace; Ctrl+C / Ctrl+X / Ctrl+V; Esc | Remove, copy, cut the selected range, paste at it (else at the pointer); clear the range |
| Automation point (focused) | ↑ / ↓ (Shift: coarser), ← / →, Delete, Backspace | Change the value, move by a snap step, remove the point |
| Computer keyboard as piano (⌨ in the transport bar, on) | A W S E D F T G Y H U J K O L P ;, Z / X, C / V | Play notes from C to the E an octave up, octave down / up, velocity down / up (by position, so any layout; text fields and modified keys pass through) |
| Browser list | ↑ / ↓, ← / →, Enter, Shift+Enter | Move, close/open or go to parent, add, add replacing the instrument ([Browser](browser.md#keys-list-focused)) |
| Browser search | ↓ / Enter / Esc | Into the list / add the best match (marked ↵) / clear |
| Command palette | ↑ / ↓, Enter, Esc | Move, run, close |
| Keyboard map | Esc, F1 | Clear the filter, then close / close |
| Knobs, faders | ↑ / ↓ / ← / → (Shift: fine), Enter (knob: type a value) | See [Transport](transport.md#knobs-faders-and-number-fields) |
| Number fields | ↑ / ↓ (Shift: ×10), Enter or a number (type) | |
| Name fields, dialogs | Enter / Esc | Confirm / cancel |
| Action log filter | Esc | Clear |

Mouse modifiers (Alt bypasses snap, Ctrl-drag copies, wheel modifiers…) are listed on each
panel's page: [Playlist](playlist.md), [Piano roll](piano-roll.md), [Mixer](mixer.md).
