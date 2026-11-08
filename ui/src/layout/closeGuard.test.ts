import { describe, expect, it } from "vitest";
import { shouldWarnBeforeClose } from "./closeGuard";

describe("shouldWarnBeforeClose", () => {
  it("warns only for unsaved changes with autosave off", () => {
    expect(shouldWarnBeforeClose(true, false)).toBe(true);
  });

  it("stays quiet when autosave will keep the work", () => {
    expect(shouldWarnBeforeClose(true, true)).toBe(false);
  });

  it("stays quiet when nothing is unsaved", () => {
    expect(shouldWarnBeforeClose(false, false)).toBe(false);
  });

  it("stays quiet until the setting is known", () => {
    expect(shouldWarnBeforeClose(true, null)).toBe(false);
  });
});
