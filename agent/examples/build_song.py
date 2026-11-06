#!/usr/bin/env python3
"""Build a 32-bar synthwave song in nervess-studio end to end, the way an agent should:
inspect, plan, build with few large undoable steps, render and analyse, iterate, report.

    nervess-studio &                      # the studio, HTTP on 127.0.0.1:7340
    python3 agent/examples/build_song.py  # or --url http://127.0.0.1:7341/mcp

Stdlib only. Everything it does is in the action log under "build-song-example" and undoable
from the UI. Exits non-zero if the result does not measure right.
"""

from __future__ import annotations

import argparse
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from mcp_client import DEFAULT_URL, Studio, ToolError  # noqa: E402

KEY = "F minor"
PROGRESSION = "i VI III VII"  # Fm Db Ab Eb, four bars
BPM = 100
BARS = 32
# Sections (1-based bars): which parts play where.
SECTIONS = [("Intro", 1), ("Verse", 9), ("Chorus", 17), ("Outro", 29)]
PEAK_CEILING_DB = -1.0
TARGET_LUFS = -14.0


def log(msg: str) -> None:
    print(msg, flush=True)


def pick_preset(studio: Studio, kind: str, wanted: list[str]) -> str | None:
    """The preset of `kind` whose tags overlap `wanted` most (ties: catalogue order)."""
    presets = studio.call("list_presets", {"kind": kind})["presets"]
    best = max(presets, key=lambda p: len(set(p.get("tags", [])) & set(wanted)), default=None)
    return best["name"] if best else None


def text(result) -> str:
    """Markdown-returning tools answer a string or {"text": ...}."""
    if isinstance(result, dict) and "text" in result:
        return result["text"]
    return result if isinstance(result, str) else str(result)


