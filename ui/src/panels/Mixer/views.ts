// Which kinds of strip the mixer shows (remembered per browser).

import type { Track } from "../../api/types";

export interface MixerView {
  /** Instrument and audio tracks. */
  tracks: boolean;
  groups: boolean;
  returns: boolean;
  vcas: boolean;
}

export const VIEW_KEY = "nervess.mixer.view";
export const ALL_VIEW: MixerView = { tracks: true, groups: true, returns: true, vcas: true };

type KeyValue = Pick<Storage, "getItem" | "setItem">;
const store = (): KeyValue | undefined => {
  try {
    return globalThis.localStorage;
  } catch {
    return undefined;
  }
};

/** The saved view; everything shown when nothing (or nothing readable) is stored. */
export function loadView(s: KeyValue | undefined = store()): MixerView {
  try {
    const v = JSON.parse(s?.getItem(VIEW_KEY) ?? "null") as Partial<MixerView> | null;
    if (!v || typeof v !== "object") return { ...ALL_VIEW };
    return { tracks: v.tracks !== false, groups: v.groups !== false, returns: v.returns !== false, vcas: v.vcas !== false };
  } catch {
    return { ...ALL_VIEW };
  }
}

export function saveView(v: MixerView, s: KeyValue | undefined = store()): void {
  try {
    s?.setItem(VIEW_KEY, JSON.stringify(v));
  } catch {
    // Blocked storage: the view just is not remembered.
  }
}

/** The tracks a view shows. */
export function viewTracks(tracks: readonly Track[], v: MixerView): Track[] {
  return tracks.filter((t) => (t.kind === "group" ? v.groups : t.kind === "return" ? v.returns : v.tracks));
}

/** How many strips of each kind a view hides (for the header's tooltip). */
export function hiddenCount(tracks: readonly Track[], vcas: number, v: MixerView): number {
  return tracks.length - viewTracks(tracks, v).length + (v.vcas ? 0 : vcas);
}
