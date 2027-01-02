# The window

```
┌──────────────────────────── Transport bar ────────────────────────────┐
├─────────┬──────────────────────────────────────────────┬─────────────┤
│ Browser │ Playlist                                     │ Action log  │
│  (F8)   │  (F5)                                        │  (F10)      │
│         ├──────────────────────────────────────────────┤             │
│         │ Editor area: Piano roll F7 | Mixer F9 |      │             │
│         │              Device rack F6                  │             │
├─────────┴──────────────────────────────────────────────┴─────────────┤
│ Status bar                                                            │
└───────────────────────────────────────────────────────────────────────┘
```

| Area | Page |
| --- | --- |
| Transport bar (top) | [transport.md](transport.md) |
| Browser (left pane) | [browser.md](browser.md) |
| Playlist (centre) | [playlist.md](playlist.md) |
| Editor area (under the playlist): Piano roll, Mixer, Device rack, Presets | [piano-roll.md](piano-roll.md), [mixer.md](mixer.md), [device-rack.md](device-rack.md), [presets.md](presets.md) |
| Right pane: Agent inbox, Agent panel (Alt+5), Action log | [agent-panel.md](agent-panel.md), [action-log.md](action-log.md) |

The window title shows the project name, with `●` in front while there are unsaved changes.
Errors appear as a toast at the bottom for five seconds (click to dismiss).

## Panes and splitters

- **Side panes** (browser, action log): the `‹` / `›` button hides a pane; a hidden pane is a
  thin rail with its name, click it to show it again. F8 / Ctrl+B toggles the browser,
  F10 / Ctrl+Shift+L the action log.
- **Editor area**: tabs **Piano roll**, **Mixer**, **Device rack**. Clicking the tab already
  shown, or `▾`, hides the area; `▴` or any tab shows it. F7, F9, F6 do the same as the tabs
  (pressing the key of the tab already shown hides the area), and move keyboard focus into it.
  Every editor stays loaded while hidden, so it keeps its scroll, zoom and selection.
- **Splitters**: drag the thin handle between panes to resize; double-click it to hide the pane.
  Limits: browser 160–480 px, action log 180–560 px, editor area 120–900 px; the centre always
  keeps at least 360 × 140 px.

Pane visibility, sizes, the editor tab and the snap setting are remembered per browser
(`localStorage`). The playlist also remembers its zoom and lane height. After a reload the selected
track, the open clip and the place in the playlist are as you left them in that tab.

## Focus

Panel shortcuts (Delete, arrows, M, S…) act on the panel that has keyboard focus. Click in a
panel, or use its key: F5 playlist, F7 piano roll, F9 mixer, F6 rack. A panel's key wins over a
global key while it has focus (Ctrl+L in the playlist loops the selected clips instead of
toggling the loop). Text fields keep their keys: typing a space in a name field does not start
playback. See [Keyboard shortcuts](shortcuts.md).

## Layout presets

| Key | Preset | Effect |
| --- | --- | --- |
| Ctrl+Alt+1 | Arrange | Editor area hidden, browser shown: the playlist gets the window. |
| Ctrl+Alt+2 | Edit | Editor area shown, at least 55 % of the window height, on the piano roll (or the rack if that tab was shown). |
| Ctrl+Alt+3 | Mix | Editor area on the mixer, at least half the window height. |
| Ctrl+Shift+F | Focus | Hides both side panes; when both are hidden, shows them again. |
| Ctrl+Alt+0 | Reset | Default panes, sizes and tab. |

The same entries are in the transport bar's **View** menu, with every panel toggle.

## Status bar

Left to right: connection dot and **Connected** / **Offline: reconnecting…** (in red while a song is open: changes are not kept until the studio is back); track and clip
counts; the selected track's name; how many clips are selected. On the right, **F1 shortcuts**
opens the keyboard map and **Ctrl+K palette** the command palette.

While an export runs with its dialog hidden, the bar shows how far it is; click it to open the dialog
again. A message says when the export is done.

## Command palette

Ctrl+K or Ctrl+Shift+P (also from the status bar). Type to fuzzy-search; ↑/↓ move, Enter runs,
Esc closes. Before you type, it shows what you used last, then the usual actions. It lists:

- every registered shortcut action (with its key), from every panel currently loaded;
- what only the menus have: **Export MIDI**, **Save as template…**, **Previous versions…**, **Audio settings…**, and
  the selected track's own, such as **Track Bass: Freeze**;
- **Add instrument: …** / **Add effect: …** for every device (an instrument goes on the selected
  instrument track if it has none, else on a new track; an effect on the selected track, else on
  the master);
- **Go to track: …** (selects it and focuses the playlist);
- **Go to marker: …** (moves the playhead there);
- **Snap: …** for every snap setting.

## Keyboard map

F1 or `?` (also the `?` button at the right of the transport bar, and File → Keyboard
shortcuts). It is generated from the live shortcut registry, so it is always complete:

- grouped as Transport, Edit, File, View, Layout, then each panel;
- type to filter by words (`loop`) or by key (`ctrl+z`, `f7`, a single character);
- **Focus** shows which panel had focus when you opened it; its bindings are highlighted and the
  global keys it takes over are struck through;
- Esc clears the filter, then closes; F1 closes.
