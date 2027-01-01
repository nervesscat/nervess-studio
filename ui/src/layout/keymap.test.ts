import { describe, expect, it } from "vitest";
import { buildKeymap, comboQuery, rowMatches, withHiddenPanels } from "./keymap";

const entries = [
  { scope: "global", def: { keys: "Space", label: "Play / stop", group: "Transport" } },
  { scope: "global", def: { keys: "Ctrl+L", label: "Loop on / off", group: "Transport" } },
  { scope: "global", def: { keys: ["Ctrl+Shift+Z", "Ctrl+Y"], label: "Redo", group: "Edit" } },
  { scope: "global", def: { keys: "Ctrl+Z", label: "Undo", group: "Edit" } },
  { scope: "global", def: { keys: "Escape", label: "Clear selection", group: "Edit" } },
  { scope: "global", def: { keys: "F7", label: "Piano roll", group: "View" } },
  { scope: "pianoroll", def: { keys: "Escape", label: "Deselect notes" } },
  { scope: "pianoroll", def: { keys: "Q", label: "Quantise starts" } },
  { scope: "playlist", def: { keys: "Ctrl+L", label: "Loop the selected clips", group: "Playlist" } },
  { scope: "zzz", def: { keys: "X", label: "Odd one" } },
  // Registered twice (StrictMode, two instances): shows once.
  { scope: "pianoroll", def: { keys: "Q", label: "Quantise starts" } },
];

const names = (q = "", scopes: string[] = []) => buildKeymap(entries, q, scopes).map((g) => g.name);
const labels = (q: string) => buildKeymap(entries, q).flatMap((g) => g.rows.map((r) => r.label));

describe("keymap", () => {
  it("groups in a fixed order, panels after the studio-wide groups, unknown ones last", () => {
    expect(names()).toEqual(["Transport", "Edit", "View", "Playlist", "Piano roll", "Zzz"]);
    // Order does not depend on what has focus.
    expect(names("", ["pianoroll"])).toEqual(names());
  });

  it("has the keys of panels that are not on screen, once, with the person's own keys", () => {
    const tables = [{ scope: "pianoroll", group: "Piano roll", defs: [{ keys: "Q", label: "Quantise starts" }, { keys: "P", label: "Draw" }] }];
    const all = withHiddenPanels(entries, tables, (_scope, label, keys) => (label === "Draw" ? ["D"] : keys));
    expect(all.slice(entries.length)).toEqual([{ scope: "pianoroll", def: { label: "Draw", keys: ["D"], group: "Piano roll" } }]);
  });

  it("names the scope of a panel group and dedupes repeats", () => {
    const pr = buildKeymap(entries).find((g) => g.name === "Piano roll")!;
    expect(pr.scopes).toEqual(["pianoroll"]);
    expect(pr.rows.map((r) => r.label)).toEqual(["Deselect notes", "Quantise starts"]);
  });

  it("marks the focused panel's keys and the global keys they take over", () => {
    const groups = buildKeymap(entries, "", ["pianoroll", "global"]);
    const pr = groups.find((g) => g.name === "Piano roll")!;
    expect(pr.active).toBe(true);
    expect(pr.rows.every((r) => r.active)).toBe(true);
    const edit = groups.find((g) => g.name === "Edit")!;
    expect(edit.active).toBe(false);
    expect(edit.rows.find((r) => r.label === "Clear selection")!.shadowed).toBe(true);
    expect(edit.rows.find((r) => r.label === "Undo")!.shadowed).toBe(false);
    // Ctrl+L is the playlist's only while the playlist has focus.
    const loop = groups.find((g) => g.name === "Transport")!.rows.find((r) => r.label === "Loop on / off")!;
    expect(loop.shadowed).toBe(false);
    const inPlaylist = buildKeymap(entries, "", ["playlist"]).find((g) => g.name === "Transport")!.rows[1];
    expect(inPlaylist.keys[0].shadowed).toBe(true);
  });

  it("filters by words across label, group and scope", () => {
    expect(labels("loop")).toEqual(["Loop on / off", "Loop the selected clips"]);
    expect(labels("piano quant")).toEqual(["Quantise starts"]);
    expect(labels("nothing like this")).toEqual([]);
    expect(names("redo")).toEqual(["Edit"]);
  });

  it("filters by key combo exactly", () => {
    expect(comboQuery("ctrl + z")).not.toBeNull();
    expect(comboQuery("loop")).toBeNull();
    expect(labels("ctrl+z")).toEqual(["Undo"]);
    expect(labels("Ctrl+Y")).toEqual(["Redo"]);
    expect(labels("ctrl+l")).toEqual(["Loop on / off", "Loop the selected clips"]);
    expect(labels("f7")).toEqual(["Piano roll"]);
    expect(labels("q")).toEqual(["Quantise starts"]);
  });

  it("matches a single character by key or whole word only", () => {
    const row = { label: "Go to start", scope: "global", keys: [{ text: "Home", display: "Home", shadowed: false }] };
    expect(rowMatches(row, "Transport", "o")).toBe(false);
    expect(rowMatches(row, "Transport", "home")).toBe(true);
  });
});
