import { describe, expect, it } from "vitest";
import type { AudioInfo } from "../../api/types";
import { cpuBand, describeAudio, formatCpu, smoothLoad } from "./cpu";

const info: AudioInfo = { device: "Built-in", sample_rate: 48000, channels: 2, fallback: null, cpu_load: 0.3, xruns: 1, stalled: false, block_frames: 256, buffer_size: null };

describe("transport CPU gauge", () => {
  it("bands the load", () => {
    expect(cpuBand(0.2)).toBe("ok");
    expect(cpuBand(0.75)).toBe("warn");
    expect(cpuBand(0.95)).toBe("hot");
    expect(cpuBand(NaN)).toBe("hot");
  });
  it("rises at once and falls slowly, ignoring junk", () => {
    expect(smoothLoad(0.2, 0.8)).toBe(0.8);
    const down = smoothLoad(0.8, 0.2);
    expect(down).toBeGreaterThan(0.2);
    expect(down).toBeLessThan(0.8);
    expect(smoothLoad(0.5, NaN)).toBe(0.5);
    expect(smoothLoad(0.5, -1)).toBe(0.5);
  });
  it("formats and clamps", () => {
    expect(formatCpu(0.374)).toBe("37%");
    expect(formatCpu(50)).toBe("999%");
    expect(formatCpu(NaN)).toBe("—");
  });
  it("describes the device, the silent clock and dropouts", () => {
    expect(describeAudio(info, 0.3)).toContain("Built-in, 48.0 kHz, 2 ch");
    expect(describeAudio(info, 0.3)).toContain("1 dropout since");
    expect(describeAudio(info, 0.3)).not.toContain("normal priority");
    const normal = { realtime: false, policy: "other", priority: 0, via: "none", error: "no rtkit" };
    expect(describeAudio({ ...info, realtime: normal }, 0.3)).toContain("normal priority");
    const fifo = { realtime: true, policy: "fifo", priority: 70, via: "direct" };
    expect(describeAudio({ ...info, realtime: fifo }, 0.3)).not.toContain("normal priority");
    const late = { ...fifo, workers: [fifo, normal, { ...normal, via: "unknown" }] };
    expect(describeAudio({ ...info, realtime: late }, 0.3)).toContain("1 render worker runs at normal priority");
    expect(describeAudio({ ...info, realtime: { ...fifo, workers: [fifo] } }, 0.3)).not.toContain("render worker");
    expect(describeAudio(info, 0.3)).not.toContain("ms out");
    expect(describeAudio({ ...info, output_latency_ms: 10.66 }, 0.3)).toContain("2 ch, 10.7 ms out");
    expect(describeAudio({ ...info, host: "jack" }, 0.3)).toContain("Built-in via JACK, 48.0 kHz");
    const silent = describeAudio({ ...info, device: null, fallback: "no device", xruns: 0, stalled: true }, 0);
    expect(silent).toContain("Silent clock (no audio device: no device)");
    expect(silent).toContain("0 dropouts");
    expect(silent).toContain("reopening");
    expect(describeAudio(null, 0)).toContain("not reachable");
  });
  it("says how much delay compensation holds the audio back", () => {
    expect(describeAudio({ ...info, latency_frames: 96 }, 0)).toContain("Delay compensation: 2.0 ms (96 samples)");
    expect(describeAudio({ ...info, latency_frames: 0 }, 0)).not.toContain("Delay compensation");
  });
});
