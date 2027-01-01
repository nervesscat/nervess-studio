// The desktop app's native menus (src-tauri) send `nervess:menu` events naming a shortcut by
// its label ("Mixer", "Save as…"), so a menu item does exactly what its key does. Any
// registered shortcut answers, a panel's too ("Mute selected track"), and a few menu actions
// that have no key are defined here.

import type { TrackKind } from "./api/types";
import type { Shortcut } from "./shortcuts";
import { useStudio } from "./store";
import { askConfirm } from "./overlays/questions";
import { deleteTrackAsk } from "./lib/deleteTrack";

export const MENU_EVENT = "nervess:menu";

const st = () => useStudio.getState();

async function addTrack(kind: TrackKind) {
  const s = st();
  const at = s.project ? s.project.tracks.findIndex((t) => t.id === s.selectedTrack) : -1;
  const created = await s.run({ type: "add_track", name: "", kind, color: null, index: at >= 0 ? at + 1 : null });
  const id = created[0]?.[0];
  if (id !== undefined) st().select({ selectedTrack: id });
}

/** Menu items with no key: the native menu names them by these labels. */
export const MENU_ACTIONS: Pick<Shortcut, "label" | "run">[] = [
  { label: "Add track: Instrument", run: () => void addTrack("instrument") },
  { label: "Add track: Audio", run: () => void addTrack("audio") },
  { label: "Add track: Return bus", run: () => void addTrack("return") },
  { label: "Add track: Group", run: () => void addTrack("group") },
  {
    label: "Delete the selected track…",
    run: async () => {
      const s = st();
      const track = s.project?.tracks.find((t) => t.id === s.selectedTrack);
      if (!track) return;
      const { text, hint } = deleteTrackAsk(track);
      if (await askConfirm(text, "Delete", { hint, danger: true })) void s.run({ type: "remove_track", track: track.id });
    },
  },
];

/** Listens for menu events and runs the matching shortcut or action; returns the uninstall. */
export function installDesktopMenu(shortcuts: () => Pick<Shortcut, "label" | "run">[], target: EventTarget = window): () => void {
  const onMenu = (e: Event) => {
    const label = (e as CustomEvent<unknown>).detail;
    // The innermost registration wins a shared label, as a key press would.
    const s = [...shortcuts()].reverse().find((d) => d.label === label) ?? MENU_ACTIONS.find((a) => a.label === label);
    if (!s) return;
    const key = typeof KeyboardEvent === "undefined" ? new Event("keydown") : new KeyboardEvent("keydown");
    s.run(key as KeyboardEvent);
  };
  target.addEventListener(MENU_EVENT, onMenu);
  return () => target.removeEventListener(MENU_EVENT, onMenu);
}
