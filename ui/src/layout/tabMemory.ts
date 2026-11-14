/**
 * Scroll positions of a tab's scrollable elements, kept while the tab is unmounted. An element is
 * identified by its place in document order under the tab, so the same panel restores the same
 * element. Elements that are not scrolled are not recorded.
 */
export type ScrollMemo = { at: number; tag: string; top: number; left: number }[];

/** The part of a DOM element these helpers read and write. */
export interface ScrollNode {
  scrollTop: number;
  scrollLeft: number;
  /** The element's tag and class: a restore skips an element whose place now holds another kind. */
  tagName?: string;
  className?: string;
}

/** The part of a DOM root these helpers walk. */
export interface ScrollRoot {
  querySelectorAll(selector: string): ArrayLike<ScrollNode>;
}

const signature = (el: ScrollNode) => `${el.tagName ?? ""}.${el.className ?? ""}`;

export function captureScrolls(root: ScrollRoot | null): ScrollMemo {
  if (!root) return [];
  const memo: ScrollMemo = [];
  Array.from(root.querySelectorAll("*")).forEach((el, at) => {
    if (el.scrollTop || el.scrollLeft) memo.push({ at, tag: signature(el), top: el.scrollTop, left: el.scrollLeft });
  });
  return memo;
}

export function restoreScrolls(root: ScrollRoot | null, memo: ScrollMemo): void {
  if (!root || memo.length === 0) return;
  const els = Array.from(root.querySelectorAll("*"));
  for (const m of memo) {
    const el = els[m.at];
    if (el && signature(el) === m.tag) {
      el.scrollTop = m.top;
      el.scrollLeft = m.left;
    }
  }
}
