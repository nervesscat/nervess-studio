# Neon Drive (synthwave)

100 bpm, A minor, 52 bars (2:07). Sections: Intro, Verse, Chorus, Break, Chorus 2, Outro.

| Track | Sound | Part |
| --- | --- | --- |
| Pad | synth.poly *Fat Unison Pad*, low-cut EQ at 180 Hz, Juno II chorus | i–bVI–bIII–bVII (Am F C G); chorus bVI–bVII–i |
| Arp | synth.poly *Glass Pluck*, low-cut at 300 Hz, ping-pong 1/8 delay | 1/16 up-down arpeggio over two octaves |
| Bass | synth.mono *Classic Moog Bass*, 35 Hz low-cut | 1/8 pulse on the roots |
| Drums | synth.drums *808 Classic* (hats +4 dB, snare +2 dB, kick −2 dB), drum-bus compressor | synthwave beat with fills |
| Lead | synth.prophet *Sync Lead*, dotted-1/8 delay | an 8-bar hook in the choruses, played an octave down and softer in the break |
| Plate (return) | fx.plate *Snare Plate*, at −4 dB | send from Drums (−14) |
| Hall (return) | fx.hall *Lexi Vintage*, at −4 dB | sends from Pad (−10), Lead (−8), Arp (−12) |
| Master | fx.tape *Master Glue* → fx.limiter *Streaming −1 dB* | |

Measured by `analyze_mix`: peak −1.0 dBFS, −14.1 LUFS, no clipped samples, correlation 0.76. The choruses sit about 2.7 LU above the verse. The low end is shared by the kick and bass, and the highs come from the lead and arp. Full numbers are in `analysis.json`; it was built by `../scripts/synthwave.py`.
