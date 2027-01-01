import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { track, whenSettled } from "./settled";

/** A studio that answers each edit later, and sends the new project later still. */
function studio() {
  let value = 0;
  const listeners = new Set<() => void>();
  const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
  const set = (to: number) => {
    const before = value;
    return track(
      async () => {
        await wait(5);
        void wait(5).then(() => {
          value = to;
          listeners.forEach((l) => l());
        });
      },
      () => value !== before,
      (f) => (listeners.add(f), () => void listeners.delete(f)),
    );
  };
  return { set, value: () => value };
}

describe("keys pressed faster than the studio answers", () => {
  beforeEach(() => void vi.useFakeTimers());
  afterEach(() => void vi.useRealTimers());

  it("each step starts where the one before it ended", async () => {
    const s = studio();
    for (let i = 0; i < 4; i++) whenSettled(() => void s.set(s.value() + 1));
    await vi.advanceTimersByTimeAsync(1000);
    expect(s.value()).toBe(4);
  });

  it("a held key does not pile up steps to play after it is let go", async () => {
    const s = studio();
    whenSettled(() => void s.set(s.value() + 1));
    for (let i = 0; i < 20; i++) whenSettled(() => void s.set(s.value() + 1), true);
    await vi.advanceTimersByTimeAsync(1000);
    expect(s.value()).toBe(1);
  });
});
