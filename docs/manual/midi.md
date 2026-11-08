# MIDI hardware

The studio talks MIDI both ways: controllers play and record into it, and it plays hardware
synths and drives drum machines and sequencers. Everything here is in the **Input** tab of the
bottom area (Alt+6) unless said otherwise, and every part has an [MCP tool](mcp.md) so an
agent can set it up for you.

## Inputs

**Connect** a controller with its switch in *MIDI inputs*. A controller unplugged and plugged
back in reconnects by itself; one you switched off stays off.

Each connected input has three controls in its row. They change what reaches the studio,
before anything plays or records:

| Control | What it does |
| --- | --- |
| **Ch as sent / → Ch n** | Moves every message to one channel. Useful for a keyboard stuck on the wrong channel. |
| **Transpose** | Shifts notes by up to four octaves either way. Notes that would fall off the keyboard are dropped, and so are their note-offs. |
| **Thru** | Echoes the input to a MIDI output after the remap and transpose, so the controller plays a hardware synth directly. |

From the API or an agent (`set_input_route`), you can also let in only some channels and drop
whole kinds of message: notes, CC, pitch bend, aftertouch, program changes, or system
messages. The MIDI monitor still shows everything that arrived.

**Panic** in the transport bar releases every live note, including those held by a sustain
pedal. A controller's *All Notes Off* (CC 123) does the same. Mode messages (CC 120–127) are
never learnt by MIDI learn.

## MIDI monitor

The **MIDI monitor** tab (Alt+8) lists the last 256 messages from every input, newest at the
bottom. It shows the port, the time, and the message decoded or as hex. You can pause it,
clear it, and filter by kind or port. Use it when a knob "does nothing", to see what the
controller actually sends. Clock ticks are left out; Start, Stop and Song Position are shown.

## External instruments: playing a hardware synth

To make an instrument track play a hardware synth over MIDI, give it the **External
Instrument** (`synth.external`, in the browser under *External*). On its device card:

- **port**: the MIDI output the synth is on.
- **Channel**: 1–16.
- **Program** and **Bank**: optional. They are sent when playback starts and whenever you
  change them.
- **Delay**: up to 500 ms. Use it to line the synth up with the rest of the mix.
- **Velocity**: scales the velocity of every note sent.

The track's notes, the clip's pitch-bend, aftertouch and CC lanes, and the wheels go out on
that channel. Each message is timed to the sample it falls on. The track makes no sound
itself: bring the synth's audio back through an audio input and monitor or record it on an
audio track ([Recording](recording.md)).

Only live playback sends. Bouncing, freezing or analysing a song never plays the hardware.
Stopping, panicking or removing the device releases every note it was holding.

## MIDI clock and sync

Choose the clock in *MIDI sync*:

- **Send clock to** an output: the studio becomes the clock master. While playing it sends
  24 ticks a beat. Pressing play sends *Song Position* and then *Start* (from the top) or
  *Continue*. Stopping sends *Stop*. A loop or a seek during playback sends Stop, the new
  position and Continue. Drum machines and sequencers set to external clock follow the
  studio's tempo and transport.
- **Clock source** set to an input: the studio follows that input. A master's *Start* or
  *Continue* starts the transport where the master is, and takes the master's tempo if it
  differs by more than half a BPM. *Stop* stops it, and *Song Position* moves it while stopped.
  The panel shows the master's tempo as heard. A slow average evens out an interface's timing
  jitter, and a real tempo change is followed within a beat or two.

MIDI Time Code (24, 25, 29.97 drop-frame and 30 fps) can go out with the clock: from an agent,
`set_midi_clock_out` takes an `mtc` rate, and the MIDI sync panel has a *MIDI Time Code* menu
(24, 25, 29.97 drop-frame or 30 fps; it is enabled once a clock output is chosen). It is sent
while the transport plays, from a full frame where playback starts or jumps.

The clock source can follow the master's MIDI Time Code instead of its clock: choose
*MIDI Time Code* in the menu beside the source. The transport then plays from where the
timecode starts, locates when a full frame arrives, seeks back if it drifts more than 100 ms
from the timecode, and stops when the quarter frames stop. Agents set it with
`set_midi_clock_in` and `timecode: true`.

## MIDI files

**File → Import MIDI** reads, and **Export MIDI** writes, everything a MIDI file says that the
project holds ([Files](files.md#midi-import)):

- notes, with track names;
- the tempo map;
- time signature changes (a 7/8 bar in a 4/4 song);
- control changes, pitch bend and channel aftertouch, as the clip's controller lanes. Each
  message becomes a step on import. On export, a drawn slope is written as a message each
  time its value changes.

A track that holds only controller data comes in as a clip of its own. A file exported and
imported again comes back the same.

## For agents

| Tool | Does |
| --- | --- |
| `list_inputs` | The human's MIDI and audio inputs, what is connected, and the armed tracks. |
| `list_midi_outputs` | The output ports and the ones in use. |
| `set_external_instrument` | Makes a track play a hardware synth (port, channel, program, bank, delay). |
| `set_midi_clock_out` | Sends clock to a port, or stops; `mtc` adds MIDI Time Code at a frame rate on the same port. |
| `set_midi_clock_in` | Follows an input's clock master (its clock, or its MIDI Time Code with `timecode: true`), or goes back to the studio's own clock. |
| `set_input_route` | An input's channels, kinds, remap, transpose and thru. |
| `midi_monitor` | What the controllers sent lately. |
| `get_meter_map` / `set_meter_map` | Time signature changes, by bar or beat. |
