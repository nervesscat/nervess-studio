# Warping audio: tempo, warp markers and pitch

An audio clip normally plays its sample at the sample's own speed, whatever the project's
tempo. **Warping** makes a clip follow the tempo instead: its sample is stretched, without
changing its pitch, so it stays in time when you change the tempo, add tempo changes, or drop
in a loop recorded at another tempo. Independently of that, a clip can be **transposed**
without changing its speed.

Every setting here is a command: one undo step, in the action log, the same from the UI and
from an agent.

## Turning warp on

Open an audio clip in the editor tab (double-click it in the playlist). Under the audio clip
editor's toolbar is a warp row:

| Control | What it does |
| --- | --- |
| **Warp** | Follow the project's tempo. Off: the sample plays at its own speed. |
| **Tonal / Beats / Repitch** | How the sample is stretched (below). |
| **Orig** | The tempo the sample was played at. The sample is sped up or slowed down by project tempo ÷ this. |
| **÷2 / ×2** | Halve or double the original tempo: a detected tempo is often half or double time. |
| **Fit clip** | Resize the clip so it ends where its sample ends, at the warped speed (a 2-bar loop then spans 2 bars). |
| **→ Song** | The other way round: set the project's tempo to the clip's original tempo. |
| **Detect** | Find the original tempo from the file's name, or else from the audio itself, and turn warp on. |
| **Quantise** | Pin each hit to the nearest sixteenth with a warp marker (see below). |
| **Pitch / Fine** | Transpose in semitones (−48..48) and cents (−100..100), without changing speed. |
| **Formants** | Keep a voice's character when transposing (it does not turn into a chipmunk or a giant). |
| **Clear (n)** | Remove every warp marker (n of them). |

A sample whose file name states its tempo ("Break 120 BPM") is warped from that tempo, and a clip that
played it whole still does. Without one, turning warp on takes the project's tempo at the clip, so
nothing moves until the tempo changes. Set the real one (or let an agent detect it, below) and the
clip snaps into time.

### Stretch modes

- **Tonal**: a phase vocoder with phase locking and transient preservation. For pads, vocals,
  bass, full mixes. Attacks are kept sharp: a drum hit in a stretched mix does not smear.
- **Beats**: waveform-similarity overlap-add (WSOLA). For drums and percussive loops; attacks
  stay tight, and it is the cleanest choice for small tempo changes.
- **Repitch**: like tape, speed and pitch change together. Slowing a loop down lowers it.
  Transpose is not applied in this mode (the speed already sets the pitch).

## Warp markers

A warp marker pins a moment of the sample to a beat. Between two markers the sample is stretched
so each sits on its beat; before the first and after the last, it keeps the tempo of the nearest
stretch. Markers show as flags in the strip between the warp row and the waveform, each with the
tempo the sample plays at up to the next marker.

| Gesture | Effect |
| --- | --- |
| Double-click the marker strip | Add a marker that pins the sound there (where it plays now). Turns warp on. |
| Drag a marker | Move its beat; the audio around it stretches, and the waveform follows as you drag. Snapped to a grid that follows the zoom; hold **Alt** for free. |
| **Shift**-drag a marker | Slide the sound under the marker instead (its point in the sample moves, its beat stays). |
| Right-click a marker | Remove it. **Clear** removes them all. |

A marker cannot pass its neighbours: dragged into one, it stops next to it.

Trimming, cutting and joining a warped clip keep every sound on its beat: the markers move with
the sound, and the two parts of a cut join back into one take.

The playlist draws a warped clip's waveform through its warp too, so what you see lines up with
what you hear.

## Quantising audio

**Quantise** in the warp row quantises an audio clip like a MIDI clip: it finds the clip's
transients (drum hits, plucks, attacks) and pins each to the nearest sixteenth with a warp
marker, replacing the clip's markers, in one undo step. Agents have more control with
`quantize_audio` (below): any grid, and `strength` to move each hit only part of the way, for
a tighter feel that is not robotic.

## DAWproject

Exporting to DAWproject writes a warped clip's warp markers as the clip's warp points, so
Bitwig, Studio One or Cubase play it stretched the same way. Importing turns a stretched
clip's warp points into warp markers on a warped clip. Pitch (transpose, cents) has no place
in DAWproject and is not written; the export report says so.

## Playback

A warped or transposed clip is rendered ahead, off the audio thread, and the render is played
like any sample, so stretching never causes dropouts. Renders are reused when nothing that shapes
them changed (moving a clip at a steady tempo, editing another track). After an edit that does
change one, such as dragging a marker or changing the tempo, the clip keeps playing its previous
render for the moment the new one takes.

## For agents (MCP)

| Tool | What it does |
| --- | --- |
| [`warp_clip`](mcp/warp_clip.md) | Warp on/off, `original_bpm` or `detect: true` (estimated from the audio), mode, transpose, cents, formants, `fit`, `song_tempo`. |
| [`get_warp`](mcp/get_warp.md) | A clip's warp and its markers, with positions and segment tempos. |
| [`set_warp_markers`](mcp/set_warp_markers.md) | Add or move markers by arrangement position, snapped to a grid. |
| [`remove_warp_markers`](mcp/remove_warp_markers.md) | Remove some or all markers. |
| [`quantize_audio`](mcp/quantize_audio.md) | Pin a clip's transients to a grid. |

`describe_project` and `list_clips` show each audio clip's warp. The commands themselves are
`set_audio_warp`, `set_audio_pitch`, `add_warp_marker`, `move_warp_marker` and
`remove_warp_marker` (through `execute`).

A typical agent workflow for a loop recorded at another tempo:

```json
{ "tool": "warp_clip", "arguments": { "clip": "Break", "warp": true, "detect": true, "mode": "beats", "fit": true } }
{ "tool": "quantize_audio", "arguments": { "clip": "Break", "grid": 0.25, "strength": 0.8 } }
```
