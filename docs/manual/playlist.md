# Playlist

The arrangement in the centre of the window: track headers on the left, a ruler on top, clips
on lanes, and the playhead. F5 focuses it.

## Toolbar

| Control | What it does |
| --- | --- |
| **Snap** | The snap grid (same setting as the transport bar's SNAP). *Auto* picks the finest grid from 1/16 beat to 16 bars that is at least 12 px wide at the current zoom. Hold Alt while dragging to bypass snap. |
| − / + / ⤢ | Zoom out (`-`), zoom in (`=` or `+`), zoom to fit (Ctrl+0). |
| **Follow** | Scroll with the playhead while playing (F). |
| **Ripple** | Ripple editing on / off (Alt+R, remembered per browser): see [Ripple editing](#ripple-editing). |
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
| **M** / **S** / **●** | Mute, solo, record arm, as in the [mixer](mixer.md): Ctrl-click S solos only this track, Shift-click makes it solo safe (dashed). Tracks that cannot be heard (another track's solo, a muted group or VCA) are dimmed, and so are their clips. Arm is stored on the track and the track records when you press record ([Recording](recording.md)). |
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
| Double-click an empty lane | New one-bar MIDI clip at that bar (instrument tracks; any other track says what goes there). |
| Click | Select (narrows to that clip). Shift- or Ctrl-click adds; on a selected clip, removes it from the selection. |
| Drag on empty space | Marquee select (Shift/Ctrl: add to the selection). |
| Drag a clip | Move the selection in time and across tracks, on the snap grid (Alt: free). Held at the edge, the song scrolls on under it; so for a resize, a loop, a marker and a selection box. |
| Ctrl-drag | Copy the selection. |
| Drag the right edge | Resize the selected clips. |
| Double-click a clip | Open it in the [piano roll](piano-roll.md), which then takes the keys (Enter does the same). |
| Right-click a clip | Delete it (or the whole selection if it is selected). |
| Right-click an empty place | A menu of what can go there: a new clip, what you copied, a marker; or play from there. Below the last track it adds one. |

Keys while the playlist has focus:

| Key | Action |
| --- | --- |
| Delete / Backspace | Delete the selected clips. |
| Ctrl+A | Select all clips. |
| Ctrl+C / Ctrl+V | Copy clips / paste them at the playhead (on the grid). In another song they go to the tracks of the same name, or to new ones. |
| Ctrl+D | Duplicate the selection right after itself (rounded up to whole bars). |
| ← / → | Nudge the selected clips by one grid step (a quarter beat when snap is off). |
| Ctrl+E | Split the selected clips at the playhead. The left part keeps the notes that start before the cut (shortened to it), the right part the rest. Audio clips only change length. |
| Ctrl+J | Join the selected clips into one, on each track that has two or more of them. Audio clips join when they are pieces of one recording. |
| F2 | Rename the selected clips (several get the same name); with none selected, the selected track. |
| Ctrl+L | Loop the selected clips (with no selection: loop on / off). |

### Linked clips

Linked clips are copies of one pattern: they share their notes (or an audio clip's settings),
so an edit to any of them (notes, transpose, quantize, gain, fades) is an edit to all, while
each keeps its own place, length and name. A linked clip's title starts with **∞**. From the
clip menu (Shift+right-click):

| Item | Effect |
| --- | --- |
| Duplicate linked / Duplicate linked N times… | Copies after the clip, linked to it (one undo step). A plain duplicate of a linked clip is linked too. |
| Link N clips | Links the selected clips (all MIDI or all audio): they take the clicked clip's content. |
| Make unique | The clip leaves its pattern and keeps what it has. |

Cutting a linked clip (a split, trimming its start, a time edit across it) makes the parts
unique; a whole clip moved or repeated by a time edit stays linked, so duplicating a section
repeats its patterns.

### Ripple editing

With **Ripple** on, deleting or cutting clips closes the gap they leave on their own track (time
no other clip there still covers), and lengthening or shortening a clip pushes or pulls what
follows it on that track. Other tracks, markers and tempo stay put, and each edit is one undo
step. To take a stretch out of every track at once, use **Remove time** (Ctrl+Delete) instead.

## Ruler: seek, loop region, markers

The ruler has three strips:

| Strip | Gesture | Effect |
| --- | --- | --- |
| Top (loop) | Drag | Draw a loop region. |
| | Drag inside the region / its edges | Move it / resize it. |
| | Double-click | Loop off. |
| Middle | Click / drag | Move the playhead (snapped; Alt: freely). |
| Bottom (markers) | Double-click empty space / a marker | Add a marker (asks for a name) / rename it. |
| | Click a marker | Jump to it. |
| | Drag a marker | Move it. |
| | Ctrl-click | Loop the section: from the marker before the click to the next one (or the song end). |
| | Shift-click a marker | Cycle its colour. |
| | Right-click a marker | Delete it. |

Marker keys (playlist focused): Alt+T adds a marker at the playhead, `[` / `]` jump to the
previous / next marker, Alt+L loops the section under the playhead. The
[command palette](window.md#command-palette) lists **Go to marker: …** entries.

## Arranger lane: sections

Under the ruler, each section (a marker to the next; the last runs to the end of the last clip)
is a block in its marker's colour.

| Gesture | Effect |
| --- | --- |
| Drag a block | Move the section to where another section starts, or to the song's end (a line shows where it lands). Its clips and markers go with it; the gap closes and the song opens up where it lands. |
| Click | Move the playhead to the section's start. |
| Double-click | Rename the section. |
| Right-click | Duplicate it (the rest of the song moves on), rename, next colour, loop it, delete it **and its time**, or remove just its marker. |

Each of these is one undo step. A last section with nothing after its marker shows faded and
cannot be moved, duplicated or deleted.

## Tempo lane: tempo and meter changes

Under the arranger lane, flags show the tempo and time signature at the start (`120 · 4/4`) and
every change: tempo changes as `♩140`, meter changes as `7/8`. Bar lines, ruler numbers, the
pointer position and the transport's position follow the meter changes.

| Gesture | Effect |
| --- | --- |
| Double-click empty space | Add a change on the nearest bar line: type a tempo (`140`, `92.5`) or a time signature (`7/8`). |
| Double-click a flag | Edit it; on the start flag, the starting tempo or meter. Typing a meter on a tempo flag (or a tempo on a meter flag) changes what it is. |
| Drag a change | Move it: tempo on beats, meter on bar lines; Alt moves it freely. |
| Right-click a change | Remove it. |

## Scrolling and zoom

| Input | Effect |
| --- | --- |
| Wheel | Scroll vertically (and horizontally with a trackpad). |
| Shift + wheel | Scroll horizontally. |
| Middle-drag | Pan. |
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
- While a sample or a file is held over the playlist, a line shows the position and the track it
  would land on.
