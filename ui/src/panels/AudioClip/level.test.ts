import { describe, expect, it } from "vitest";
import { DEFAULT_LEVEL_DB, levelRequest, tidyLevel } from "./level";

describe("level clip", () => {
  it("asks for the clip at the target, kept in the tool's range", () => {
    expect(levelRequest(3, DEFAULT_LEVEL_DB)).toEqual({ clip: 3, target_db: -20 });
    expect(levelRequest(3, -18.26)).toEqual({ clip: 3, target_db: -18.5 });
    expect(tidyLevel(6)).toBe(0);
    expect(tidyLevel(-90)).toBe(-60);
    expect(tidyLevel(NaN)).toBe(-20);
  });
});
