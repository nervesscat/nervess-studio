# Warehouse 303 (acid house)

124 bpm, A minor, 72 bars (2:21). Sections: Intro, Groove, Acid, Break, Acid 2, Outro.

| Track | Sound | Part |
| --- | --- | --- |
| Acid | synth.mono *Acid Squelch* (emphasis 0.8, drive 0.4) → fx.drive → *Ping-Pong Eighths* delay | a two-bar sixteenth line written as `[{pitch, start, length, velocity}]`: accents are velocity 0.95, slides are notes held into the next so the mono synth glides; softer through the Groove |
| Drums | synth.drums *909 House*, *Drum Bus Glue* | `write_drums` house pattern |
| Stab | synth.poly *House Stab*, 250 Hz low-cut, *Juno II* chorus | i7–i7–iv7–v7 on the off-beats |
| Pad | synth.strings, 200 Hz low-cut | i7–iv7–bVI–bVII under the break |
| Room | return with fx.plate, fed by the stab, pad, acid and drums | |
| Master | fx.tape *Master Glue* → fx.limiter *Streaming −1 dB* | |

Measured: peak −1.0 dBFS, −15.0 LUFS, no clipped samples, stereo correlation 0.90. The first
pass had the line and stabs 15 dB too quiet and the mix nearly mono (correlation 0.98); the
ping-pong delay, wider stab and pad pans and higher faders fixed both. Built by
`../scripts/acid.py`.
