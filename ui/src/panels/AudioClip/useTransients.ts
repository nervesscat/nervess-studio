// The clip's transients while the editor's Transients toggle is on: fetched from the server
// (detect_transients changes nothing), again whenever the clip's content, place or the tempo
// changes, or the sensitivity moves. A failure goes to the studio's error toast.

import { useEffect, useState } from "react";
import { audioTool } from "../../api/audioTools";
import type { Clip } from "../../api/types";
import { useStudio } from "../../store";
import { hitsKey, parseHits, transientRequest, type Hit } from "./transients";

export function useTransients(clip: Clip, on: boolean, sensitivity: number, bpm: number): Hit[] | null {
  const [hits, setHits] = useState<Hit[] | null>(null);
  const key = `${hitsKey(clip)}|${bpm}`;
  useEffect(() => {
    if (!on) {
      setHits(null);
      return;
    }
    let live = true;
    const { start, length } = clip;
    audioTool("detect_transients", transientRequest(clip.id, sensitivity)).then(
      (r) => live && setHits(parseHits(r, start, length)),
      (e) => {
        if (!live) return;
        setHits([]);
        useStudio.getState().setError(e instanceof Error ? e.message : String(e));
      },
    );
    return () => {
      live = false;
    };
    // `key` covers the clip's fields.
  }, [on, key, sensitivity]);
  return hits;
}
