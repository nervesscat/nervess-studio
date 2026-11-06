#!/usr/bin/env python3
"""Run against a studio at http://127.0.0.1:7340: python3 <demo>.py"""
from common import *
fresh("Rainy Window", 82)
markers([(1,"Intro"),(5,"A"),(13,"B"),(21,"A2"),(29,"Break"),(33,"B2"),(41,"Outro")])
K="F major"; P="lofi"
# keys: tine piano, sustained 9ths, through dusty lo-fi
for s,r in [(1,1),(5,2),(13,2),(21,2),(29,1),(33,2),(41,1)]:
    mcp.call("write_chords", track="Keys", instrument="synth.fm4", preset="Tine Piano", key=K, progression=P, start=bar(s), repeat=r, rhythm="charleston" if s in (13,33) else "half", octave=4, voicing="close", humanize=0.35)
# drums
for s,b in [(5,8),(13,8),(21,8),(33,8)]:
    mcp.call("write_drums", track="Drums", preset="Lo-fi 808", genre="lofi", bars=b, start=bar(s), humanize=0.4)
mcp.call("add_clip", track="Drums", start=bar(29), grid={"hat":"x...x...x...x...","rim":"....x.......x..."}, repeat=4, name="Break hats")
# bass
for s,r in [(5,2),(13,2),(21,2),(33,2)]:
    mcp.call("write_bassline", track="Bass", instrument="synth.mono", preset="Classic Moog Bass", key=K, progression=P, start=bar(s), repeat=r, style="root_fifth", octave=2)
# melody on a breathy FM flute
M1=("D5:0.75 C5:0.25 A4:1 r:1 F4:0.5 G4:0.5 E5:0.75 D5:0.25 C5:1.5 r:0.5 Bb4:0.5 A4:0.5 "
    "A4:1.5 C5:0.5 E5:1 D5:1 C5:2 r:2")
M2=("r:0.5 F5:0.5 E5:0.5 D5:0.5 C5:1 A4:1 Bb4:0.5 C5:0.5 D5:1 G4:2 "
    "A4:0.5 C5:0.5 F5:1 E5:1 C5:1 D5:3 r:1")
mcp.call("create_track", name="Flute", instrument="synth.fm4", preset="Breathy Flute", notes=M1+" "+M2, start=bar(13), clip_name="Melody")
mcp.call("humanize", clip="Melody", timing=0.02, velocity=0.1, seed=3)
mcp.call("duplicate_clip", clip="Melody", start=bar(33))
# texture: soft pad in the break and outro
for s,r,p in [(29,1,P),(41,1,P)]:
    mcp.call("write_chords", track="Pad", instrument="synth.strings", key=K, progression=p, start=bar(s), repeat=r, rhythm="sustain", octave=3, voicing="spread")
mcp.call("set_params", device="Drums", params={"closed_hat_level":"+6dB","open_hat_level":"+4dB","snare_level":"+3dB","rim_level":"+3dB"})
# fx
mcp.call("add_effect", track="Keys", effect="fx.lofi", preset="Lo-Fi Hip Hop")
mcp.call("add_effect", track="Keys", effect="fx.chorus", preset="Subtle Width")
mcp.call("add_effect", track="Drums", effect="fx.lofi", preset="Subtle Dust")
mcp.call("add_effect", track="Drums", effect="fx.compressor", preset="Drum Bus Glue")
mcp.call("add_effect", track="Flute", effect="fx.delay", preset="Warm Wobble")
mcp.call("add_effect", track="Flute", effect="fx.eq", params={"lc_on":1,"lc_freq":250})
mcp.call("add_effect", track="Pad", effect="fx.eq", params={"lc_on":1,"lc_freq":200})
mcp.call("add_effect", track="master", effect="fx.tape", preset="Warm Bus")
mcp.call("add_effect", track="master", effect="fx.limiter", preset="Streaming -1 dB")
mcp.call("mix", tracks=[{"track":"Keys","volume_db":-12,"pan":-0.15},{"track":"Drums","volume_db":-4},{"track":"Bass","volume_db":-9},
  {"track":"Flute","volume_db":-3,"pan":0.2},{"track":"Pad","volume_db":-21}])

# judge and save
save("lofi-rainy-window", mixreport())
