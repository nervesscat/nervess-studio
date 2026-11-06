#!/usr/bin/env python3
"""Run against a studio at http://127.0.0.1:7340: python3 <demo>.py"""
from common import *
fresh("Night Shift Boogie", 112)
markers([(1,"Intro"),(5,"Groove"),(21,"Chorus"),(29,"Solo"),(37,"Chorus 2"),(45,"Outro")])
K="E dorian"; G="i7 IV7"; C="Cmaj7 Bm7 Am7 D7"
groove=[(5,G,8),(29,G,4)]; chorus=[(21,C,2),(37,C,2)]
# drums
for s,b in [(5,16),(21,8),(29,8),(37,8)]:
    mcp.call("write_drums", track="Drums", preset="Electro Funk", genre="funk", bars=b, start=bar(s), humanize=0.25)
mcp.call("add_clip", track="Drums", start=bar(45), grid={"kick":"x.........x.....","snare":"....x.......x...","hat":"x.x.x.x.x.x.x.x."}, repeat=3)
# bass
for s,p,r in groove+chorus:
    mcp.call("write_bassline", track="Bass", instrument="synth.mono", preset="Funk Bass", key=K, progression=p, start=bar(s), repeat=r, style="funk", octave=2)
# clav
for s,p,r in groove+chorus:
    mcp.call("write_chords", track="Clav", instrument="synth.fm4", preset="Funky Clav", key=K, progression=p, start=bar(s), repeat=r, rhythm="syncopated", octave=4, voicing="close", humanize=0.2)
# e-piano pads under everything
for s,p,r in [(1,G,2)]+groove+chorus+[(45,"i7:4bars",1)]:
    mcp.call("write_chords", track="Keys", instrument="synth.fm4", preset="Tine Piano", key=K, progression=p, start=bar(s), repeat=r, rhythm="half", octave=4, voicing="open", humanize=0.15)
# brass stabs on the choruses
for s,p,r in chorus:
    mcp.call("write_chords", track="Brass", instrument="synth.prophet", preset="Prophet Brass", key=K, progression=p, start=bar(s), repeat=r, rhythm="stabs", octave=4, voicing="close")
L1=("B4:0.5 D5:0.5 E5:1 r:0.5 G5:0.5 E5:0.5 D5:0.5 B4:1 A4:0.5 G4:0.5 A4:2 "
    "E5:0.5 G5:0.5 A5:1 G5:0.5 E5:0.5 D5:1 E5:3 r:1")
L2=L1.replace("E5:3 r:1","G5:1 F#5:1 E5:2")
mcp.call("create_track", name="Lead", instrument="synth.mono", preset="P-Funk Lead", notes=L1+" "+L2, start=bar(21), clip_name="Hook")
mcp.call("duplicate_clip", clip="Hook", start=bar(37))
S=("E5:0.25 G5:0.25 A5:0.5 B5:0.5 A5:0.25 G5:0.25 E5:1 D5:0.5 E5:0.5 "
   "C#5:0.5 E5:0.5 A5:1 G5:0.5 F#5:0.5 E5:1 ")
S2=("B5:0.25 A5:0.25 G5:0.25 E5:0.25 G5:0.5 A5:0.5 B5:1 D6:1 "
    "E6:1.5 D6:0.5 B5:0.5 A5:0.5 G5:1 ")
mcp.call("add_clip", track="Lead", start=bar(29), notes=S+S+S2+S, name="Solo")
mcp.call("humanize", clip="Solo", timing=0.01, velocity=0.1, seed=7)
# fx
mcp.call("add_effect", track="Drums", effect="fx.compressor", preset="NY Parallel Drums")
mcp.call("add_effect", track="Bass", effect="fx.compressor", preset="Bass Control")
mcp.call("add_effect", track="Clav", effect="fx.phaser")
mcp.call("add_effect", track="Clav", effect="fx.eq", params={"lc_on":1,"lc_freq":200})
mcp.call("add_effect", track="Keys", effect="fx.chorus", preset="Juno I")
mcp.call("add_effect", track="Keys", effect="fx.eq", params={"lc_on":1,"lc_freq":150})
mcp.call("add_effect", track="Brass", effect="fx.eq", params={"lc_on":1,"lc_freq":180})
mcp.call("add_effect", track="Lead", effect="fx.delay", preset="Quarter Note")
mcp.call("add_effect", track="master", effect="fx.eq", preset="Master Polish")
mcp.call("add_effect", track="master", effect="fx.tape", preset="Warm Bus")
mcp.call("add_effect", track="master", effect="fx.limiter", preset="Streaming -1 dB")
mcp.call("mix", tracks=[{"track":"Drums","volume_db":-5},{"track":"Bass","volume_db":-7},{"track":"Clav","volume_db":-11,"pan":0.35},
  {"track":"Keys","volume_db":-11,"pan":-0.3},{"track":"Brass","volume_db":-12,"pan":-0.1},{"track":"Lead","volume_db":-15,"pan":0.05}])

# judge and save
save("funk-night-shift-boogie", mixreport())
