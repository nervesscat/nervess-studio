import { readFileSync } from "node:fs";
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

/** WCAG contrast of two #rrggbb colours. */
function contrast(a: string, b: string): number {
  const light = (hex: string) => {
    const [r, g, bl] = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255).map((v) => (v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4));
    return 0.2126 * r + 0.7152 * g + 0.0722 * bl;
  };
  const [hi, lo] = [light(a), light(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
}

it("quiet text can be read on a panel in every theme", () => {
  const css = readFileSync(new URL("../theme.css", import.meta.url), "utf8");
  const blocks = [...css.matchAll(/:root(?:\[data-theme="(\w+)"\])? \{([^}]*)\}/g)];
  expect(blocks.length).toBe(THEMES.length);
  for (const [, name, body] of blocks) {
    const colour = (v: string) => new RegExp(`--${v}: (#[0-9a-f]{6})`).exec(body)![1];
    for (const text of ["text", "muted", "dim"]) expect(contrast(colour(text), colour("panel")), `${name ?? "graphite"} ${text}`).toBeGreaterThanOrEqual(4.5);
  }
});
