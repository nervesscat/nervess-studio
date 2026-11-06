"""Helpers shared by the demo scripts: a fresh project, markers, a compact analyze_mix report
and saving into demos/<slug>/. Everything goes through the MCP (plus the HTTP files API to
save, which the MCP does not offer yet)."""
import json, os
import mcp

DEMOS = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")

def fresh(name, bpm):
    mcp.init()
    mcp.http("POST", "/api/files/new", {"name": name})
    mcp.call("execute", commands=[{"type": "set_tempo", "bpm": bpm}, {"type": "set_project_name", "name": name}])

def markers(secs):
    """secs: [(bar, name)], 1-based bars in 4/4."""
    mcp.call("execute", commands=[{"type": "add_marker", "beat": (b - 1) * 4, "name": n} for b, n in secs])

def bar(b):
    return f"{b}.1"

def mixreport(tracks=True, **kw):
    r = mcp.call("analyze_mix", tracks=tracks, **kw)
    m = r["master"]
    print(f"MASTER peak {m['peak_db']} rms {m['rms_db']} LUFS {m['loudness_lufs']} clipped {m['clipped_samples']} corr {m['stereo_correlation']} len {r['seconds']}s")
    print("  bands", {b["name"]: b["rel_db"] for b in m["bands"]})
    for t in r.get("tracks", []):
        print(f"  {t['name']:<8} peak {t['peak_db']:>6} rms {t['rms_db']:>6} dom {t['dominant']}")
    print("  sections", [(s["name"], s["rms_db"], s.get("loudness_lufs")) for s in r["sections"]])
    return r

def save(slug, r):
    d = os.path.abspath(os.path.join(DEMOS, slug))
    os.makedirs(d, exist_ok=True)
    mcp.http("POST", "/api/files/save-as", {"path": os.path.join(d, slug)})
    json.dump(r, open(os.path.join(d, "analysis.json"), "w"), indent=1)

def track_id(name):
    return next(t["id"] for t in mcp.call("list_tracks")["tracks"] if t["name"] == name)

def reverb_return(name, effect, preset, sends, volume_db=0.0):
    """A return track carrying a reverb, and sends to it: sends = {track name: level_db}."""
    r = mcp.call("create_track", name=name, kind="return", volume_db=volume_db)
    mcp.call("add_effect", track=name, effect=effect, preset=preset)
    ret = r["track"]
    mcp.call("execute", commands=[{"type": "set_send", "track": track_id(t), "target": ret,
                                    "level_db": db, "pre_fader": False} for t, db in sends.items()])
