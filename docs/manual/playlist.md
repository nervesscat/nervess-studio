# Playlist

The arrangement in the centre of the window: track headers on the left, a ruler on top, clips
on lanes, and the playhead. F5 focuses it.

## Toolbar

| Control | What it does |
| --- | --- |
| **Snap** | The snap grid (same setting as the transport bar's SNAP). *Auto* picks the finest grid from 1/16 beat to 16 bars that is at least 12 px wide at the current zoom. Hold Alt while dragging to bypass snap. |
| − / + / ⤢ | Zoom out (`-`), zoom in (`=` or `+`), zoom to fit (Ctrl+0). |
| **Follow** | Scroll with the playhead while playing (F). |
| **Split** | Split the selected clips at the playhead (Ctrl+E). |
| Position readout | Position under the pointer. |

## Tracks

The corner above the track list has **+ Track** (instrument track), **+ Audio** (audio track)
and **✕** (remove the selected track and its clips, after a confirmation).

Each track header:

| Part | Use |
| --- | --- |
| Colour swatch | Click to pick a colour. |
| Number and name | Double-click the name to rename (Enter / Esc). |
| Instrument name | Click to open the instrument in the [device rack](device-rack.md). Shows *No instrument* or *Audio*. |
| **M** / **S** / **●** | Mute, solo, record arm. Tracks silenced by another track's solo are dimmed. Arm is stored on the track; nothing records yet ([Recording](recording.md)). |
| Volume knob | −60 to +6 dB. |
| Pan knob | Double-click centres. Hidden on short lanes. |
| Meter | Track level (stays at zero until live playback exists). |

- Click a header to select its track; drag it up or down to reorder tracks.
- ↑ / ↓ select the previous / next track; **M** / **S** toggle mute / solo of the selected track.
- Tracks are lanes: Alt + wheel changes the lane height.
- Right-click a header for its menu. **Save as track preset…** keeps the whole track to add again
  in any project: its instrument and effects with their settings, fader, pan and sends (to
  returns, by name). **Save as track template (with clips)…** keeps its clips too. **Add track
  from preset** adds one below this track, in one undo step (sends find the returns of the same
  names). Agents use `save_track_preset` and `add_track_from_preset`.

## Clips

| Gesture | Effect |
| --- | --- |
| Double-click an empty lane | New one-bar MIDI clip at that bar (instrument tracks only). |
| Click | Select (narrows to that clip). Shift- or Ctrl-click adds; on a selected clip, removes it from the selection. |
| Drag on empty space | Marquee select (Shift/Ctrl: add to the selection). |
| Drag a clip | Move the selection in time and across tracks, on the snap grid (Alt: free). |
| Ctrl-drag | Copy the selection. |
| Drag the right edge | Resize the selected clips. |
| Double-click a clip | Open it in the [piano roll](piano-roll.md) (Enter does the same). |
| Right-click a clip | Delete it (or the whole selection if it is selected). |

Keys while the playlist has focus:

| Key | Action |
| --- | --- |
| Delete / Backspace | Delete the selected clips. |
| Ctrl+A | Select all clips. |
| Ctrl+C / Ctrl+V | Copy clips / paste them at the playhead (on the grid). |
| Ctrl+D | Duplicate the selection right after itself (rounded up to whole bars). |
| ← / → | Nudge the selected clips by one grid step (a quarter beat when snap is off). |
| Ctrl+E | Split the selected clips at the playhead. The left part keeps the notes that start before the cut (shortened to it), the right part the rest. Audio clips only change length. |
| F2 | Rename the selected clip. |
| Ctrl+L | Loop the selected clips (with no selection: loop on / off). |

Splitting, and Ctrl-dragging a copy onto another track, are made of two command batches, so
they take two undo steps.

## Ruler: seek, loop region, markers

The ruler has three strips:

| Strip | Gesture | Effect |
| --- | --- | --- |
| Top (loop) | Drag | Draw a loop region. |
| | Drag inside the region / its edges | Move it / resize it. |
| | Double-click | Loop off. |
| Middle | Click | Move the playhead (snapped). |
| Bottom (markers) | Double-click empty space / a marker | Add a marker (asks for a name) / rename it. |
| | Click a marker | Jump to it. |
| | Drag a marker | Move it. |
| | Ctrl-click | Loop the section: from the marker before the click to the next one (or the song end). |
| | Shift-click a marker | Cycle its colour. |
| | Right-click a marker | Delete it. |

Marker keys (playlist focused): Alt+T adds a marker at the playhead, `[` / `]` jump to the
previous / next marker, Alt+L loops the section under the playhead. The
[command palette](window.md#command-palette) lists **Go to marker: …** entries.

## Scrolling and zoom

| Input | Effect |
| --- | --- |
| Wheel | Scroll vertically (and horizontally with a trackpad). |
| Shift + wheel | Scroll horizontally. |
| Ctrl + wheel | Zoom at the pointer. |
| Alt + wheel | Lane height. |
| Scrollbar under the lanes | Drag to scroll. |

## Drag and drop

- **From the [browser](browser.md)**: drop an instrument on a track to set its instrument, or
  below the tracks for a new track; drop an effect on a track to append it to its chain, or below
  the tracks to put it on the master. A preset row adds the device with that preset.
- **From your desktop**: drop `.mid` files (imported as new tracks at the bar under the pointer)
  or `.wav` files (placed as audio clips on the snap grid: on the audio track under the pointer,
  otherwise each on a new audio track). See [Files](files.md#audio-import).
