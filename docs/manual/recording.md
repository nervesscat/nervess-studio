# Recording

The studio records live MIDI and audio. Press **Shift+R** (or Ctrl+R) in the
[transport bar](transport.md) to record; press it again to stop. MIDI takes become notes in
a clip; audio takes become WAV files in an audio clip.

## Getting ready

1. **Arm a track.** Click **●** in the [playlist](playlist.md) header or on a
   [mixer](mixer.md) strip. Arm is stored on the track and saved with the project. With nothing
   armed, the record button offers to arm the selected track.
2. **Pick inputs** in the **Input** tab: the MIDI inputs (each with its channel filter, kinds,
   remap, transpose and thru), and the audio input and channels for audio tracks.
3. **Check monitoring.** The Input tab's monitor is **off**, **auto** or **on**. Auto hears an
   armed audio track's input while you record or while the transport is stopped, and not
   during playback, so the mix is not doubled.
4. **Set the metronome** (♩ in the transport bar, Ctrl+M). Count-in bars and pre-roll bars
   are set there too. Click during the count-in to cancel it.

## Recording

- **Shift+R** starts a recording after the count-in. Press it again to stop. A quick second
  press stops what the first one started, so a double press never leaves a recording running.
  A red block on each armed track shows what is being recorded.
- **Record mode** (in the transport bar):
  - **Overdub** adds to what is on the track.
  - **Replace** clears the recorded span first.
  - **Takes** keeps every pass as its own take of the clip. Pick one from the clip's menu, or
    comp them (see [Takes and comping](#takes-and-comping)).
- **Quantise** snaps recorded notes to a grid, with a strength (%) and an option to quantise
  note ends too.
- **Punch in/out.** Set a loop region, then click **PUNCH**: the loop becomes the punch
  region. Only what starts inside it is kept, cut at its end. Audio fades in and out over
  5 ms at the punch points, so the take does not click.
- **Pre-roll.** The studio can play a number of bars of the song before the record point, so
  you can play into a passage with its context.
- **Cycle merge** (the loop button in the transport bar). Off, each MIDI loop pass is a take.
  On, the passes add up into one clip.
- **Capture MIDI** (Shift+Alt+R) lands the last phrase you played, even when you were not
  recording: useful for ideas you played before you pressed record.

What you recorded is selected when it ends, so it opens in the piano roll or the audio editor.
Each recording is one undo step, and it is in the action log.

## Latency

Recordings are placed where they were played, not where they arrived:

- Devices report their own latency. The output reports the time from rendering to the
  speakers, and each input reports the time from the microphone to the callback. The studio
  moves audio recordings earlier by the sum of what the devices report. The Input tab shows
  the two values, and `GET /api/io` has them as `latency`.
- Some drivers misreport their latency. The **audio** and **MIDI latency compensation** fields
  in the Input tab (0–1000 ms) add a manual offset on top. To find the right value, record the
  metronome through a loopback cable and move the take onto the click.
- Live notes are moved back by the MIDI offset, so a note played against the music lands on
  the beat you heard.

Agents set the same things with the record-settings MCP tool.

## Takes and comping

Takes are the passes of a clip. In the playlist:

- **Take lanes** open under a track when a recording makes more than one take. **Shift+T** shows or hides
  the lanes of the selected clips.
- **Swipe across the lanes** to comp: the clip plays the best parts of its takes as one
  performance. An audio comp fades out and in over 5 ms at each cut, so the cut does not click.
  The coloured parts of the lanes are what plays. Click a take's name to hear it whole; the next
  swipe goes on with the comp.
- **Right-click a take** (its lane, its name or the clip) to rename or delete it. **Keep only what
  plays** makes the comp or the chosen take the clip's content and drops the other takes.
  Double-click a take's name to rename it too. Agents have `rename_take` and `flatten_takes`.

## Files

Audio recordings are WAV files in the project's recordings folder. `nervess recordings` lists
which of them projects use, and can prune the rest; it never removes a file a project still
uses.

## Try it locally

    make dev                      # studio server on 7340, UI on http://localhost:5173
    PROFILE=--release make dev    # real-time audio: use this for recording

Arm a track, press Shift+R, play, and press it again. With takes, Shift+T shows the lanes.

## Still open

- Recording needs real audio or MIDI hardware, or a loopback; the cloud previews cannot run it.
