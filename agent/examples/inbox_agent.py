#!/usr/bin/env python3
"""Answer the human's agent inbox: read open requests, do the simple ones, mark them handled.

    python3 agent/examples/inbox_agent.py            # check once
    python3 agent/examples/inbox_agent.py --watch 5  # check every 5 s until Ctrl-C

The human posts requests from the UI's Agent inbox panel (or `POST /api/inbox`). This example
understands a few plain mix requests: "louder" / "quieter" / "mute" / "unmute" (about the
request's track, or a track named in the text) and "tempo 96". Anything else stays open, for an
agent that can do more (an LLM with the nervess-studio skill). Each edit is one undo step and
each reply shows next to the request in the UI.
"""

from __future__ import annotations

import argparse
import os
import re
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from mcp_client import DEFAULT_URL, Studio, ToolError  # noqa: E402

STEP_DB = 3.0


def find_track(text: str, request_track, tracks: list[dict]) -> dict | None:
    if request_track is not None:
        return next((t for t in tracks if t["id"] == request_track), None)
    lowered = text.lower()
    # Longest name first, so "Bass 2" wins over "Bass".
    for t in sorted(tracks, key=lambda t: -len(t["name"])):
        if re.search(rf"\b{re.escape(t['name'].lower())}\b", lowered):
            return t
    return None


def handle(studio: Studio, req: dict) -> str | None:
    """Do the request; return the reply, or None to leave it open."""
    text = req["text"].lower()
    m = re.search(r"\btempo\s*(?:to\s*)?(\d{2,3}(?:\.\d+)?)", text) or re.search(
        r"(\d{2,3}(?:\.\d+)?)\s*bpm", text)
    if m:
        bpm = float(m.group(1))
        studio.call("execute", {"commands": [{"type": "set_tempo", "bpm": bpm}]})
        return f"Tempo set to {bpm:g} BPM."

    verb = next((v for v in ("unmute", "mute", "louder", "quieter", "softer", "turn up",
                             "turn down") if v in text), None)
    if verb is None:
        return None
    mix = studio.call("get_mix")
    track = find_track(text, req.get("track"), mix["tracks"])
    if track is None:
        names = ", ".join(t["name"] for t in mix["tracks"]) or "none"
        return f"Which track? I could not tell from the request (tracks: {names})."
    if verb in ("mute", "unmute"):
        studio.call("mix", {"tracks": [{"track": track["id"], "mute": verb == "mute"}]})
        return f"{track['name']} {verb}d."
    delta = STEP_DB if verb in ("louder", "turn up") else -STEP_DB
    new = round(track["volume_db"] + delta, 1)
    studio.call("mix", {"tracks": [{"track": track["id"], "volume_db": new}]})
    return f"{track['name']} from {track['volume_db']:g} to {new:g} dB."


def check(studio: Studio) -> int:
    handled = 0
    for req in studio.call("inbox")["requests"]:
        try:
            reply = handle(studio, req)
        except ToolError as e:
            reply = f"Could not do it: {e.message}"
        if reply is None:
            print(f"#{req['id']} left open: {req['text']!r}")
            continue
        studio.call("inbox_done", {"id": req["id"], "reply": reply})
        print(f"#{req['id']} {req['text']!r} -> {reply}")
        handled += 1
    return handled


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--url", default=DEFAULT_URL)
    ap.add_argument("--watch", type=float, metavar="SECONDS", help="keep checking")
    args = ap.parse_args()
    studio = Studio(args.url, name="inbox-example")
    if "inbox" not in studio.tools():
        print("this studio has no agent inbox (update nervess-studio)", file=sys.stderr)
        return 2
    check(studio)
    while args.watch:
        time.sleep(args.watch)
        check(studio)
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except KeyboardInterrupt:
        sys.exit(0)
