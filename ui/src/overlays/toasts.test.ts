import { describe, expect, it } from "vitest";
import { requestDetail } from "./askAgent";
import { errorText, expireToasts, MAX_TOASTS, pushToast, TTL, type Toast } from "./toasts";

describe("toasts", () => {
  it("stacks new messages, keeps the newest few and counts repeats", () => {
    let l: Toast[] = [];
    for (let i = 0; i < MAX_TOASTS + 2; i++) l = pushToast(l, "error", `e${i}`, i, i);
    expect(l.map((t) => t.text)).toEqual(["e2", "e3", "e4", "e5"]);
    l = pushToast(l, "error", "e3", 100, 99);
    expect(l).toHaveLength(MAX_TOASTS);
    expect(l.find((t) => t.text === "e3")).toMatchObject({ count: 2, at: 100, id: 3 });
    // Same text, other kind: a separate toast.
    expect(pushToast(l, "info", "e3", 100, 100).filter((t) => t.text === "e3")).toHaveLength(2);
  });

  it("expires by kind and holds a hovered one", () => {
    const l = pushToast(pushToast([], "error", "bad", 0, 1), "info", "ok", 0, 2);
    expect(expireToasts(l, TTL.info + 1).map((t) => t.id)).toEqual([1]);
    expect(expireToasts(l, TTL.error + 1)).toEqual([]);
    expect(expireToasts(l, TTL.error + 1, 2).map((t) => t.id)).toEqual([2]);
    expect(expireToasts(l, 10)).toBe(l);
  });

  it("makes one readable line of any error", () => {
    expect(errorText(new Error("no such track\n 7"))).toBe("no such track 7");
    expect(errorText("")).toBe("Something went wrong");
    expect(errorText("x".repeat(400))).toHaveLength(298);
  });
});

describe("ask the agent", () => {
  it("carries the words and what is selected", () => {
    const base = { selectedTrack: null, selectedClips: [], selectedDevice: null, transport: { position_beats: 4.12345 } };
    expect(requestDetail("  brighter  ", base)).toEqual({ text: "brighter", position_beats: 4.123 });
    expect(requestDetail("this", { ...base, selectedTrack: 2, selectedClips: [5, 6], selectedDevice: 9 })).toEqual({
      text: "this",
      position_beats: 4.123,
      track: 2,
      clips: [5, 6],
      device: 9,
    });
  });
});
