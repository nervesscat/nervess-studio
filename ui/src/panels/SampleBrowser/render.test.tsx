import { describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { SampleBrowser } from "./index";

const state: Record<string, unknown> = { project: { tempo_bpm: 124, time_signature: [4, 4] }, transport: { playing: false } };
vi.mock("../../store", () => ({
  useStudio: Object.assign((select: (s: unknown) => unknown) => select(state), { getState: () => state }),
  currentBeat: () => 0,
}));

describe("Sample browser", () => {
  it("renders its search, views, sync controls and columns before anything loads", () => {
    const html = renderToStaticMarkup(<SampleBrowser />);
    expect(html).toContain("Search samples, tags, keys");
    for (const label of ["Sync", "Key", "Auto", "BPM", "Len", "Loops", "One-shots", "Any key"]) expect(html).toContain(label);
    expect(html).toContain('title="Favourites"');
    expect(html).toContain("Loading…");
    expect(html).not.toContain("No samples here yet.");
  });
});
