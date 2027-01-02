# Mixer

One channel strip per track, in track order, with the **Master** strip pinned on the right.
F9 (or Alt+2) shows it in the editor area; Ctrl+Alt+3 gives it half the window.

## Header

| Control | What it does |
| --- | --- |
| **+ Instrument** / **+ Audio** | Add an instrument track / audio track (named *Track n* / *Audio n*) and select it. |
| **+ VCA** | Add a VCA fader, with the selected track on it. |
| **Solo clear** | Lit while anything is soloed; clears every solo (solo-safe tracks stay safe). |
| **Store** / scene / **Recall** / **Update** / **Rename…** / **×** | Mixer scenes: *Store* keeps every level, pan, mute, solo, trim, width, polarity, send, VCA and the master level as a new scene; *Recall* sets the console back to the chosen scene in one undo step (its tooltip says how many strips change); *Update* overwrites it with the console as it is; *Rename…* names it; *×* removes it. |
| Pan law | How every pan knob shares a channel: *0 dB (comp.)* (the default: centre at unity, hard sides +3 dB), *−3 dB*, *−4.5 dB*, *−6 dB* (linear) or *Balance* (centre at unity on both sides, turning only turns the other side down). |
| **Trk** / **Grp** / **Ret** / **VCA** | Which strips the mixer shows: instrument and audio tracks, groups, returns, VCA faders (remembered; outlined while something is hidden). Sends still reach hidden returns. |
| **Narrow** | Narrow strips, to fit more tracks (the width knob hides). |
| **Reset peaks** | Clear every strip's peak readout. |

## A strip, top to bottom

In a short editor area the fader, its buttons and the pan come first, right under the name; scroll
down for the rest, or make the area taller to have it all in this order.

| Part | Use |
| --- | --- |
| Colour | Click to pick the track colour. |
| Name | Double-click to rename. Drag the name onto another strip to reorder tracks (left or right half of the target). A letter badge shows its link group. Right-click the strip for the track's menu, the same as in the playlist. |
| Trim · **Ø** · Width | Input trim (−24..+24 dB, before the inserts), polarity flip, and stereo width after the inserts (0% mono, 100% as is, 200% wide). |
| Link · VCA | The fader link group (A–H): linked faders move by the same number of dB, and a plain click on mute or solo sets the whole group, each as one undo step. The VCA the track is on (shown once there is a VCA). |
| Instrument slot | The track's instrument; click to open it in the [device rack](device-rack.md). |
| Inserts | The effect chain, in order. Click an insert to open it in the rack; click its dot to bypass / enable it; drag it up or down to reorder; right-click for its menu (presets, save as preset, move, remove). |
| Insert **A**/**B** | Hover an insert to see its A/B switch (the rack's compare, shared): click to flip the device between two settings; a slot already holding a B shows it all the time. |
| Add an effect (menu) | Appends an effect to this chain. |
| Pan | Double-click centres. Not on the master. |
| **Mono** | Sum the strip to mono, after its width. On the master: listen to the whole mix in mono. |
| **M** / **S** / **●** | Mute, solo, record arm (not on the master; arm sets the track that records). Ctrl-click (or Alt-click) **M** mutes every other track and unmutes this one; Ctrl-click **S** solos only this track, or clears all solos if it already was the only one; Shift-click **S** makes the track solo safe (a dashed outline): other solos never silence it. Press **M**, **S** or **●** and drag over other tracks to set them all the same way, here and in the playlist (one undo step). |
| **IN** | On an armed audio track: input monitoring, hear the selected audio input through it (the studio's one monitoring switch; disabled until an audio input is chosen in the Input tab). |
| Peak readout | Highest peak since reset, in dB; click to reset. |
| Fader + meter | Volume on a console curve, down to −inf. Double-click: 0 dB; Ctrl-click, Enter or a double-click on the readout to type (`-6`, `-inf`); Shift-drag for fine moves. |

**VCA strips** sit after the returns: a VCA's fader adds its level to every track on it and
its **M** mutes them, without moving their own faders, so their balance stays. Its list shows
the tracks on it; *+* / *−* with the selected track's name puts it on or takes it off. Double-click
its name to rename, right-click for its menu (deleted, its tracks keep their faders). *Spill* shows only its tracks
(with the groups they sit in and the returns) until clicked again (*all*).

Strips of tracks that cannot be heard (muted, or silenced by another track's solo) are dimmed.
Every change is a command: undoable and in the action log. Turning a solo on is also logged
as a `solo_listen` event.

The meters and peak readouts follow what plays ([Transport](transport.md#playback)). For the level of
a finished file, use the [export](files.md#export-audio)'s loudness report.

## Keys (mixer focused)

| Key | Action |
| --- | --- |
| ← / → | Select the previous / next track |
| M | Mute / unmute the selected track |
| S | Solo / unsolo the selected track |
| Shift+1 … Shift+9 | Recall mixer scene 1–9 (in the order they were stored) |
| Shift+0 | Store the console as a new scene |

## Words

The ≈ button next to a strip's + (add insert) opens a word box: type "warmer", "more space",
"drier" or "a bit brighter and wider" and press Enter to change every enabled device on that
track (or the master) as one undo step. The button's tooltip then says what moved. See
[Sound macros](macros.md).
