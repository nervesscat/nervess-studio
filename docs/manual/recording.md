# Recording

**Live recording is not available yet.** There is no audio or MIDI input in the studio: no
input device selection and no recording engine. Playback through your sound card works
([Transport](transport.md#playback)).

What exists today:

| Thing | Status |
| --- | --- |
| Record arm on tracks (● in [playlist](playlist.md) headers and [mixer](mixer.md) strips) | Stored on the track (`set_track_armed`, undoable, saved with the project). Nothing records. |
| Record button in the [transport bar](transport.md) (Ctrl+R) | A visual toggle in the UI only; it does not reach the studio. |
| Metronome button (Ctrl+M) | A UI setting only; nothing clicks. |

How to get material in and out instead:

- **Draw notes** in the [piano roll](piano-roll.md), or let an [agent](mcp.md) write them.
- **Import MIDI files** recorded elsewhere: File → Import MIDI or audio… (Ctrl+I), or drop
  `.mid` files on the playlist ([Files](files.md#midi-import)).
- **Import WAV files** as audio clips ([Files](files.md#audio-import)); they play with their
  offset, gain and fades.
- **Bounce** the project (mix and/or stems) to WAV ([Files](files.md#bounce-to-wav)).
