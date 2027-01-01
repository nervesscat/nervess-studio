# Meters

A panel of master-bus meters: peak and RMS levels with a clip hold, loudness, stereo
correlation, balance and width, and a third-octave spectrum. It reads the studio's live meter
stream, so it moves while the transport plays or notes sound, and falls back to `—` (no data)
a moment after the sound stops or the connection drops.

Open it with the **Meters** tab of the editor area, or Alt+M (again: hide the editor area).

## Header

| Control | What it does |
| --- | --- |
| **Master** | The panel always meters the master bus. |
| Hold button | The highest peak since reset, in dBFS (louder channel). It turns red and reads **CLIP** once either channel went over 0 dBFS. Click to reset the hold. |

## Levels (left column)

| Part | Use |
| --- | --- |
| L / R bars | Wide, dimmed bar: RMS. Narrow bar and thin line: peak. Scale −60 to +6 dBFS, green below −12, yellow to −3, red above. Bars rise at once and fall at 24 dB a second. A thicker mark shows each channel's held peak (red above 0 dB). |
| **Peak** / **RMS** rows | The current figures per channel, in dB (`-inf` for silence). |
| **Hold** row | The held peak per channel since the last reset; red on the channel that clipped. |

## Loudness, stereo and spectrum (right column)

| Part | Use |
| --- | --- |
| **Loudness** | **Momentary** (400 ms), **Short-term** (3 s) and **Integrated** since reset, in LUFS; **True peak** in dBTP. **Reset** starts the integrated loudness and the true peak afresh; they stay on screen after a stop, and the mixer shows the same integrated figure. Opening another song starts them afresh too. |
| **Correlation** | −1 (out of phase) to +1 (mono); 0 is unrelated, wide stereo. The bar runs from the centre; red left of centre, green well right of it. The figure is shown next to the title. |
| **Balance** | `C`, or `L 12` / `R 40`: how far the master leans to one side. |
| **Width** | 0–100 %. |
| **Spectrum** | 31 third-octave bands of the master, 20 Hz to 20 kHz, on a −72 to 0 dB scale, with gridlines every 12 dB. |

Hover any meter for what it shows. The panel has no keys of its own.

## Commands, undo and the log

Nothing here edits the project: watching the meters is not a command and is not logged, and
resetting the hold only clears this panel's readout (not the mixer's peak readouts).

## What an agent sees

Agents cannot hear and do not see this panel. They read the same live meters with
[`get_meters`](mcp/get_meters.md): peak and RMS in dBFS per track and for the master, whether
the transport plays, and whether the master clipped since their last call. For measured figures
they render offline instead: [`render_and_analyze`](mcp/render_and_analyze.md) (levels,
clipping, loudness over time), [`analyze_mix`](mcp/analyze_mix.md) (loudness, frequency
balance, per-track and per-section levels), [`spectrum`](mcp/spectrum.md) (one track's bands)
and [`check_phase`](mcp/check_phase.md).
