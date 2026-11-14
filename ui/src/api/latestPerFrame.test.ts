import { afterEach, describe, expect, it, vi } from "vitest";
import { latestPerFrame } from "./client";

describe("latestPerFrame", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("applies only the newest value of a frame, once", () => {
    const frames: FrameRequestCallback[] = [];
    vi.stubGlobal("requestAnimationFrame", (cb: FrameRequestCallback) => frames.push(cb));
    vi.stubGlobal("document", { hidden: false });
    const apply = vi.fn();
    const send = latestPerFrame(apply);
    send(1);
    send(2);
    send(3);
    expect(apply).not.toHaveBeenCalled();
    expect(frames).toHaveLength(1);
    frames[0](0);
    expect(apply).toHaveBeenCalledTimes(1);
    expect(apply).toHaveBeenCalledWith(3);
  });

  it("applies at once while the page is hidden, and never an older value after it", () => {
    const frames: FrameRequestCallback[] = [];
    vi.stubGlobal("requestAnimationFrame", (cb: FrameRequestCallback) => frames.push(cb));
    const doc = { hidden: false };
    vi.stubGlobal("document", doc);
    const apply = vi.fn();
    const send = latestPerFrame(apply);
    send(1);
    doc.hidden = true;
    send(2);
    frames[0](0);
    expect(apply.mock.calls).toEqual([[2]]);
  });
});
