# Glass Horizon (ambient)

70 bpm, D lydian, 36 bars (2:05). Sections: Dawn, Drift, Bloom, Dusk.

| Track | Sound | Part |
| --- | --- | --- |
| Pad | synth.wave *Digital Sweep Pad* → fx.ensemble → *Infinite Wash* delay at 25% mix | Dmaj7–E/D–Bm7–Gmaj7, two bars per chord, spread voicing; one held lydian chord to end |
| Strings | synth.strings *Slow Swell* | doubles the chords in the Bloom |
| Bass | synth.mono *Sub Bass* | roots, two bars each |
| Bells | synth.prophet *Poly-Mod Bells*, *Infinite Wash* delay | a sparse 8-bar line, an octave up in the Bloom, softer in the Dusk |
| Drums | synth.drums *909 House* (kick −4 dB) → fx.filter → ping-pong delay | rim and hats only, with a soft kick in the Bloom |
| Hall (return) | fx.hall *Huge Ambience*, at −3 dB | sends from Pad (−8), Strings (−6), Bells (−4) and Drums (−12) |
| Master | fx.tape *Subtle 30 ips* → fx.limiter *Streaming −1 dB* | |

Measured: peak −1.0 dBFS, −15.0 LUFS, no clipped samples, wide (correlation 0.44). Loudness builds from −20.0 LUFS at Dawn to −13.1 LUFS in the Bloom. The space comes from the `fx.hall` return, with the *Infinite Wash* delays and the ensemble on top. Built by `../scripts/ambient.py`.
