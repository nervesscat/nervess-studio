import { afterEach, describe, expect, it, vi } from "vitest";

const audio = vi.fn();
vi.mock("./client", () => ({ api: { audio: () => audio() } }));
const { publishAudio, subscribeAudio } = await import("./audioPoll");

const info = { device: null, sample_rate: 48000, channels: 2, fallback: null, cpu_load: 0.1, xruns: 0, stalled: false, block_frames: 256, buffer_size: null };

describe("shared audio poll", () => {
  afterEach(() => vi.useRealTimers());

  it("asks once per tick however many read it, and stops with the last reader", async () => {
    vi.useFakeTimers();
    audio.mockResolvedValue(info);
    const a = vi.fn();
    const b = vi.fn();
    const offA = subscribeAudio(a, 1000);
    const offB = subscribeAudio(b, 1000);
    audio.mockClear();
    await vi.advanceTimersByTimeAsync(1000);
    expect(audio).toHaveBeenCalledTimes(1);
    expect(a).toHaveBeenCalledWith(info);
    expect(b).toHaveBeenCalledWith(info);
    offA();
    offB();
    audio.mockClear();
    await vi.advanceTimersByTimeAsync(3000);
    expect(audio).not.toHaveBeenCalled();
  });

  it("hands a reopen's answer to every reader", () => {
    const a = vi.fn();
    audio.mockResolvedValue(info);
    const off = subscribeAudio(a, 1000);
    publishAudio({ ...info, xruns: 3 });
    expect(a).toHaveBeenCalledWith(expect.objectContaining({ xruns: 3 }));
    off();
  });
});
