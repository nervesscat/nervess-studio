#!/usr/bin/env python3
"""Run against a studio at http://127.0.0.1:7340: python3 <demo>.py"""
from common import *
fresh("Glass Horizon", 70)
markers([(1,"Dawn"),(9,"Drift"),(17,"Bloom"),(29,"Dusk")])
K="D lydian"; P="Dmaj7 E/D Bm7 Gmaj7"
mcp.call("write_chords", track="Pad", instrument="synth.wave", preset="Digital Sweep Pad", key=K, progression=P, beats_per_chord="2 bars", start=bar(1), repeat=4, rhythm="sustain", octave=4, voicing="spread")
mcp.call("add_clip", track="Pad", start=bar(33), notes="[D3 A3 E4 F#4 C#5]:16", name="Last light")
mcp.call("write_chords", track="Strings", instrument="synth.strings", preset="Slow Swell", key=K, progression=P, beats_per_chord="2 bars", start=bar(17), repeat=2, rhythm="sustain", octave=4, voicing="open")
mcp.call("write_bassline", track="Bass", instrument="synth.mono", preset="Sub Bass", key=K, progression=P, beats_per_chord="2 bars", start=bar(9), repeat=3, style="root", octave=2)
M=("F#5:2 A5:1 E5:3 r:2 G#5:2 F#5:1 C#5:3 r:2 D5:2 E5:1 F#5:4 r:1 B4:2 C#5:2 A4:4")
mcp.call("create_track", name="Bells", instrument="synth.prophet", preset="Poly-Mod Bells", notes=M, start=bar(9), clip_name="Bells")
mcp.call("add_clip", track="Bells", start=bar(17), notes=M, name="Bells bloom", repeat=1)
mcp.call("transform_notes", clip="Bells bloom", octave=1, velocity_scale=0.8)
mcp.call("add_clip", track="Bells", start=bar(25), notes=M, name="Bells dusk")
mcp.call("transform_notes", clip="Bells dusk", velocity_scale=0.6)
# soft pulse: rim, hats, a felt kick in the bloom
mcp.call("create_track", name="Drums", instrument="synth.drums", preset="909 House", grid={"rim":"......x.......x.","hat":"..x...x...x...x."}, start=bar(9), repeat=8, clip_name="Pulse")
mcp.call("add_clip", track="Drums", start=bar(17), grid={"kick":"x.......x.......","rim":"......x.......x.","hat":"..x...x...x...x.","open_hat":"..............x."}, repeat=12)
mcp.call("set_params", device="Drums", params={"kick_level":"-4dB","kick_decay":0.6,"hat_tune":0} if False else {"kick_level":"-4dB"})
# space
mcp.call("add_effect", track="Pad", effect="fx.ensemble")
mcp.call("add_effect", track="Pad", effect="fx.delay", preset="Infinite Wash", params={"mix":"25%"})
mcp.call("add_effect", track="Strings", effect="fx.eq", params={"lc_on":1,"lc_freq":200})
mcp.call("add_effect", track="Bells", effect="fx.delay", preset="Infinite Wash")
mcp.call("add_effect", track="Drums", effect="fx.filter")
mcp.call("add_effect", track="Drums", effect="fx.delay", preset="Ping-Pong Eighths")
mcp.call("add_effect", track="master", effect="fx.tape", preset="Subtle 30 ips")
mcp.call("add_effect", track="master", effect="fx.limiter", preset="Streaming -1 dB")
# space: reverb returns
reverb_return("Hall", "fx.hall", "Huge Ambience", {"Pad": -8, "Strings": -6, "Bells": -4, "Drums": -12}, volume_db=-3)
mcp.call("mix", tracks=[{"track":"Pad","volume_db":-6},{"track":"Strings","volume_db":-8},{"track":"Bass","volume_db":-6},
  {"track":"Bells","volume_db":2,"pan":0.15},{"track":"Drums","volume_db":-6,"pan":-0.1}])

# judge and save
save("ambient-glass-horizon", mixreport())
