import { expect, it } from "vitest";
import { noSound, startedSilent } from "./noSound";

it("says why nothing is heard, and that it was asked for when it was", () => {
  expect(noSound({ device: "USB Audio", fallback: null })).toBeNull();
  expect(noSound({ device: null, fallback: "no such device" })).toBe("No sound: no such device");
  const asked = { device: null, fallback: "silent output asked for" };
  expect(noSound(asked)).toBe("No sound: the studio was started without it");
  expect(startedSilent(asked) && !startedSilent({ device: null, fallback: "no such device" })).toBe(true);
});
