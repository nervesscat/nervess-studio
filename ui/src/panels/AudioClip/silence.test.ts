import { describe, expect, it } from "vitest";
import { DEFAULT_THRESHOLD_DB, stripRequest, tidyThreshold } from "./silence";

describe("strip silence", () => {
  it("asks for the clip at the threshold, kept in the tool's range", () => {
    expect(stripRequest(3, DEFAULT_THRESHOLD_DB)).toEqual({ clip: 3, threshold_db: -48 });
    expect(stripRequest(3, -40.26)).toEqual({ clip: 3, threshold_db: -40.5 });
    expect(tidyThreshold(6)).toBe(0);
    expect(tidyThreshold(-200)).toBe(-144);
    expect(tidyThreshold(NaN)).toBe(-48);
  });
});
