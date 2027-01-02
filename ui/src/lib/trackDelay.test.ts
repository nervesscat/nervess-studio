import { expect, it } from "vitest";
import { formatDelay, parseDelay } from "./trackDelay";

it("writes and reads a track's delay", () => {
  expect([12, -3.5, 0].map(formatDelay)).toEqual(["+12 ms", "−3.5 ms", "0 ms"]);
  expect(["12", "-3,5 ms", "−3.5 ms", "+ 7ms", "500", "0"].map(parseDelay)).toEqual([12, -3.5, -3.5, 7, 100, 0]);
  expect(["", "soon", "1 s"].map(parseDelay)).toEqual([null, null, null]);
});
