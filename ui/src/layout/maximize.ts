// Ctrl+Shift+Enter: the editor area as tall as the window allows (the playlist keeps a strip),
// and again to put it back. Pure but for `toggleMaximizeEditor`.

import type { UiState } from "../store";
import { LIMITS } from "./sizes";

/** Room the playlist keeps above a maximised editor, px (as the splitter leaves it). */
export const PLAYLIST_STRIP = 140;

type EditorLayout = Pick<UiState, "bottomOpen" | "bottomHeight">;

/** The tallest the editor area can be in a centre column `centreH` px tall. */
export function maxEditorHeight(centreH: number): number {
  return Math.round(Math.max(LIMITS.bottomHeight.min, Math.min(LIMITS.bottomHeight.max, centreH - PLAYLIST_STRIP)));
}

/**
 * The editor layout after a toggle, and what to restore next time. Maximised already (open and
 * within a few px of the most): back to `saved` (or the default height); otherwise remember the
 * layout and go tall.
 */
export function maximizeToggle(
  ui: EditorLayout,
  centreH: number,
  saved: EditorLayout | null,
  fallbackHeight: number,
): { patch: EditorLayout; saved: EditorLayout | null } {
  const max = maxEditorHeight(centreH);
  if (ui.bottomOpen && ui.bottomHeight >= max - 4) {
    return { patch: saved ?? { bottomOpen: true, bottomHeight: fallbackHeight }, saved: null };
  }
  return { patch: { bottomOpen: true, bottomHeight: max }, saved: { bottomOpen: ui.bottomOpen, bottomHeight: ui.bottomHeight } };
}

let saved: EditorLayout | null = null;

export function toggleMaximizeEditor(getUi: () => UiState, setUi: (p: Partial<UiState>) => void, fallbackHeight: number) {
  const centreH = document.querySelector<HTMLElement>(".studio-centre")?.clientHeight ?? window.innerHeight - 100;
  const r = maximizeToggle(getUi(), centreH, saved, fallbackHeight);
  saved = r.saved;
  setUi(r.patch);
}
