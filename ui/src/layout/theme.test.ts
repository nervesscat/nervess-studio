import { describe, expect, it } from "vitest";
import { applyTheme, isThemeId, nextTheme, THEMES } from "./theme";

describe("themes", () => {
  it("cycles through every theme and back", () => {
    let id = THEMES[0].id;
    const seen = new Set([id]);
    for (let i = 0; i < THEMES.length; i++) seen.add((id = nextTheme(id)));
    expect(seen.size).toBe(THEMES.length);
    expect(id).toBe(nextTheme(THEMES[THEMES.length - 1].id));
    expect(isThemeId("ember")).toBe(true);
    expect(isThemeId("neon")).toBe(false);
  });

  it("marks the document root, Graphite as none", () => {
    const root = { dataset: {} as Record<string, string> } as unknown as HTMLElement;
    applyTheme("daylight", root);
    expect(root.dataset.theme).toBe("daylight");
    applyTheme("graphite", root);
    expect(root.dataset.theme).toBeUndefined();
  });
});
