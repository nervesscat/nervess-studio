# Piano roll

Edits the notes of one MIDI clip: the selected clip. Open a clip by double-clicking it in the
[playlist](playlist.md) (or select it and press Enter); F7 shows the piano roll and focuses it.
Audio clips have no notes to edit.

Layout: a keyboard on the left, a ruler on top, the note grid, and a velocity lane at the bottom.
Notes are in beats from the clip's start; pitches 0–127 (C4 = 60).

## Toolbar

Top row:

| Control | What it does |
| --- | --- |
| Colour chip, clip name | The clip being edited (hover: track › clip). |
| ✎ / ⬚ | Draw tool (B) / select tool (V). |
| **Snap** | Bar, 1/2, 1/4, 1/8, 1/16 (default), 1/32, 1/4T, 1/8T, 1/16T, Off. Its own setting, separate from the playlist's. Hold Alt while dragging to bypass. |
| **Scale** | Root note and scale: Chromatic (none), Major, Minor, Dorian, Phrygian, Lydian, Mixolydian, Harmonic minor, Melodic minor, Major pentatonic, Minor pentatonic, Blues. Rows in the scale are highlighted; *Fold to scale* uses it. |
| **Length** | The clip's length (drag, or click it and type bars: `4`, or `1:2` for a bar and two beats). You can also drag the orange clip-end marker on the ruler. |
| **Quantise** | Snap note starts to the grid (Q); Shift+Q also snaps ends. Works on the selection, or every note when nothing is selected. |
| Note count | `selected / total notes`. |
| − / + | Zoom time (also Ctrl + wheel). |

Second row:

| Control | What it does |
| --- | --- |
| **Chord** | What the draw tool stamps: Note (single), Major, Minor, 7, maj7, m7, sus2, sus4, dim, aug, 5 (power), Octave, add9, m9, built up from the clicked pitch. |
| **Functions…** | Applies to the selection (or every note): Legato (each note runs to the next start), Reverse (mirror in time), Fold to scale, Humanise (small random timing and velocity changes), Velocity +10 % / −10 %, Octave up / down. |
| **Ghosts** | Show the track's other overlapping clips' notes dimmed behind (on by default). |
| **Chords** | Name the chords along the top of the grid (on by default; not there for drums). |
| **Follow** | Scroll with the playhead while it plays the clip. |
| Inspector: Pitch, Start, Len, Vel | Edit the selection. The fields show its first note; Pitch and Start move every selected note by the difference, Len and Vel set them all. |

The snap, scale, chord, quantise and view settings are kept in this browser. The tool stays when you
switch clips, and is the pencil again when the page reloads.

**Step** writes notes without playing in time: each key you play lands at the cursor, one step long,
and the cursor moves on; keys held together make a chord. Play a MIDI keyboard, or the computer keys
with **⌨** on in the transport bar. **Rest** skips a step, **Back** goes back one.

## Mouse

| Where | Gesture | Effect |
| --- | --- | --- |
| Grid, draw tool | Click empty space | Add a note (or chord) with the last length and velocity used; drag right to set the length. |
| Grid, select tool | Drag empty space | Marquee select (Shift: add). Also sets the paste cursor. |
| Grid, select tool | Double-click | Add a note / delete the note under the pointer. |
| Grid, either tool | Shift-drag empty space | Marquee select (with the draw tool too). |
| Note | Click / drag | Select / move the selection in time and pitch. |
| Note | Shift-click | Add to or remove from the selection. |
| Note | Ctrl-drag | Copy the selection. |
| Note's right end | Drag | Resize the selected notes. |
| Note | Right-click | Delete it (or the selection, if it is selected). |
| Ruler | Click / drag | Set the cursor (where Ctrl+V pastes). |
| Ruler, orange marker | Drag | Change the clip length. |
| Velocity lane | Drag a bar up / down | Change velocity (of the whole selection if the note is selected). |
| **Velocity ▾**, left of the lane | Pick a controller | Open a lane for pitch bend, mod wheel or any CC, to draw its curve. In a short editor it takes the velocity lane's place until you close it (×). |
| Keyboard | Press / drag | Play the key on the clip's instrument while held (a drag across keys moves the note; logged as a taste event). |
| Anywhere | Middle-drag | Pan. |

Hold Alt during any drag to ignore the grid. A drag held at the edge scrolls the notes on under it. Each gesture is one undo step.

## Wheel

| Input | Effect |
| --- | --- |
| Wheel | Scroll pitch (and time, with a trackpad). |
| Shift + wheel | Scroll time. |
| Ctrl + wheel | Zoom time at the pointer. |
| Alt + wheel | Zoom pitch (key height). |

## Keys (piano roll focused)

| Key | Action |
| --- | --- |
| B / V | Draw tool / select tool |
| Delete / Backspace | Delete selected notes |
| Ctrl+A | Select all notes |
| Ctrl+C / Ctrl+X | Copy / cut selected notes |
| Ctrl+V | Paste at the cursor (the cursor then moves past the pasted notes) |
| Ctrl+D | Duplicate the selection right after itself (rounded up to the grid). Copies past the clip's end lengthen the clip, or say so when another clip starts there; so for Ctrl+V |
| Q / Shift+Q | Quantise starts / starts and ends |
| ↑ / ↓ | Transpose ±1 semitone |
| Shift+↑ / Shift+↓ | Transpose ±1 octave |
| ← / → | Nudge earlier / later by one grid step (a sixteenth when snap is Off) |
| Esc | Deselect notes |

The note clipboard is shared between clips: copy in one clip, open another, paste.
