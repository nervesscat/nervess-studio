import { describe, expect, it } from "vitest";
import { clock, when } from "./when";

const at = (...a: [number, number, number, number, number, number?]) => new Date(...(a as [number, number, number, number, number])).getTime();

describe("when", () => {
  const now = at(2027, 0, 1, 6, 0);

  it("writes a 24-hour clock", () => {
    expect(clock(at(2027, 0, 1, 14, 5))).toBe("14:05");
    expect(clock(at(2027, 0, 1, 6, 1), true)).toBe("06:01:00");
  });

  it("names the near days by the local calendar, not by hours", () => {
    expect(when(at(2027, 0, 1, 0, 10), { now })).toBe("Today 00:10");
    expect(when(at(2026, 11, 31, 23, 50), { now })).toBe("Yesterday 23:50");
  });

  it("gives the date further back, and the year only when it is another one", () => {
    expect(when(at(2026, 11, 28, 14, 5), { now })).toMatch(/2026.*, 14:05$/);
    expect(when(at(2026, 11, 28, 14, 5), { now: at(2026, 11, 31, 1, 0) })).not.toMatch(/2026/);
  });
});
