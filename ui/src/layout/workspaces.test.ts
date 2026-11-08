import { beforeEach, describe, expect, it } from "vitest";
import { DEFAULT_UI } from "../store";
import { defaultLayout, loadWorkspaces, MAX_PROJECTS, pickLayout, projectKey, saveWorkspaces, switchTo, type ProjectWorkspaces } from "./workspaces";

const ui = pickLayout(DEFAULT_UI);

describe("workspaces", () => {
  it("start as their names say", () => {
    expect(defaultLayout("arrange", ui, 900)).toMatchObject({ bottomOpen: false, browserOpen: true });
    expect(defaultLayout("edit", ui, 1000)).toMatchObject({ bottomOpen: true, bottomTab: "pianoroll", bottomHeight: 550 });
    expect(defaultLayout("mix", ui, 1000)).toMatchObject({ bottomTab: "mixer", browserOpen: false, logOpen: false });
    expect(defaultLayout("sound", ui, 1000)).toMatchObject({ bottomTab: "rack", browserOpen: true });
    // Within the pane limits on a huge screen.
    expect(defaultLayout("mix", ui, 4000).bottomHeight).toBe(900);
  });

  it("keep the layout each was left in", () => {
    let ws: ProjectWorkspaces = { active: "arrange", layouts: {} };
    const tweaked = { ...ui, browserWidth: 333, bottomOpen: false };
    const toMix = switchTo(ws, tweaked, "mix", 1000);
    ws = toMix.ws;
    expect(toMix.layout.bottomTab).toBe("mixer");
    // In the mix: a taller mixer.
    const back = switchTo(ws, { ...toMix.layout, bottomHeight: 777 }, "arrange", 1000);
    expect(back.layout).toEqual(tweaked);
    const again = switchTo(back.ws, back.layout, "mix", 1000);
    expect(again.layout.bottomHeight).toBe(777);
  });

  it("start over when the one showing is asked for again", () => {
    const ws: ProjectWorkspaces = { active: "mix", layouts: { mix: { ...ui, bottomTab: "mixer", bottomHeight: 200 } } };
    expect(switchTo(ws, ws.layouts.mix!, "mix", 1000).layout.bottomHeight).toBe(600);
  });

  describe("storage", () => {
    beforeEach(() => {
      const mem = new Map<string, string>();
      globalThis.localStorage = {
        getItem: (k: string) => mem.get(k) ?? null,
        setItem: (k: string, v: string) => void mem.set(k, v),
        removeItem: (k: string) => void mem.delete(k),
        clear: () => mem.clear(),
        key: () => null,
        length: 0,
      } as Storage;
    });

    it("is per project, and unsaved songs share one slot", () => {
      saveWorkspaces("/a.nervess", { active: "mix", layouts: {} });
      saveWorkspaces(projectKey(null), { active: "edit", layouts: {} });
      expect(loadWorkspaces("/a.nervess")?.active).toBe("mix");
      expect(loadWorkspaces(projectKey(undefined))?.active).toBe("edit");
      expect(loadWorkspaces("/b.nervess")).toBeNull();
    });

    it("keeps the most recent projects only", () => {
      for (let i = 0; i <= MAX_PROJECTS; i++) saveWorkspaces(`/p${i}`, { active: "arrange", layouts: {} });
      expect(loadWorkspaces("/p0")).toBeNull();
      expect(loadWorkspaces(`/p${MAX_PROJECTS}`)).not.toBeNull();
    });
  });
});
