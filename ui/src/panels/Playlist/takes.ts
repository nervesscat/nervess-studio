// The context menu of a clip with takes (passes of a loop recording).

import type { Clip, Command } from "../../api/types";
import { SEPARATOR, type MenuEntry, type MenuItem } from "../../overlays/ContextMenu/menu";
import { useStudio } from "../../store";

const run = (cmd: Command) => void useStudio.getState().run(cmd);

/** Whether a clip's take lanes are open in the playlist, and opening / closing them. */
export interface LanesToggle {
  shown: boolean;
  toggle: () => void;
}

/**
 * The clip's takes to pick from (`select_take`), deleting the playing one (`remove_take`) and,
 * given `lanes`, showing its take lanes (for swipe comping).
 */
export function takeEntries(clip: Clip, lanes?: LanesToggle): MenuEntry[] {
  const takes = clip.takes ?? [];
  const active = takes.find((t) => t.id === clip.active_take);
  return [
    { label: `Takes · ${clip.name || "clip"}`, disabled: true },
    ...takes.map(
      (t, i): MenuItem => ({
        label: t.name || `Take ${i + 1}`,
        keys: String(i + 1),
        checked: t.id === clip.active_take,
        run: () => t.id !== clip.active_take && run({ type: "select_take", clip: clip.id, take: t.id }),
      }),
    ),
    SEPARATOR,
    ...(lanes ? [{ label: lanes.shown ? "Hide take lanes" : "Show take lanes", checked: lanes.shown, run: lanes.toggle }] : []),
    {
      label: `Delete take${active ? `: ${active.name || "active"}` : ""}`,
      disabled: !active,
      danger: true,
      run: () => active && run({ type: "remove_take", clip: clip.id, take: active.id }),
    },
  ];
}

/** A plain right-click on a clip with takes: its takes, or delete the clip(s) as before. */
export function takeMenu(clip: Clip, clipCount: number, removeClips: () => void, lanes?: LanesToggle): MenuEntry[] {
  return [
    ...takeEntries(clip, lanes),
    { label: clipCount > 1 ? `Delete ${clipCount} clips` : "Delete clip", danger: true, run: removeClips },
  ];
}
