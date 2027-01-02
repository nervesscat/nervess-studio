// The context menu of a clip with takes (passes of a loop recording).

import type { Clip, Command, Id, Take } from "../../api/types";
import { SEPARATOR, type MenuEntry, type MenuItem } from "../../overlays/ContextMenu/menu";
import { askText } from "../../overlays/questions";
import { useStudio } from "../../store";

const run = (cmd: Command) => void useStudio.getState().run(cmd);

/** Asks for a take's name (`rename_take`). */
export async function renameTake(clip: Clip, take: Take) {
  const name = (await askText("Take name", take.name, "Rename"))?.trim();
  if (name && name !== take.name) run({ type: "rename_take", clip: clip.id, take: take.id, name });
}

const keepOnly = (clip: Clip): MenuItem => ({ label: "Keep only what plays", run: () => run({ type: "flatten_takes", clip: clip.id }) });

/** The menu of one take, on its lane or its name. */
export function laneMenu(clip: Clip, take: Take): MenuEntry[] {
  return [
    { label: `Play ${take.name} whole`, checked: take.id === clip.active_take, run: () => take.id !== clip.active_take && run({ type: "select_take", clip: clip.id, take: take.id }) },
    { label: "Rename take…", run: () => void renameTake(clip, take) },
    SEPARATOR,
    keepOnly(clip),
    { label: `Delete take: ${take.name}`, danger: true, run: () => run({ type: "remove_take", clip: clip.id, take: take.id }) },
  ];
}

/** Whether a clip's take lanes are open in the playlist, and opening / closing them. */
export interface LanesToggle {
  shown: boolean;
  toggle: () => void;
}

/**
 * The clip's takes to pick from (`select_take`), renaming or deleting the playing one, dropping
 * the others (`flatten_takes`) and, given `lanes`, showing its take lanes (for swipe comping).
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
    ...(lanes ? [{ label: "Show take lanes", checked: lanes.shown, run: lanes.toggle }] : []),
    { label: "Rename take…", disabled: !active, run: () => active && void renameTake(clip, active) },
    keepOnly(clip),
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

/**
 * The take lanes open after toggling them on the selected clips: those of them with takes open
 * if any of them was closed, else they all close. Other clips keep their lanes.
 */
export function toggleSelectedLanes(open: readonly Id[], clips: readonly Clip[], selected: readonly Id[]): Id[] {
  const withTakes = clips.filter((c) => selected.includes(c.id) && (c.takes?.length ?? 0) > 0).map((c) => c.id);
  if (withTakes.length === 0) return [...open];
  if (withTakes.some((id) => !open.includes(id))) return [...open, ...withTakes.filter((id) => !open.includes(id))];
  return open.filter((id) => !withTakes.includes(id));
}

/** The clips a recording made or gave a new take to, given how many takes each had when it began. */
export const recordedClips = (before: ReadonlyMap<Id, number>, clips: readonly Clip[]): Clip[] =>
  clips.filter((c) => !before.has(c.id) || (c.takes?.length ?? 0) > before.get(c.id)!);
