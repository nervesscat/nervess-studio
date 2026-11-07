import { describe, expect, it } from "vitest";
import { cursorLabel, STEPS } from "./StepInput";

describe("step input", () => {
  it("labels the cursor as bar.beat.sixteenth", () => {
    expect(cursorLabel(0)).toBe("1.1.1");
    expect(cursorLabel(1.25)).toBe("1.2.2");
    expect(cursorLabel(4)).toBe("2.1.1");
    expect(cursorLabel(3, 3)).toBe("2.1.1");
  });
  it("offers straight and triplet steps", () => {
    expect(STEPS.map((s) => s.label)).toContain("1/16T");
    expect(STEPS.every((s) => s.value > 0)).toBe(true);
  });
});
