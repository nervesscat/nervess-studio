import { expect, it } from "vitest";
import { wrapTab } from "./DialogClose";

it("Tab goes round in a dialog, and is left alone between its ends", () => {
  const stops = ["close", "name", "save"];
  expect(wrapTab(stops, "save", false)).toBe("close");
  expect(wrapTab(stops, "close", true)).toBe("save");
  expect(wrapTab(stops, "name", false)).toBeNull();
  expect(wrapTab(stops, "name", true)).toBeNull();
  // The dialog itself has the focus: back goes to its last control, on to its first by itself.
  expect(wrapTab(stops, null, true)).toBe("save");
  expect(wrapTab([], null, false)).toBeNull();
});
