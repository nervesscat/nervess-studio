// Window layouts one key away (arrange, edit, mix, focus). Pure: a preset is a UI patch.

import { DEFAULT_UI, type UiState } from "../store";
import { LIMITS } from "./sizes";

export type LayoutPreset = "arrange" | "edit" | "mix" | "focus" | "reset";

const clampHeight = (h: number) => Math.round(Math.min(LIMITS.bottomHeight.max, Math.max(LIMITS.bottomHeight.min, h)));

/**
 * The UI patch for a layout, given the current UI and the window height.
 * - arrange: the playlist gets the window; editors hidden, browser shown.
 * - edit: the piano roll (or rack) tall under the playlist.
 * - mix: the mixer tall under the playlist.
 * - focus: hides both side panes, or shows them again when both are hidden.
 * - reset: the default layout and pane sizes.
 */
export function layoutPatch(preset: LayoutPreset, ui: UiState, windowH: number): Partial<UiState> {
  switch (preset) {
    case "arrange":
      return { bottomOpen: false, browserOpen: true };
    case "edit":
      return {
        bottomOpen: true,
        bottomTab: ui.bottomTab === "mixer" || ui.bottomTab === "input" || ui.bottomTab === "controllers" || ui.bottomTab === "midimon" ? "pianoroll" : ui.bottomTab,
        bottomHeight: clampHeight(Math.max(ui.bottomHeight, windowH * 0.55)),
      };
    case "mix":
      return { bottomOpen: true, bottomTab: "mixer", bottomHeight: clampHeight(Math.max(ui.bottomHeight, windowH * 0.5)) };
    case "focus":
      return ui.browserOpen || ui.logOpen ? { browserOpen: false, logOpen: false } : { browserOpen: true, logOpen: true };
    case "reset": {
      const { workspace, bottomTab, bottomOpen, browserOpen, logOpen, browserWidth, logWidth, bottomHeight } = DEFAULT_UI;
      // The workspace too: what is lit at the bottom is what shows.
      return { workspace, bottomTab, bottomOpen, browserOpen, logOpen, browserWidth, logWidth, bottomHeight };
    }
  }
}
