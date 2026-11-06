# Rendering and measuring

You cannot hear what you make. The studio makes up for it by rendering the project offline and
measuring the audio: levels, clipping, loudness, the loudness over time, stereo width, the
balance across frequency bands, per track and per section. None of these tools change the
project; each logs a `render` event, which is how the human's log shows you were listening.

| Tool | Renders | Reports |
| --- | --- | --- |
| `render_and_analyze` | The mix (or a range) | Peak, RMS, clipping, stereo correlation, integrated loudness, the RMS envelope over time; optionally a WAV |
| `analyze_mix` | The mix, plus each track alone | The master with its six-band balance; each track's levels and dominant bands; each section's levels |
| `spectrum` | The mix, or one track alone | The six bands and the dominant ones |

Code: `crates/studio-mcp/src/tools/render.rs`, `crates/studio-mcp/src/tools/analysis.rs`, and
the measurements in `crates/studio-engine/src/analysis.rs`.

## Rendering

All three render at 48 kHz with the same engine the studio plays with (instruments, effect
chains, bypass, mute and solo, pan, faders, the master chain). They share two arguments:

- `from_beats`: where to start, in beats (default 0).
- `seconds`: how long (default to the end of the last clip plus a 2 s tail for release and
  echoes; clamped to 0.1 .. 600).

At 120 BPM a bar of 4/4 is 2 s; in general a bar lasts `beats_per_bar * 60 / bpm` seconds
(`analyze_mix` reports it as `bar_seconds`). To measure bars 9 to 16 at 100 BPM:
`{"from_beats": 32, "seconds": 19.2}`.

## The measurements

Levels are dBFS: 0 dB is digital full scale, and silence reads -180.

| Field | Meaning |
| --- | --- |
| `peak_db` | The highest sample of either channel. Sample peak, not true peak. |
| `rms_db` | The RMS level over the whole range, the two channels' power averaged |
| `clipped_samples` | Frames where either channel reached full scale (`|x| >= 1.0`) |
| `loudness_lufs` | Integrated loudness after ITU-R BS.1770-4: K-weighted, 400 ms blocks with 75% overlap, gated at -70 LUFS absolute and 10 LU below the ungated level. `null` when everything is below the gate (silence). |
| `stereo_correlation` | Correlation of left and right: 1 is mono, 0 is wide, negative is out of phase. 1 for silence. |
| `rms_envelope_db` | RMS per window, rounded to 0.1 dB: the shape of the track over time |
| `bands` | Energy per band: `rms_db` (dBFS) and `rel_db` (relative to the loudest band, which is 0) |
| `dominant` | The bands within 6 dB of the loudest, loudest first: where a sound sits |

The six bands (`BANDS` in `analysis.rs`), each measured through 24 dB/octave high- and low-pass
filters at its edges:

| Band | Range |
| --- | --- |
| `sub` | 20 – 60 Hz |
| `bass` | 60 – 250 Hz |
| `low_mid` | 250 – 500 Hz |
| `mid` | 500 Hz – 2 kHz |
| `high_mid` | 2 – 6 kHz |
| `air` | 6 – 20 kHz |

## `render_and_analyze`

```json
{ "name": "render_and_analyze", "arguments": {} }
{ "name": "render_and_analyze", "arguments": { "envelope": "bar" } }
{ "name": "render_and_analyze", "arguments": { "from_beats": 16, "seconds": 8, "write_wav": true } }
```

Returns `seconds`, `peak_db`, `rms_db`, `clipped_samples`, `rms_envelope_db`,
`stereo_correlation`, `loudness_lufs`, and `envelope` (the resolution used). `envelope` is
`"100ms"` (default), `"1s"`, `"bar"` or `"none"` (leaves the envelope out): use `"bar"` for a
whole song, `"100ms"` for a few bars where the attack and decay of notes matter. With
`write_wav: true` the render is also written to the data folder's `renders/` as
`render-r<revision>.wav` and the reply has its `wav` path, for the human to play.

## `analyze_mix`

```json
{ "name": "analyze_mix", "arguments": {} }
{ "name": "analyze_mix", "arguments": { "tracks": false } }
```

```json
{
  "seconds": 21.2,
  "bar_seconds": 2.4,
  "master": {
    "peak_db": -1.0, "rms_db": -15.2, "loudness_lufs": -14.6,
    "clipped_samples": 0, "stereo_correlation": 0.62,
    "bands": [
      { "name": "sub", "rms_db": -24.1, "rel_db": -5.3 },
      { "name": "bass", "rms_db": -18.8, "rel_db": 0.0 }
    ]
  },
  "tracks": [
    { "id": 4, "name": "Bass", "peak_db": -6.3, "rms_db": -17.9, "dominant": ["bass", "sub"] },
    { "id": 1, "name": "Pad", "peak_db": -12.0, "rms_db": -24.4, "dominant": ["low_mid", "mid"], "muted": true }
  ],
  "sections": [
    { "name": "Intro", "start": "1.1", "peak_db": -4.1, "rms_db": -19.0, "loudness_lufs": -18.2 },
    { "name": "Main", "start": "5.1", "peak_db": -1.0, "rms_db": -14.1, "loudness_lufs": -13.7 }
  ]
}
```

