import { describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { Soundbanks } from "./index";

const state: Record<string, unknown> = { project: { tracks: [], soundbanks: [] }, selectedTrack: null };
vi.mock("../../store", () => ({
  useStudio: Object.assign((select: (s: unknown) => unknown) => select(state), { getState: () => state }),
}));

describe("Soundbanks panel", () => {
  it("renders its search, scopes, columns and detail before anything loads", () => {
    const html = renderToStaticMarkup(<Soundbanks />);
    expect(html).toContain("Search soundbanks");
    for (const label of ["All", "Mine", "Catalog", "Found", "Find free banks", "Name", "Format", "Size", "Licence", "+ Add"]) expect(html).toContain(label);
    expect(html).toContain("Loading the library");
  });
});
