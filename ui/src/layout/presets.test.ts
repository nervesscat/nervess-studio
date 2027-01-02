import { describe, expect, it } from "vitest";
import { DEFAULT_UI } from "../store";
import { layoutPatch } from "./presets";

describe("layout presets", () => {
  const ui = { ...DEFAULT_UI, bottomTab: "mixer" as const, bottomHeight: 200 };
  it("arrange hides the editors", () => {
    expect(layoutPatch("arrange", ui, 900)).toMatchObject({ bottomOpen: false });
  });
  it("edit and mix make the editor area tall, within limits", () => {
    expect(layoutPatch("edit", ui, 1000)).toEqual({ bottomOpen: true, bottomTab: "pianoroll", bottomHeight: 550 });
    expect(layoutPatch("mix", ui, 3000)).toMatchObject({ bottomTab: "mixer", bottomHeight: 900 });
    expect(layoutPatch("mix", { ...ui, bottomHeight: 700 }, 800).bottomHeight).toBe(700);
  });
  it("focus toggles both side panes", () => {
    expect(layoutPatch("focus", ui, 900)).toEqual({ browserOpen: false, logOpen: false });
    expect(layoutPatch("focus", { ...ui, browserOpen: false, logOpen: false }, 900)).toEqual({ browserOpen: true, logOpen: true });
  });
  it("reset restores the default sizes", () => {
    expect(layoutPatch("reset", { ...ui, workspace: "sound" }, 900)).toMatchObject({ workspace: DEFAULT_UI.workspace, bottomTab: DEFAULT_UI.bottomTab, bottomHeight: DEFAULT_UI.bottomHeight });
  });
});
