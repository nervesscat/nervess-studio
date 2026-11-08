import { describe, expect, it } from "vitest";
import { deviceLabel, diskLevel, formatBuffer, formatBytes, formatRate, saveState } from "./format";

describe("status bar formats", () => {
  it("reads sample rates and buffers", () => {
    expect(formatRate(48000)).toBe("48 kHz");
    expect(formatRate(44100)).toBe("44.1 kHz");
    expect(formatBuffer(256, 48000)).toBe("256 smp · 5.3 ms");
    expect(formatBuffer(0, 48000)).toBe("—");
  });

  it("reads sizes in binary units", () => {
    expect(formatBytes(512)).toBe("512 B");
    expect(formatBytes(1536)).toBe("1.5 KB");
    expect(formatBytes(820 * 1024 ** 2)).toBe("820 MB");
    expect(formatBytes(12.4 * 1024 ** 3)).toBe("12.4 GB");
  });

  it("warns on a nearly full drive", () => {
    expect(diskLevel({ path: "/", free_bytes: 50 * 1024 ** 3, total_bytes: 500 * 1024 ** 3 })).toBe("ok");
    expect(diskLevel({ path: "/", free_bytes: 1024 ** 3, total_bytes: 500 * 1024 ** 3 })).toBe("low");
    expect(diskLevel({ path: "/", free_bytes: 10 * 1024 ** 3, total_bytes: 1000 * 1024 ** 3 })).toBe("low");
    expect(diskLevel({ path: "/", free_bytes: null, total_bytes: null })).toBe("unknown");
  });

  it("tells saved, unsaved and never saved apart", () => {
    expect(saveState({ path: "/a.nervess", dirty: false })).toBe("saved");
    expect(saveState({ path: "/a.nervess", dirty: true })).toBe("unsaved");
    expect(saveState({ path: null, dirty: true })).toBe("never");
    expect(saveState(undefined)).toBe("never");
  });
});

describe("output device list", () => {
  it("labels the system default", () => {
    const d = { name: "Speakers", default: true, sample_rates: [48000], default_sample_rate: 48000, buffer_range: null };
    expect(deviceLabel(d)).toBe("Speakers (system default)");
    expect(deviceLabel({ ...d, name: "USB DAC", default: false })).toBe("USB DAC");
  });
});
