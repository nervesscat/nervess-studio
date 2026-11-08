import { describe, expect, it } from "vitest";
import { describeRoute, MTC_OPTIONS, PLAIN_ROUTE } from "./MidiSync";

describe("describeRoute", () => {
  it("says nothing for the plain route", () => {
    expect(describeRoute(PLAIN_ROUTE)).toBe("");
    expect(describeRoute(undefined)).toBe("");
  });
  it("offers the MTC rates the API takes, and off", () => {
    expect(MTC_OPTIONS.map((o) => o.value)).toEqual(["", "24", "25", "29.97", "30"]);
  });
  it("names each change", () => {
    expect(describeRoute({ channels: [2], block: ["pitch_bend"], channel: 1, transpose: -12, thru: "Juno" })).toBe("ch 2 only · → ch 1 · −12 st · no pitch bend · thru Juno");
    expect(describeRoute({ ...PLAIN_ROUTE, transpose: 7 })).toBe("+7 st");
  });
});
