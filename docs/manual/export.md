# Export

Getting a song out of the studio: a mix to send, stems for a collaborator or a mastering
engineer, MIDI for another DAW, and a check that the file meets its delivery target. The
dialog's every option is described in [Files](files.md#export-audio); this page is the
workflow, from the UI and from the command line.

## From the UI

| What | How | Where it goes |
| --- | --- | --- |
| Mix (WAV) | File → **Export audio (WAV)…** (Ctrl+Shift+E), Render: **Mix** | `<data dir>/projects/<project>.wav`, or the folder you choose or the path you type |
| Stems (WAV) | The same dialog, Render: **Stems** or **Mix + stems** | `<name> stems/NN <track>.wav` next to the mix |
| The loop only | Range: **Loop** (set one on the ruler first) | as above |
| Some bars only | Range: **Bars**, from and to as on the ruler (5, or 5:3 for its third beat); it starts from the selected clips | as above |
| MIDI | File → **Export MIDI** | downloaded as `<project>.mid` through the browser |

Choices that matter for delivery:

- **Sample rate and depth**: 44.1 or 48 kHz at 24-bit for a mix you will master or send on;
  16-bit (dithered) only for a final CD-style file; 32-bit float for stems going into another
  DAW that may clip them.
- **Stems through the master chain** (on by default) makes the stems sum back to the mix. Turn
  it off for a mastering engineer who wants the stems without your master bus processing.
- **Normalise** raises each file to a peak. It is not a loudness target; for one, use the
  command line below or an agent's `check_master`.
- **Tail** (whole song): the seconds after the last clip ends, so reverbs and delays ring out.

The dialog lists every file written with its length, peak, RMS and clipped samples. Clipped
samples above zero mean the mix overloads: lower the master or add a limiter
(*Mastering Limiter* in the [Browser](browser.md)) and export again.

## From the command line

`nervess` works on saved project files, without a running studio ([Command line](cli.md)):

```sh
nervess render song.nervess -o song.wav                       # the mix (WAV: 32-bit float by default)
nervess render song.nervess -o song.flac --lufs -14 --ceiling -1   # streaming loudness, true-peak safe
nervess render song.nervess -o song.wav --bits 24 --stems      # mix and stems, 24-bit
nervess render song.nervess -o parts.wav --split-sections      # one file per marker section
nervess render song.nervess -o loop.wav --loop                 # just the loop region
nervess export-midi song.nervess -o song.mid --split           # one MIDI file per track
nervess analyze song.wav --lufs -14 --max-true-peak -1         # check it; exits 1 when it fails
```

`render` writes WAV or FLAC by the file's extension (FLAC defaults to 24-bit, WAV to 32-bit
float; `--bits 16|24|32f`), at `--rate`, and
`--watch` re-renders each time the project is saved. `analyze` reports integrated loudness,
loudness range, sample and true peak, clipping, stereo correlation and a coarse spectrum, so a
script or an agent can check a delivery before it goes out. `nervess convert` changes rate,
depth or format of a finished file, and `nervess image` draws its waveform or spectrogram.

## Delivery targets

| Destination | Loudness | True peak | Command |
| --- | --- | --- | --- |
| Streaming (most services) | −14 LUFS integrated | −1 dBTP | `--lufs -14 --ceiling -1` |
| Louder club / DJ masters | −9 to −8 LUFS | −1 to −0.3 dBTP | `--lufs -9 --ceiling -0.5` |
| Broadcast (EBU R128) | −23 LUFS | −1 dBTP | `--lufs -23 --ceiling -1` |
| Mix for a mastering engineer | no target: leave 3–6 dB of headroom | below −3 dBFS peak | no `--lufs`; no limiter on the master |

An agent can do the same from inside the studio: `check_master` measures the master against a
target and says what to change, and `master_chain` sets up a mastering chain in one step (see
the [MCP reference](mcp/README.md)).