def beats(bar: int) -> float:
    """Start of a 1-based bar, in beats (4/4)."""
    return (bar - 1) * 4.0


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--url", default=DEFAULT_URL)
    ap.add_argument("--fresh", action="store_true", help="remove existing tracks first")
    args = ap.parse_args()
    studio = Studio(args.url, name="build-song-example")

    # 1. Inspect: what is there, and what does the human like?
    log(text(studio.call("describe_project")).splitlines()[1])
    taste = text(studio.call("taste_profile"))
    log("taste: " + " / ".join(taste.strip().splitlines()[:3]))
    existing = studio.call("list_tracks")["tracks"]
    if existing and args.fresh:
        for t in existing:
            studio.call("remove_track", {"track": t["id"]})
    elif existing:
        log(f"the project already has {len(existing)} tracks; adding the song next to them")

    # 2. Plan (printed so a human reading the log knows the intent).
    log(f"plan: {BARS} bars of synthwave in {KEY} at {BPM} BPM, {PROGRESSION}; "
        + ", ".join(f"{n} from bar {b}" for n, b in SECTIONS))

    # 3. Build. Project settings and markers in one undoable step.
    studio.call("execute", {"commands": [
        {"type": "set_project_name", "name": "Neon Overpass"},
        {"type": "set_tempo", "bpm": BPM},
        *({"type": "add_marker", "beat": beats(bar), "name": name} for name, bar in SECTIONS),
    ]})

    prog = {"key": KEY, "progression": PROGRESSION}
    # Pads all the way through.
    pad_preset = pick_preset(studio, "synth.poly", ["pad", "80s", "warm", "wide"])
    studio.call("write_chords", {**prog, "track": "Pad", "instrument": "synth.poly",
                                 "preset": pad_preset, "rhythm": "whole", "voicing": "open",
                                 "octave": 4, "start": 0, "repeat": BARS // 4})
    # Arpeggio from the verse on.
    arp_preset = pick_preset(studio, "synth.wave", ["arp", "pluck", "bright", "digital"])
    studio.call("write_arpeggio", {**prog, "track": "Arp", "instrument": "synth.wave",
                                   "preset": arp_preset, "mode": "up", "rate": "1/16",
                                   "octaves": 2, "octave": 4, "start": beats(9), "repeat": 5})
    # Drums and bass from the verse to the end of the chorus.
    drum_preset = pick_preset(studio, "synth.drums", ["80s", "synthwave", "electro", "classic"])
    studio.call("write_drums", {"genre": "synthwave", "bars": 20, "track": "Drums",
                                "instrument": "synth.drums", "preset": drum_preset,
                                "start": beats(9), "fill": True})
    bass_preset = pick_preset(studio, "synth.mono", ["bass", "fat", "warm"])
    studio.call("write_bassline", {**prog, "track": "Bass", "instrument": "synth.mono",
                                   "preset": bass_preset, "style": "octave",
                                   "start": beats(9), "repeat": 5})
    # A lead hook for the chorus, written as note text, kept in key.
    lead_preset = pick_preset(studio, "synth.prophet", ["lead", "80s", "bright"])
    lead = studio.call("create_track", {"name": "Lead", "instrument": "synth.prophet",
                                        "preset": lead_preset})
    hook = "C5:1/2 Ab4:1/4 F4:1/4 G4:1/2 Ab4:1/2 | Bb4:1/4 C5:1/4 Eb5:1/2 C5:1 | " \
           "Ab4:1/2 C5:1/2 Eb5:1/2 F5:1/2 | Eb5:1/4 C5:1/4 Bb4:1/2 G4:1"
    clip = studio.call("add_clip", {"track": lead["track"], "start": "17.1", "length": "4 bars",
                                    "name": "Hook", "notes": hook})
    studio.call("fit_to_scale", {"clip": clip["clip"], "key": KEY})
    studio.call("humanize", {"clip": clip["clip"], "amount": 0.2})
    studio.call("duplicate_clip", {"clip": clip["clip"], "copies": 2})

    # Effects and a first mix: the mix is one call, so one undo.
    studio.call("add_effect", {"track": "Lead", "effect": "delay",
                               "params": {"Division": "1/8.", "Feedback": 0.3, "Mix": "20%"}})
    studio.call("add_effect", {"track": "Pad", "effect": "hall"})
    # One limiter on the master, also when the script runs again on the same project.
    if not any("fx.limiter" in str(e) for e in studio.call("get_mix")["master"]["effects"]):
        studio.call("add_effect", {"track": "master", "effect": "fx.limiter",
                                   "params": {"Ceiling": "-1dB"}})
    levels = {"Drums": -6.0, "Bass": -9.0, "Pad": -15.0, "Arp": -16.0, "Lead": -11.0}
    pans = {"Pad": -0.15, "Arp": 0.3, "Lead": 0.05}
    master_db = 0.0
    studio.call("mix", {"master_volume_db": master_db,
                        "tracks": [{"track": n, "volume_db": v, "pan": pans.get(n, 0.0)}
                                   for n, v in levels.items()]})

    # 4-5. Render, analyse, iterate: up to four passes of measured fixes, each one undo step.
    for attempt in range(1, 5):
        r = studio.call("render_and_analyze", {"envelope": "bar"})
        peak, lufs, clipped = r["peak_db"], r["loudness_lufs"], r["clipped_samples"]
        log(f"render {attempt}: {r['seconds']:.1f} s, peak {peak:.1f} dBFS, "
            f"{lufs:.1f} LUFS, {clipped} clipped samples")
        fix: dict = {"tracks": []}
        for t in studio.call("analyze_mix").get("tracks", []):
            # Lost in the mix: judged by peak, since a part that plays a few bars has a low
            # whole-song RMS however loud it is.
            if t["name"] in levels and t["peak_db"] < -30:
                levels[t["name"]] += 3.0
                fix["tracks"].append({"track": t["name"], "volume_db": levels[t["name"]]})
        # Towards the target loudness, but never past the peak ceiling: the master fader comes
        # after the master chain, so the limiter does not catch what it adds.
        gain = min(TARGET_LUFS - lufs, PEAK_CEILING_DB - 0.3 - peak)
        if abs(gain) >= 0.5:
            master_db = round(master_db + gain, 1)
            fix["master_volume_db"] = master_db
        if not fix["tracks"] and "master_volume_db" not in fix:
            break
        log(f"fixing: {fix}")
        try:
            studio.call("mix", fix)
        except ToolError as e:
            # The error says what to change; a real agent reads it and retries.
            log(f"mix refused the fix: {e.message}")
            break

    # 6. Report.
    log("\n" + text(studio.call("describe_project")))
    ok = peak <= PEAK_CEILING_DB + 0.1 and clipped == 0 and lufs > -30
    log(f"result: {'ok' if ok else 'NOT ok'} (peak {peak:.1f} dBFS, {lufs:.1f} LUFS). "
        "Every step is undoable from the UI.")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
