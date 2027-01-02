import { describe, expect, it } from "vitest";
import { wrapWidth } from "./lines";

describe("the lines a device's groups go on", () => {
  const groups = [160, 200, 300, 250, 240, 400, 180, 300];

  it("stays on one line while it fits, or while the rack has room for one line only", () => {
    expect(wrapWidth(groups, 0, 2100, 3)).toBeNull();
    expect(wrapWidth(groups, 0, 1000, 1)).toBeNull();
  });

  it("takes the fewest lines that fit, and the narrowest width for them", () => {
    // 160 + 200 + 300 + 250 = 910 over 240 + 400 + 180 + 300 = 1120.
    expect(wrapWidth(groups, 0, 1300, 3)).toBe(1120);
    expect(wrapWidth(groups, 0, 1000, 3)).toBe(880);
  });

  it("takes all the lines there is room for when none fits, and counts the gaps", () => {
    expect(wrapWidth(groups, 0, 500, 2)).toBe(1120);
    expect(wrapWidth([100, 100, 100], 10, 250, 2)).toBe(210);
  });
});
