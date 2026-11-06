import { describe, expect, it } from "vitest";
import { maxEditorHeight, maximizeToggle } from "./maximize";

describe("maximise the editor area", () => {
  it("goes as tall as the centre allows, then back to where it was", () => {
    const first = maximizeToggle({ bottomOpen: true, bottomHeight: 300 }, 700, null, 300);
    expect(first.patch).toEqual({ bottomOpen: true, bottomHeight: maxEditorHeight(700) });
    const back = maximizeToggle(first.patch, 700, first.saved, 300);
    expect(back.patch).toEqual({ bottomOpen: true, bottomHeight: 300 });
  });
  it("opens a hidden editor area, and restores it hidden", () => {
    const first = maximizeToggle({ bottomOpen: false, bottomHeight: 250 }, 700, null, 300);
    expect(first.patch.bottomOpen).toBe(true);
    expect(maximizeToggle(first.patch, 700, first.saved, 300).patch).toEqual({ bottomOpen: false, bottomHeight: 250 });
  });
  it("stays inside the pane limits", () => {
    expect(maxEditorHeight(3000)).toBe(900);
    expect(maxEditorHeight(200)).toBe(120);
  });
});
