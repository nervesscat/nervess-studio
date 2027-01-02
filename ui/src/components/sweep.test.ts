import { expect, it } from "vitest";
import { between, sweepCommand } from "./sweep";

it("sets a track's button rather than toggling it", () => {
  expect(sweepCommand("mute", 3, true)).toEqual({ type: "set_track_mute", track: 3, mute: true });
  expect(sweepCommand("armed", 3, false)).toEqual({ type: "set_track_armed", track: 3, armed: false });
});

it("misses no button on a quick drag", () => {
  const ps = between(0, 0, 0, 100);
  expect(ps.at(-1)).toEqual([0, 100]);
  expect(Math.max(...ps.map(([, y], i) => y - (ps[i - 1]?.[1] ?? 0)))).toBeLessThanOrEqual(8);
});
