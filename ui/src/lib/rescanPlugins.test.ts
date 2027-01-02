import { expect, it } from "vitest";
import { rescanText } from "./rescanPlugins";

it("says what a look for plugins found", () => {
  expect(rescanText([])).toBe("No new plugins found.");
  expect(rescanText(["Vital"])).toBe("Found Vital.");
  expect(rescanText(["Vital", "Surge XT"])).toBe("Found 2 new plugins: Vital, Surge XT.");
});
