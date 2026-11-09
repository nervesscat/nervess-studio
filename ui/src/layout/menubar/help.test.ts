import { existsSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it, vi } from "vitest";
import { isItem, type MenuItem } from "../../overlays/ContextMenu/menu";
import { HELP_LINKS, helpEntries, manualUrl, MANUAL_BASE } from "./help";
import { buildMenus, type MenuActions, type MenuState } from "./model";

const manualDir = fileURLToPath(new URL("../../../../docs/manual/", import.meta.url));

const state: MenuState = {
  playing: false,
  loop: false,
  metronome: false,
  recording: false,
  browserOpen: true,
  logOpen: false,
  bottomOpen: true,
  bottomTab: "mixer",
  hasProject: true,
  hasTrack: false,
  dirty: false,
  recent: [],
};
// Only the Help actions matter here; the rest stay unset as the menu never runs them.
const base = {} as MenuActions;
const helpItems = (actions: MenuActions) =>
  buildMenus([], state, actions)
    .find((m) => m.id === "help")!
    .items.filter(isItem) as MenuItem[];

describe("help links", () => {
  it("every linked manual page exists", () => {
    for (const l of HELP_LINKS) expect(existsSync(manualDir + l.page), l.page).toBe(true);
  });

  it("points at the GitHub-hosted manual", () => {
    expect(manualUrl("shortcuts.md")).toBe("https://github.com/nervesscat/nervess-studio/blob/main/docs/manual/shortcuts.md");
    for (const e of helpEntries()) {
      expect(e.act.do).toBe("open");
      if (e.act.do === "open") expect(e.act.url.startsWith(MANUAL_BASE)).toBe(true);
    }
    expect(new Set(HELP_LINKS.map((l) => l.id)).size).toBe(HELP_LINKS.length);
  });

  it("the Help menu lists the manual pages and About, and opens a page's address", () => {
    const openUrl = vi.fn();
    const about = vi.fn();
    const items = helpItems({ ...base, openUrl, about });
    const labels = items.map((i) => i.label);
    for (const l of HELP_LINKS) expect(labels).toContain(l.label);
    items.find((i) => i.label === "Getting started")!.run!();
    expect(openUrl).toHaveBeenCalledWith(manualUrl("getting-started.md"));
    items.find((i) => i.label === "About nervess studio")!.run!();
    expect(about).toHaveBeenCalled();
    // Without the actions (another host), the menu is as before.
    expect(helpItems(base).map((i) => i.label)).not.toContain("Getting started");
  });
});
