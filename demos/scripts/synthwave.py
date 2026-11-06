#!/usr/bin/env python3
"""Run against a studio at http://127.0.0.1:7340: python3 <demo>.py"""
from common import *
fresh("Neon Drive", 100)
markers([(1,"Intro"),(9,"Verse"),(25,"Chorus"),(33,"Break"),(41,"Chorus 2"),(49,"Outro")])
K="A minor"; V="i bVI bIII bVII"; C="bVI bVII i i"
for s,p,rep in [(1,V,2),(9,V,4),(25,C,2),(33,V,2),(41,C,2),(49,"i:4bars",1)]:
    mcp.call("write_chords", track="Pad", instrument="synth.poly", preset="Fat Unison Pad", key=K, progression=p, start=bar(s), repeat=rep, rhythm="sustain", octave=4, voicing="open")
for s,p,rep in [(5,V,1),(9,V,4),(25,C,2),(33,V,2),(41,C,2)]:
    mcp.call("write_arpeggio", track="Arp", instrument="synth.poly", preset="Glass Pluck", key=K, progression=p, start=bar(s), repeat=rep, mode="updown", rate="1/16", octaves=2, octave=4, gate=0.6)
for s,p,rep in [(9,V,4),(25,C,2),(41,C,2)]:
    mcp.call("write_bassline", track="Bass", instrument="synth.mono", preset="Classic Moog Bass", key=K, progression=p, start=bar(s), repeat=rep, style="pulse", octave=2)
for s,rep in [(9,2),(25,1),(41,1)]:
    mcp.call("write_drums", track="Drums", instrument="synth.drums", preset="808 Classic", genre="synthwave", bars=8, start=bar(s), repeat=rep)
hook = ("A4:1.5 C5:0.5 E5:1 D5:1 C5:1.5 B4:0.5 G4:2 E5:1.5 D5:0.5 C5:1 B4:1 A4:3 r:1 "
        "F5:1.5 E5:0.5 D5:1 C5:1 D5:1.5 E5:0.5 G5:2 E5:1 D5:1 C5:1 B4:1 A4:4")
mcp.call("create_track", name="Lead", instrument="synth.prophet", preset="Sync Lead", notes=hook, start=bar(25), clip_name="Hook")
mcp.call("duplicate_clip", clip="Hook", start=bar(41))
# break: the hook an octave down, softer, on the lead
mcp.call("add_clip", track="Lead", start=bar(33), notes=hook, name="Hook (break)")
mcp.call("transform_notes", clip="Hook (break)", octave=-1, velocity_scale=0.7)
# sound design + fx
mcp.call("set_params", device="Drums", params={"closed_hat_level":"+4dB","snare_level":"+2dB","kick_level":"-2dB"})
mcp.call("add_effect", track="Drums", effect="fx.compressor", preset="Drum Bus Glue")
mcp.call("add_effect", track="Bass", effect="fx.eq", params={"lc_on":1,"lc_freq":35})
mcp.call("add_effect", track="Pad", effect="fx.eq", params={"lc_on":1,"lc_freq":180})
mcp.call("add_effect", track="Pad", effect="fx.chorus", preset="Juno II")
mcp.call("add_effect", track="Arp", effect="fx.eq", params={"lc_on":1,"lc_freq":300})
mcp.call("add_effect", track="Arp", effect="fx.delay", preset="Ping-Pong Eighths")
mcp.call("add_effect", track="Lead", effect="fx.delay", preset="Dotted Eighth")
mcp.call("add_effect", track="master", effect="fx.tape", preset="Master Glue")
mcp.call("add_effect", track="master", effect="fx.limiter", preset="Streaming -1 dB")
# space: reverb returns
reverb_return("Plate", "fx.plate", "Snare Plate", {"Drums": -14}, volume_db=-4)
reverb_return("Hall", "fx.hall", "Lexi Vintage", {"Pad": -10, "Lead": -8, "Arp": -12}, volume_db=-4)
mcp.call("mix", tracks=[{"track":"Drums","volume_db":-5},{"track":"Bass","volume_db":-8},{"track":"Pad","volume_db":-9},
  {"track":"Arp","volume_db":-3,"pan":0.25},{"track":"Lead","volume_db":1,"pan":-0.05}])

# judge and save
save("synthwave-neon-drive", mixreport())
