# Browser

The left pane (F8 or Ctrl+B toggles it): every built-in instrument and effect, by category,
with their presets. Ctrl+F opens it and puts the cursor in the search field.

The list is a tree: **Instruments** and **Effects** sections, then categories, then devices
(with a preset count), then presets. Sections and categories start open, devices closed. Click
a section, category or a device's caret to fold it.

The info box at the bottom describes the device under the cursor (name, kind, category,
parameter and preset counts, description), or says where a new device would go.

## Search

Type in **Search devices and presets**: every word must match the device's name, kind,
category or description, or a preset's name or tags. Matching branches open, and matching
presets are listed under their device. ↓ moves into the list; Enter adds the best match (marked ↵);
Esc clears the search.

## Adding a device

| Action | Instrument | Effect |
| --- | --- | --- |
| Double-click or Enter | On the selected instrument track if it has no instrument, else on a new track named after the preset, or the device. | At the end of the selected track's chain, else on the master. |
| Shift+Enter | Replaces the selected instrument track's instrument. | Same as Enter. |
| Drag onto the [playlist](playlist.md#drag-and-drop) | Onto a track: sets its instrument. Below the tracks: new track. | Onto a track: its chain. Below the tracks: the master. |

Doing this on a **preset** row adds the device with that preset. If the selected device is of
the same kind, a preset row applies to it in place instead (double-click or Enter; such rows are marked).

Instruments only go on instrument tracks; dropping one on an audio track is refused.

## Keys (list focused)

| Key | Action |
| --- | --- |
| ↑ / ↓ | Move the cursor |
| → | Open the row, or move down |
| ← | Close the row, or go to its parent |
| Enter | Add (or apply a preset; open/close a section) |
| Shift+Enter | Add, replacing the selected track's instrument |

Moving the cursor over devices and presets is logged as `device_browse` / `preset_browse`
taste events (at most once per 0.8 s per row).

Samples are not listed in the browser yet; import WAV files from the File menu or by dropping
them on the playlist ([Files](files.md#audio-import)).
