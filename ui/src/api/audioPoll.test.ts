import { afterEach, describe, expect, it, vi } from "vitest";

const audio = vi.fn();
vi.mock("./client", () => ({ api: { audio: () => audio() } }));
const { publishAudio, smoothLoad, subscribeAudio } = await import("./audioPoll");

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

describe("audio gauge steps", () => {
  it("rises at once and falls slowly, ignoring junk", () => {
    expect(smoothLoad(0.2, 0.8)).toBe(0.8);
    const down = smoothLoad(0.8, 0.2);
    expect(down).toBeGreaterThan(0.2);
    expect(down).toBeLessThan(0.8);
    expect(smoothLoad(0.5, NaN)).toBe(0.5);
    expect(smoothLoad(0.5, -1)).toBe(0.5);
  });

  it("two gauges read the same number after a spike", () => {
    audio.mockResolvedValue(info);
    const [a, b] = [vi.fn(), vi.fn()];
    const off = [subscribeAudio(a, 1000), subscribeAudio(b, 1000, true)];
    publishAudio({ ...info, cpu_load: 1.8 });
    publishAudio({ ...info, cpu_load: 0.3 });
    const read = [a, b].map((f) => f.mock.lastCall![0].cpu_load);
    expect(read[0]).toBe(read[1]);
    expect(read[0]).toBeGreaterThan(1);
    off.forEach((f) => f());
  });

  it("an answer that differs only inside a 5 % step reaches nobody", async () => {
    vi.useFakeTimers();
    // The subscribe poll, then two ticks: 11 % and 12 % both show as 10 %, then 20 %.
    audio.mockResolvedValueOnce({ ...info, cpu_load: 0.11 }).mockResolvedValueOnce({ ...info, cpu_load: 0.12 }).mockResolvedValueOnce({ ...info, cpu_load: 0.2 });
    const a = vi.fn();
    const off = subscribeAudio(a, 1000);
    await vi.advanceTimersByTimeAsync(1000);
    await vi.advanceTimersByTimeAsync(1000);
    expect(a.mock.calls.map(([x]) => x.cpu_load)).toEqual([0.1, 0.2]);
    off();
    vi.useRealTimers();
  });
});

describe("every-answer readers", () => {
  it("a reader that asks for every answer gets the unchanged ones too; others do not", async () => {
    vi.useFakeTimers();
    audio.mockResolvedValue({ ...info, cpu_load: 0.5 });
    const plain = vi.fn();
    const always = vi.fn();
    const offPlain = subscribeAudio(plain, 1000);
    const offAlways = subscribeAudio(always, 1000, true);
    await vi.advanceTimersByTimeAsync(2000);
    // The identical answers after the first reach only the every-answer reader.
    expect(always.mock.calls.length).toBeGreaterThan(plain.mock.calls.length);
    expect(always.mock.calls.at(-1)?.[0]).toEqual(expect.objectContaining({ cpu_load: 0.5 }));
    offPlain();
    offAlways();
    vi.useRealTimers();
  });
});
