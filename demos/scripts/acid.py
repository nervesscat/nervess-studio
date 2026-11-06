#!/usr/bin/env python3
"""Run against a studio at http://127.0.0.1:7340: python3 <demo>.py"""
from common import *
fresh("Warehouse 303", 124)
markers([(1,"Intro"),(9,"Groove"),(25,"Acid"),(41,"Break"),(49,"Acid 2"),(65,"Outro")])
K = "A minor"

# The acid line: 16 sixteenths a bar, with accents (velocity) and slides (a note held into the
# next, so the mono synth glides). 2 bars, then repeated per section.
STEPS = [  # (pitch, accent, slide) per sixteenth, None = rest
    ("A1",1,0),("A1",0,0),("A2",0,1),("A1",0,0), (None,0,0),("A1",0,0),("C2",1,1),("D2",0,0),
    ("A1",0,0),(None,0,0),("A2",1,0),("G1",0,1), ("A1",0,0),("E2",0,0),("A1",1,0),(None,0,0),
    ("A1",1,0),("A1",0,0),("A2",0,1),("A1",0,0), ("C2",0,0),("A1",0,0),("E2",1,1),("G2",0,0),
    ("A1",0,0),(None,0,0),("A2",1,0),("C2",0,1), ("D2",0,0),("C2",0,0),("A1",1,0),("G1",0,1),
]
def acid_notes():
    out = []
    for i, (p, acc, slide) in enumerate(STEPS):
        if p is None: continue
        out.append({"pitch": p, "start": i * 0.25, "length": 0.3 if slide else 0.15,
                    "velocity": 0.95 if acc else 0.6})
    return out
r = mcp.call("create_track", name="Acid", instrument="synth.mono", preset="Acid Squelch",
             notes=acid_notes(), start=bar(25), clip_name="303")
for s, rep in [(27, 7), (49, 8)]:
    for k in range(rep):
        mcp.call("add_clip", track="Acid", start=bar(s + 2 * k), notes=acid_notes(), name=f"303 {s}.{k}")
# a quieter, closed version of the line through the groove
for k in range(8):
    mcp.call("add_clip", track="Acid", start=bar(9 + 2 * k), notes=acid_notes(), name=f"303 groove {k}")
    mcp.call("transform_notes", clip=f"303 groove {k}", velocity_scale=0.7)

for s, rep in [(1, 1), (9, 2), (25, 2), (49, 2), (65, 1)]:
    mcp.call("write_drums", track="Drums", instrument="synth.drums", preset="909 House", genre="house", bars=8, start=bar(s), repeat=rep)

# Stabs: off-beat minor-seventh chords, the classic house organ/stab
for s, rep in [(9, 4), (25, 4), (41, 2), (49, 4)]:
    mcp.call("write_chords", track="Stab", instrument="synth.poly", preset="House Stab", key=K, progression="i7 i7 iv7 v7", start=bar(s), repeat=rep, rhythm="offbeat", octave=4)

# a sustained pad for the break
mcp.call("write_chords", track="Pad", instrument="synth.strings", key=K, progression="i7 iv7 bVI bVII", start=bar(41), repeat=2, rhythm="sustain", octave=4, voicing="open")

mcp.call("set_params", device="Acid", params={"emphasis": 0.8, "drive": 0.4})
mcp.call("add_effect", track="Acid", effect="fx.drive")
mcp.call("add_effect", track="Acid", effect="fx.delay", preset="Ping-Pong Eighths")
mcp.call("add_effect", track="Drums", effect="fx.compressor", preset="Drum Bus Glue")
mcp.call("add_effect", track="Stab", effect="fx.eq", params={"lc_on": 1, "lc_freq": 250})
mcp.call("add_effect", track="Stab", effect="fx.chorus", preset="Juno II")
mcp.call("add_effect", track="Pad", effect="fx.eq", params={"lc_on": 1, "lc_freq": 200})
mcp.call("add_effect", track="master", effect="fx.tape", preset="Master Glue")
mcp.call("add_effect", track="master", effect="fx.limiter", preset="Streaming -1 dB")
reverb_return("Room", "fx.plate", None, {"Stab": -8, "Pad": -4, "Acid": -16, "Drums": -20}, volume_db=-3)
mcp.call("mix", tracks=[{"track": "Drums", "volume_db": -5}, {"track": "Acid", "volume_db": -3, "pan": 0.0},
  {"track": "Stab", "volume_db": -1, "pan": -0.3}, {"track": "Pad", "volume_db": -11, "pan": 0.3}])

save("acid-warehouse-303", mixreport())
