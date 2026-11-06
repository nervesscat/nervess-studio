import { describe, expect, it } from "vitest";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { memoLatest } from "./memoLatest";

describe("memoLatest", () => {
  it("passes data props through and function props as wrappers that call them", () => {
    const seen: unknown[] = [];
    const Row = memoLatest(function RowView({ label, describe }: { label: string; describe?: (n: number) => string }) {
      seen.push(describe);
      return createElement("span", null, `${label}:${describe ? describe(2) : "-"}`);
    });
    const html = renderToStaticMarkup(createElement(Row, { label: "a", describe: (n: number) => `x${n}` }));
    expect(html).toBe("<span>a:x2</span>");
    // A missing callback stays missing (no wrapper invented for it).
    expect(renderToStaticMarkup(createElement(Row, { label: "b" }))).toBe("<span>b:-</span>");
    expect(seen[1]).toBeUndefined();
    expect(Row.displayName).toBe("Latest(RowView)");
  });
});
