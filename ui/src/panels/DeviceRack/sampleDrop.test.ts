import { describe, expect, it } from "vitest";
import { padForName, sampleKey, takenPads } from "./sampleDrop";

describe("samples dropped on the rack", () => {
  it("finds the pad a sample's name suggests, like kit folders", () => {
    expect(padForName("909 House Kick")).toBe(1);
    expect(padForName("Snare 2")).toBe(3);
    expect(padForName("Snare 2", new Set([3]))).toBe(5);
    expect(padForName("Open Hat")).toBe(11);
    expect(padForName("HH closed")).toBe(7);
    expect(padForName("Low Tom")).toBe(6);
    expect(padForName("12 Tambourine")).toBe(12);
    expect(padForName("Zap")).toBe(5);
    expect(padForName("Zap", new Set([5, 8]))).toBe(12);
  });

  it("names the data key per device", () => {
    expect(sampleKey({ kind: "synth.sampler", data: {} }, "Pad")).toBe("sample");
    const ds = { kind: "synth.drumsampler", data: { "pad.1": "/a.wav", "pad.3": "" } };
    expect([...takenPads(ds)]).toEqual([1]);
    expect(sampleKey(ds, "Kick")).toBe("pad.1");
    expect(sampleKey(ds, "anything", 9)).toBe("pad.9");
    expect(sampleKey({ kind: "synth.fm4", data: {} }, "Kick")).toBeNull();
  });
});
