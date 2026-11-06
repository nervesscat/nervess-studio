# Pixel Quest (chiptune)

150 bpm, C major, 64 bars (1:40). Sections: Intro, A, B, Bridge, A2, Outro.

| Track | Sound | Part |
| --- | --- | --- |
| Lead | synth.chip (2A03) *Overworld Lead*, slapback delay | A melody (I–V–vi–IV) and B melody (IV–V–iii–vi) |
| Harmony | synth.gameboy *Square Lead*, ping-pong delay | the B melody a diatonic third below (`transpose_in_key` −2) |
| Arp | synth.gameboy, default pulse | 1/16 up-arpeggio, gate 0.5 |
| Bass | synth.chip *Triangle Bass* | octave bass |
| Kick / Snare / Hat | synth.chip *Triangle Kick*, *Noise Snare*, *Noise Hat* | one chip channel per drum, step grids |
| Master | fx.compressor *Master Bus Gentle* → fx.limiter *Streaming −1 dB* | |

Measured: peak −1.0 dBFS, −12.7 LUFS (loud, as chip music tends to be), no clipped samples, nearly mono (correlation 0.98). The sub band is 14 dB down: that is the triangle bass, as on the real hardware. Built by `../scripts/chiptune.py`.
