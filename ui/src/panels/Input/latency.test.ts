import { describe, expect, it } from "vitest";
import { latencyText } from "./latency";

describe("latencyText", () => {
  it("shows what each device reports, and ? where it reports nothing", () => {
    expect(latencyText({ input_ms: 10.66, output_ms: 5.25, compensation_ms: 15.91 })).toBe("devices: in 10.7 · out 5.3 ms");
    expect(latencyText({ input_ms: null, output_ms: 5.25, compensation_ms: 5.25 })).toBe("devices: in ? · out 5.3 ms");
  });

  it("is empty while no device has reported anything", () => {
    expect(latencyText({ input_ms: null, output_ms: null, compensation_ms: 0 })).toBe("");
    expect(latencyText(undefined)).toBe("");
  });
});
