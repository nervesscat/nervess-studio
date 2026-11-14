import { describe, expect, it } from "vitest";
import { captureScrolls, restoreScrolls, type ScrollNode } from "./tabMemory";

/** A fake tree: querySelectorAll("*") walks the nodes in document order. */
function tree(...nodes: ScrollNode[]) {
  return { querySelectorAll: () => nodes };
}

describe("tab scroll memory", () => {
  it("records only the scrolled elements, by their place in the tab", () => {
    const list = { scrollTop: 0, scrollLeft: 0 };
    const grid = { scrollTop: 120, scrollLeft: 8 };
    const memo = captureScrolls(tree(list, grid));
    expect(memo).toEqual([{ at: 1, top: 120, left: 8 }]);
  });

  it("restores the same elements after the tab is shown again", () => {
    const memo = captureScrolls(tree({ scrollTop: 0, scrollLeft: 0 }, { scrollTop: 300, scrollLeft: 0 }));
    const fresh = [
      { scrollTop: 0, scrollLeft: 0 },
      { scrollTop: 0, scrollLeft: 0 },
    ];
    restoreScrolls(tree(...fresh), memo);
    expect(fresh[0]).toEqual({ scrollTop: 0, scrollLeft: 0 });
    expect(fresh[1]).toEqual({ scrollTop: 300, scrollLeft: 0 });
  });

  it("ignores elements that are gone, and empty roots", () => {
    const memo = [{ at: 5, top: 10, left: 0 }];
    expect(() => restoreScrolls(tree({ scrollTop: 0, scrollLeft: 0 }), memo)).not.toThrow();
    expect(captureScrolls(null)).toEqual([]);
    expect(() => restoreScrolls(null, memo)).not.toThrow();
  });
});
