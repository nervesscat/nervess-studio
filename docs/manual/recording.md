# Recording

The studio records live MIDI and audio: notes from a controller (or the computer keyboard) land
on the armed instrument tracks as a clip, audio from an input lands on the armed audio track as
an audio clip. A recording can count in, overdub or replace, punch in and out, quantise as it
goes, and keep each pass round the loop as a take. A finished recording is one undo step.

## Before you record

| Step | Where |
| --- | --- |
| **Connect a MIDI controller** | The **Input** tab (Alt+6) under the playlist: click a MIDI input to connect it (again to disconnect); **Rescan** lists the ports again after you plug one in. The light flashes on every message. A controller unplugged and plugged back in reconnects by itself. |
| **Choose the audio input** | The same tab: Device, mono or stereo, and the first channel. **Monitor** plays the input through the armed audio track; the meter shows its level. |
| **Arm the track** | ● in the track's [playlist](playlist.md) header or [mixer](mixer.md) strip. Live notes play on the armed instrument tracks. |
| **No controller?** | The ⌨ toggle in the transport bar plays notes from the computer keyboard: A W S E D F T G Y H U J K O L P ; from C upwards, Z / X shift the octave, C / V the velocity. It goes to the armed instrument tracks, else the selected track, and never while you type in a field. |

Hardware MIDI and audio ports need a studio built with the `hardware` feature
(`cargo run -p studio-server --features hardware`); no download or `make` target enables it
yet. Without it the Input tab shows no ports, and the computer keyboard still plays and records.

## Record

| Control (transport bar) | Does |
| --- | --- |
| **●** Record (Shift+R, `*` or Ctrl+R) | Starts recording: from stop it counts in first (if count-in is on), while playing it records from where the playhead is. Press again to stop and keep the recording. While it counts in, a click cancels. |
| Record mode | **Overdub** adds to what is there; **Replace** clears what the recording covers first. |
| Quantise | A grid (off, or a note value), then a strength (%) and **END** for note ends too: recorded notes are pulled towards it as they land. |
| Punch | Sets the punch region to the loop region (set one first on the ruler): only what you play between the punch points is kept. Click again to clear it. |
| **♩** Metronome (Ctrl+M) and its ▾ settings | Volume, sound (click, beep, wood), accent, count-in bars, only while recording, and the output (master or a cue pair). The metronome is the project's, saved with it and logged like any edit. |

While the loop is on, each pass round the loop is a **take**. A clip with several takes shows a
badge like `2/3`; its right-click menu picks a take or deletes one (Shift+right-click lists the
takes first). A split, cut or join of such a clip commits the take that is playing.

## MIDI learn

Right-click a device parameter, bypass, or a mixer volume, pan, mute, solo or arm (Alt-click on
knobs, faders and sliders) and choose MIDI learn, then move a knob on your controller. The
control pulses while it waits and shows a dot once mapped. Mappings are saved with the project
and listed in the Input tab, where each can be removed.

## From an agent or a script

Everything above is also behind the HTTP API (`/api/io`: status, `midi/connect`, `audio-input`,
`monitoring`, `settings`, `record`, `record/stop`, `learn`; see
`crates/studio-server/src/routes/io.rs`) and the MCP tools `get_live_setup`, `set_metronome`,
`map_controller`, `remove_mapping`, `choose_take` and `read_recordings`
([MCP reference](mcp/README.md)), so an agent can set a click, map your controller or pick the
best take.

## Without an input

- **Draw notes** in the [piano roll](piano-roll.md), or let an [agent](mcp.md) write them.
- **Import MIDI files** recorded elsewhere: File → Import MIDI or audio… (Ctrl+I), or drop
  `.mid` files on the playlist ([Files](files.md#midi-import)).
- **Import WAV files** as audio clips ([Files](files.md#audio-import)).
