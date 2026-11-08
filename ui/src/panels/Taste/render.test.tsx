import { describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { FactRow, Taste } from "./index";
import type { Fact } from "./model";

const state: Record<string, unknown> = { devices: [], project: { name: "Song", revision: 1 } };
vi.mock("../../store", () => ({
  useStudio: Object.assign((select: (s: unknown) => unknown) => select(state), { getState: () => state }),
}));

const noop = () => {};
const handlers = { onWhy: noop, onPin: noop, onPinEdit: noop, onPinSave: noop, onPinCancel: noop, onForget: noop, onUnpin: noop };

describe("Taste panel", () => {
  it("renders its bar before the log is read", () => {
    const html = renderToStaticMarkup(<Taste />);
    for (const s of ["Learn from", "Everything", "This project", "Export", "Delete…", "Reading the log"]) expect(html).toContain(s);
  });

  it("shows a fact's evidence, or that it is pinned, and why it holds", () => {
    const learnt: Fact = { key: "tempo", value: 124, text: "124 bpm (120–128)", evidence: 3, confidence: "medium" };
    const html = renderToStaticMarkup(<FactRow fact={learnt} label="Tempo" open={undefined} pinning={null} {...handlers} />);
    expect(html).toContain("3 · med");
    expect(html).toContain(">Pin<");
    expect(html).not.toContain("tst-why");

    const pinned: Fact = { ...learnt, value: 140, text: "140 (pinned)", pinned: true, confidence: "high" };
    const why = { key: "tempo", fact: pinned, forgotten: false, learnt, because: ["pinned by the human"], query: null };
    const html2 = renderToStaticMarkup(<FactRow fact={pinned} label="Tempo" open={why} pinning={null} {...handlers} />);
    expect(html2).toContain("pinned</span>");
    expect(html2).toContain(">Unpin<");
    expect(html2).toContain("Learnt: 124 bpm (120–128)");
    expect(html2).toContain("pinned by the human");
  });
});
