// The track's context menu, the same wherever a track is right-clicked: the playlist's header and
// the mixer's strip.

import { toast } from "../../overlays/toasts";
import type { MouseEvent } from "react";
import { api } from "../../api/client";
import type { Track } from "../../api/types";
import { openContextMenu } from "../../overlays/ContextMenu";
import type { MenuEntry } from "../../overlays/ContextMenu/menu";
import { askConfirm, askText } from "../../overlays/questions";
import { keyHint } from "../../shortcuts/tip";
import { useStudio } from "../../store";
import { colorByType } from "./colors";
import { trackMenu } from "./menus";
import { formatDelay, MAX_DELAY_MS, parseDelay } from "../../lib/trackDelay";

export interface TrackMenuPlace {
  /** Starts the inline rename. */
  rename: () => void;
  /** Freezes or unfreezes, showing that it works (default: just does it). */
  freeze?: (on: boolean) => void;
  /** Tracks stand side by side here (the mixer): moves are left and right. */
  across?: boolean;
}

export async function openTrackMenu(e: MouseEvent, track: Track, place: TrackMenuPlace) {
  if ((e.target as HTMLElement).closest("input")) return;
  e.preventDefault();
  const { clientX, clientY } = e;
  const presets = await api.trackPresets.list().then((l) => l.map((p) => p.name)).catch((): string[] => []);
  openContextMenu(clientX, clientY, trackMenuOf(track, place, presets));
}

/** The track's menu, with what its items do. */
export function trackMenuOf(track: Track, place: TrackMenuPlace, presets: readonly string[] = []): MenuEntry[] {
  const st = useStudio.getState;
  const tracks = () => st().project?.tracks ?? [];
  const index = tracks().findIndex((t) => t.id === track.id);
  const fail = (err: unknown) => st().setError(err instanceof Error ? err.message : String(err));
  return trackMenu(track, index, tracks().length, {
    run: (...c) => void st().run(...c),
    rename: place.rename,
    across: place.across,
    duplicate: async () => {
      const id = (await st().run({ type: "duplicate_track", track: track.id, name: null }))[0]?.[0];
      if (id !== undefined) st().select({ selectedTrack: id, selectedClips: [], selectedClip: null });
    },
    duplicateKeys: keyHint("Duplicate the selected track (devices, clips and mixer)", "playlist") ?? undefined,
    openDevice: (device) => {
      st().select({ selectedTrack: track.id, selectedDevice: device });
      st().setUi({ bottomOpen: true, bottomTab: "rack" });
    },
    confirm: (message, action, hint) => askConfirm(message, action, { hint, danger: true }),
    freeze: place.freeze ?? ((on) => void st().freezeTrack(track.id, on)),
    delay: async () => {
      let ms: number | null = null;
      await askText(`Delay of “${track.name}”`, formatDelay(track.bus.delay_ms ?? 0), "Set", `Plays it later, or earlier with a minus: up to ${MAX_DELAY_MS} ms`, (text) => {
        ms = parseDelay(text);
        if (ms === null) throw new Error("Type milliseconds, such as 12 or -5");
      });
      if (ms !== null && ms !== (track.bus.delay_ms ?? 0)) void st().run({ type: "set_track_delay", track: track.id, delay_ms: ms });
    },
    noteSolo: () => st().note("solo_listen", { track: track.id }),
    colorAll: () => {
      const cmds = colorByType(tracks());
      if (cmds.length) void st().run(...cmds);
    },
    savePreset: async (keepClips) => {
      const name = (await askText(keepClips ? "Track template name" : "Track preset name", track.name, "Save"))?.trim();
      if (name)
        void api.trackPresets
          .save({ track: track.id, name, keep_clips: keepClips })
          .then(() => toast(`Saved “${name}”: add it from any track's menu`, "success"))
          .catch(fail);
    },
    presets,
    addPreset: (name) => void api.trackPresets.add(name, index + 1).catch(fail),
  });
}
