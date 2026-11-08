import { describe, expect, it, vi } from "vitest";
import { keyHold } from "./keyHold";

describe("keyHold", () => {
  it("sounds one key at a time and releases it on let go", () => {
    const send = vi.fn();
    const keys = keyHold(send);
    keys.press(60);
    keys.press(60);
    keys.press(62);
    expect(send.mock.calls).toEqual([
      [60, true],
      [60, false],
      [62, true],
    ]);
    keys.release();
    keys.release();
    expect(send).toHaveBeenLastCalledWith(62, false);
    expect(send).toHaveBeenCalledTimes(4);
    expect(keys.held()).toBeNull();
  });
});