(Values illustrative; `bands` shortened.) Numbers are rounded to 0.1 dB.

- `master`: the whole mix, with its band balance.
- `tracks`: each track rendered **alone** (every other track muted), through its own chain *and
  the master chain*, so a master compressor or limiter shapes these figures too. A muted track
  is still measured and marked `"muted": true`. This is one extra render per track: on long
  projects pass `tracks: false`, or narrow the range.
- `sections`: from each marker to the next (with a leading `start` section if the first marker
  is not at the top), or every 8 bars when the project has no markers (`"bars 1-8"`,
  `"bars 9-16"`). Markers are added with `execute` (`add_marker`).

## `spectrum`

```json
{ "name": "spectrum", "arguments": {} }
{ "name": "spectrum", "arguments": { "track": "Bass", "from_beats": 0, "seconds": 9.6 } }
```

Returns `target` (`"master"` or the track's name), `seconds`, `bands` and `dominant`. With
`track`, that track is rendered alone (as in `analyze_mix`).

## What to aim for

Rules of thumb, not laws: the human's taste wins (see [taste.md](taste.md); if they keep their
masters at -10 LUFS, so do you).

**Headroom and clipping.**
- `clipped_samples` should be 0. Any clipping on the master is audible distortion: lower the
  loudest tracks with `mix`, or put a limiter last on the master
  (`add_effect {"track": "master", "effect": "limiter", "preset": "Streaming -1 dB"}`).
- Before a master limiter, leave headroom: a mix peaking around -6 to -3 dBFS. After one, peaks
  sit at its ceiling (the limiter's `ceiling`, default -0.3 dB; -1 dB is safer for streaming
  since this is a sample peak, not a true peak).

**Loudness** (`loudness_lufs` of the master):
- Around -14 LUFS for streaming; -16 to -12 for most listening; -9 to -7 is loud club mastering.
- A mix without master processing typically lands around -20 to -16 LUFS; that is fine while
  arranging.
- Sections: a drop or chorus usually sits 2 to 6 LU above its intro or verse. Flat section
  loudness often means a flat arrangement.

**Stereo** (`stereo_correlation`):
- Between about 0.3 and 0.9 for a typical mix. Near 1 is close to mono (consider panning or a
  chorus); near 0 or negative risks phase cancellation and a weak mono playback (check wide
  effects, and keep bass and kick centred).

**Balance** (`bands`, `rel_db`, and each track's `dominant`):
- In most pop and electronic mixes, `bass` (or `sub`) is the loudest band; `low_mid` a few dB
  below it; `mid` and `high_mid` close behind; `air` well below (often -15 to -25 dB).
- `low_mid` within a dB or two of `bass` suggests mud: find the tracks dominant there
  (`analyze_mix` `tracks`), and cut them (an EQ with the `Mud Cut` preset, a lower filter
  cutoff) or lower them.
- Overlaps between parts: two tracks with the same `dominant` bands compete. Separate them by
  register (transpose, `transform_notes` `octave`), by EQ, or by level.
- `high_mid` and `air` far down (say -30 dB) reads as dull; far up as harsh. Filter cutoff and
  EQ shelves move them.

**Levels per track:** relative levels matter more than absolute ones. Drums and bass usually
carry the mix, a lead sits near them, pads and arpeggios lower. `rms_db` per track makes that
comparable.

**Over time** (`rms_envelope_db`, `envelope: "bar"`): changes under about 1 dB are hard to hear;
a jump of 6 dB or more between bars is a deliberate drop or a mistake. Silence (-180) where you
expected sound means a muted track, a clip in the wrong place, or a track without an instrument.

## The loop

1. **Change one thing**, in one tool call (one undo step).
2. **Render** what it affects: `spectrum` for one track's tone, `analyze_mix` for balance,
   `render_and_analyze` with a range for one section.
3. **Measure** against what you intended and what the human likes.
4. **Keep it, adjust it, or `undo`.** Then the next change.

```json
{ "name": "analyze_mix", "arguments": { "tracks": true } }
{ "name": "add_effect", "arguments": { "track": "Pad", "effect": "eq", "preset": "Mud Cut", "position": 1 } }
{ "name": "spectrum", "arguments": { "track": "Pad" } }
{ "name": "analyze_mix", "arguments": { "tracks": false } }
{ "name": "undo", "arguments": {} }
```

Measure before and after every change you are unsure of; compare the same range each time. When
the numbers look right, `render_and_analyze` with `write_wav: true` gives the human a file to
judge with their ears, and their reaction belongs in `log_feedback`.
