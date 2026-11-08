import { describe, expect, it, vi } from "vitest";
import { isItem, type MenuItem } from "../../overlays/ContextMenu/menu";
import { presetRowMenu } from "./menu";

describe("preset row menu", () => {
  it("leads with the row's main action and keeps delete for the person's own", () => {
    const own = presetRowMenu({ primary: { label: "Apply to Poly", run: vi.fn() }, favourite: true, toggleFavourite: vi.fn(), rename: vi.fn(), remove: vi.fn() });
    const items = own.filter(isItem) as MenuItem[];
    expect(items.map((i) => i.label)).toEqual(["Apply to Poly", "Favourite", "Rename…", "Delete…"]);
    expect(items[1].checked).toBe(true);
    expect(items[3].danger).toBe(true);

    const factory = presetRowMenu({ primary: { label: "Apply", disabled: true, run: vi.fn() }, audition: { run: vi.fn() }, favourite: false, toggleFavourite: vi.fn() });
    expect(factory.filter(isItem).map((i) => i.label)).toEqual(["Apply", "Audition", "Favourite"]);
    expect(factory.at(-1)).not.toBe("separator");
  });
});
