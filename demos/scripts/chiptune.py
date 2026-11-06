#!/usr/bin/env python3
"""Run against a studio at http://127.0.0.1:7340: python3 <demo>.py"""
from common import *
fresh("Pixel Quest", 150)
S=[(1,"Intro"),(5,"A"),(21,"B"),(37,"Bridge"),(45,"A2"),(61,"Outro")]
markers(S)
K="C major"; PA="I V vi IV"; PB="IV V iii vi"; PBR="ii V I vi"
A=("E5:0.5 G5:0.5 C6:1 B5:0.5 G5:0.5 E5:1 D5:0.5 G5:0.5 B5:1 A5:0.5 G5:0.5 D5:1 "
   "C5:0.5 E5:0.5 A5:1 G5:0.5 E5:0.5 C5:1 F5:0.5 A5:0.5 C6:0.5 A5:0.5 G5:2")
A2=A.replace("G5:2","E5:0.5 D5:0.5 C5:1")
B=("A5:1 G5:0.5 F5:0.5 A5:1 C6:1 B5:1 A5:0.5 G5:0.5 D6:2 "
   "G5:0.5 B5:0.5 E6:1 D6:0.5 B5:0.5 G5:1 A5:1.5 E5:0.5 A5:2")
melA=A+" "+A2+" "+A+" "+A2
melB=B+" "+B+" "+B+" "+B.replace("A5:1.5 E5:0.5 A5:2","G5:1 A5:1 B5:2")
mcp.call("create_track", name="Lead", instrument="synth.chip", preset="Overworld Lead", notes=melA, start=bar(5), clip_name="A melody")
mcp.call("add_clip", track="Lead", start=bar(21), notes=melB, name="B melody")
mcp.call("add_clip", track="Lead", start=bar(45), notes=melA, name="A melody 2")
# harmony: Game Boy pulse arps
for s,p,rep in [(1,PA,1),(5,PA,4),(21,PB,4),(37,PBR,2),(45,PA,4),(61,"I",1)]:
    mcp.call("write_arpeggio", track="Arp", instrument="synth.gameboy", key=K, progression=p, start=bar(s), repeat=rep, mode="up", rate="1/16", octaves=1, octave=4, gate=0.5)
# bass: triangle octaves
for s,p,rep in [(5,PA,4),(21,PB,4),(37,PBR,2),(45,PA,4)]:
    mcp.call("write_bassline", track="Bass", instrument="synth.chip", preset="Triangle Bass", key=K, progression=p, start=bar(s), repeat=rep, style="octave", octave=3)
# drums: chip noise and triangle kick, one track each
def drum(name, preset, row, pitch, sections):
    first=True
    for s,bars_ in sections:
        if first:
            mcp.call("create_track", name=name, instrument="synth.chip", preset=preset, grid=row, pitch=pitch, start=bar(s), repeat=bars_, clip_name=name)
            first=False
        else:
            mcp.call("add_clip", track=name, grid=row, pitch=pitch, start=bar(s), repeat=bars_)
secs=[(5,16),(21,16),(45,16)]
drum("Kick","Triangle Kick","x.....x.x.......","C3",secs)
drum("Snare","Noise Snare","....x.......x..x","C4",secs)
drum("Hat","Noise Hat","x.xxx.xxx.xxx.x.","C5",secs+[(37,8)])
mcp.call("add_effect", track="Lead", effect="fx.delay", preset="Slapback")
mcp.call("add_effect", track="Arp", effect="fx.utility", params={"width": 1.4}) if False else None
mcp.call("add_effect", track="master", effect="fx.compressor", preset="Master Bus Gentle")
mcp.call("add_effect", track="master", effect="fx.limiter", preset="Streaming -1 dB")
h=mcp.call("create_track", name="Harmony", instrument="synth.gameboy", preset="Square Lead", notes=melB, start=bar(21), clip_name="B harmony")
mcp.call("transpose_in_key", clip="B harmony", key=K, steps=-2)
mcp.call("transform_notes", clip="B harmony", velocity_scale=0.8)
mcp.call("add_effect", track="Harmony", effect="fx.delay", preset="Ping-Pong Eighths")
mcp.call("mix", tracks=[{"track":"Lead","volume_db":2,"pan":0.1},{"track":"Harmony","volume_db":-3,"pan":-0.35},{"track":"Arp","volume_db":-4,"pan":-0.25},
  {"track":"Bass","volume_db":2},{"track":"Kick","volume_db":8},{"track":"Snare","volume_db":5,"pan":0.05},{"track":"Hat","volume_db":0,"pan":0.3}])

# judge and save
save("chiptune-pixel-quest", mixreport())
