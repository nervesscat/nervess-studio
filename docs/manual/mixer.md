# Mixer

One channel strip per track, in track order, with the **Master** strip pinned on the right.
F9 (or Alt+2) shows it in the editor area; Ctrl+Alt+3 gives it half the window.

## Header

| Control | What it does |
| --- | --- |
| **+ Instrument** / **+ Audio** | Add an instrument track / audio track (named *Track n* / *Audio n*) and select it. |
| **Narrow** | Narrow strips, to fit more tracks. |
| **Reset peaks** | Clear every strip's peak readout. |

## A strip, top to bottom

| Part | Use |
| --- | --- |
| Colour | Click to pick the track colour. |
| Name | Double-click to rename. Drag the name onto another strip to reorder tracks (left or right half of the target). |
| Instrument slot | The track's instrument; click to open it in the [device rack](device-rack.md). |
| Inserts | The effect chain, in order. Click an insert to open it in the rack; click its dot to bypass / enable it; drag it up or down to reorder; right-click to remove. |
| Insert **A**/**B** | Hover an insert to see its A/B switch (the rack's compare, shared): click to flip the device between two settings; a slot already holding a B shows it all the time. |
| Add an effect (menu) | Appends an effect to this chain. |
| Pan | Double-click centres. Not on the master. |
| **M** / **S** / **●** | Mute, solo, record arm (not on the master). Ctrl-click (or Alt-click) **M** mutes every other track and unmutes this one; Ctrl-click **S** solos only this track, or clears all solos if it already was the only one. |
| **IN** | On an armed audio track: input monitoring, hear the selected audio input through it (the studio's one monitoring switch; disabled until an audio input is chosen in the Input tab). |
| Peak readout | Highest peak since reset, in dB; click to reset. |
| Fader + meter | Volume on a console curve, down to −inf. Double-click: 0 dB; double-click the readout to type (`-6`, `-inf`); Shift-drag for fine moves. |

Strips of tracks that cannot be heard (muted, or silenced by another track's solo) are dimmed.
Every change is a command: undoable and in the action log. Turning a solo on is also logged
as a `solo_listen` event.

The meters and peak readouts read the studio's live meter stream. The studio does not play
audio live yet ([Transport](transport.md#playback)), so they stay at silence for now; use the
[WAV bounce](files.md#bounce-to-wav) results (peak and RMS per file) to check levels.

## Keys (mixer focused)

| Key | Action |
| --- | --- |
| ← / → | Select the previous / next track |
| M | Mute / unmute the selected track |
| S | Solo / unsolo the selected track |

## Words

The ≈ button next to a strip's + (add insert) opens a word box: type "warmer", "more space",
"drier" or "a bit brighter and wider" and press Enter to change every enabled device on that
track (or the master) as one undo step. The button's tooltip then says what moved. See
[Sound macros](macros.md).
