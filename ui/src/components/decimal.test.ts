import { describe, expect, it } from "vitest";
import { parseTempo } from "../panels/Transport/tap";
import { decimalPoint, parseDb, parsePan, parseValue, type ScaleParam } from "./scale";

describe("a decimal comma in typed values", () => {
  it("reads as a point between digits, and only when there is no point", () => {
    expect(decimalPoint("-3,5")).toBe("-3.5");
    expect(decimalPoint("1.000,5")).toBe("1.000,5");
    expect(decimalPoint("a,b")).toBe("a,b");
  });
  it("works for dB, params, pan and tempo", () => {
    expect(parseDb("-3,5")).toBe(-3.5);
    expect(parseDb("-3,5 dB")).toBe(-3.5);
    expect(parseValue("2,4k", { min: 20, max: 20000, default: 1000, unit: "hz" } satisfies ScaleParam)).toBe(2400);
    expect(parsePan("L 12,5")).toBe(-0.125);
    expect(parseTempo("128,5")).toBe(128.5);
    expect(parseDb("abc")).toBeNull();
  });
});
