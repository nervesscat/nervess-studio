import { expect, it } from "vitest";
import { soundName } from "./soundName";

it("names a stored sound as it was named, whatever it is stored as", () => {
  expect(soundName("/data/samples/101 Bassline 120 BPM Em-85ba00eea5af0028.flac")).toBe("101 Bassline 120 BPM Em");
  expect(soundName("C:\\samples\\Kick 01.wav")).toBe("Kick 01");
  expect(soundName("loop-120.wav")).toBe("loop-120");
});
