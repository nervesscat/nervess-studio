import { describe, expect, it } from "vitest";
import type { Soundbank } from "../../api/types";
import { discoveredAction, discoveryText, familiesOf, filterBanks, fmtBytes, groupBySource, licenceTone, percent, plainName, progressText, safeHref } from "./model";

const bank = (o: Partial<Soundbank>): Soundbank => ({
  id: "x",
  name: "Xylophone",
  family: "Mallets",
  format: "sfz",
  file: "x.sfz",
  state: "available",
  downloadable: true,
  size_bytes: 2_450_859,
  licence: { id: "CC0-1.0", name: "CC0", url: "https://example.org", redistributable: true },
  attribution: "",
  source_url: "https://example.org/x.tar.gz",
  linked_path: null,
  homepage: "",
  notes: "small",
  tags: ["percussion"],
  discovery: null,
  ...o,
});

const found = (o: Partial<Soundbank>, source = "freepats", cls: "open" | "restricted" | "unclear" = "open"): Soundbank =>
  bank({
    discovery: { source, page: "https://example.org/p", class: cls, evidence: { page: "https://example.org/p", line: "CC0" }, found_at: 1, last_seen: 1 },
    ...o,
  });

describe("soundbank list", () => {
  it("formats sizes", () => {
    expect(fmtBytes(0)).toBe("—");
    expect(fmtBytes(512)).toBe("512 B");
    expect(fmtBytes(2_450_859)).toBe("2.5 MB");
    expect(fmtBytes(741_757_374)).toBe("742 MB");
    expect(fmtBytes(1_266_465_136)).toBe("1.3 GB");
  });

  it("filters by words, family and scope", () => {
    const banks = [bank({}), bank({ id: "p", name: "Grand Piano", family: "Piano", state: "downloaded", licence: { id: "CC-BY-3.0", name: "CC BY", url: "", redistributable: true } })];
    expect(filterBanks(banks, "xylo", "", "all").map((b) => b.id)).toEqual(["x"]);
    expect(filterBanks(banks, "cc-by piano", "", "all").map((b) => b.id)).toEqual(["p"]);
    expect(filterBanks(banks, "", "Mallets", "all").map((b) => b.id)).toEqual(["x"]);
    expect(filterBanks(banks, "", "", "mine").map((b) => b.id)).toEqual(["p"]);
    expect(filterBanks(banks, "", "", "available").map((b) => b.id)).toEqual(["x"]);
    expect(familiesOf(banks)).toEqual(["Mallets", "Piano"]);
  });

  it("tells a free bank, one that asks for a credit and a link-only one", () => {
    expect(licenceTone(bank({}))).toBe("free");
    expect(licenceTone(bank({ attribution: "By A", licence: { id: "CC-BY-3.0", name: "", url: "", redistributable: true } }))).toBe("attribution");
    expect(licenceTone(bank({ licence: { id: "unknown", name: "", url: "", redistributable: false } }))).toBe("restricted");
  });

  it("reads download progress", () => {
    expect(percent({ state: "running", stage: "downloading", bytes: 50, total: 200 })).toBe(25);
    expect(percent({ state: "running", stage: "unpacking", bytes: 0, total: null })).toBeNull();
    expect(percent({ state: "done" })).toBeNull();
    expect(progressText({ state: "running", stage: "downloading", bytes: 50, total: 200 })).toBe("downloading 25%");
    expect(progressText({ state: "failed", error: "no" })).toBe("Failed: no");
    expect(progressText(undefined)).toBe("");
  });

  it("lists scraper candidates under Found, not the catalog, and until they are taken", () => {
    const banks = [bank({ id: "cat" }), found({ id: "a" }), found({ id: "b", state: "downloaded" }), found({ id: "c" }, "musical-artifacts")];
    expect(filterBanks(banks, "", "", "found").map((b) => b.id)).toEqual(["a", "c"]);
    expect(filterBanks(banks, "", "", "available").map((b) => b.id)).toEqual(["cat"]);
    expect(filterBanks(banks, "", "", "mine").map((b) => b.id)).toEqual(["b"]);
    expect(filterBanks(banks, "musical-artifacts", "", "all").map((b) => b.id)).toEqual(["c"]);
  });

  it("groups candidates by source, in the order of the sources", () => {
    const src = (id: string, name: string) => ({ id, name, site: `https://${id}.example/`, about: "", last_run: null });
    const g = groupBySource([found({ id: "m1" }, "musical-artifacts"), found({ id: "f1" }), found({ id: "f2" }), found({ id: "z" }, "elsewhere")], [src("freepats", "FreePats"), src("sfz", "SFZ Instruments"), src("musical-artifacts", "Musical Artifacts")]);
    expect(g.map((x) => [x.name, x.banks.map((b) => b.id)])).toEqual([
      ["FreePats", ["f1", "f2"]],
      ["Musical Artifacts", ["m1"]],
      ["elsewhere", ["z"]],
    ]);
  });

  it("offers Get only for a downloadable candidate and a source link for the rest", () => {
    expect(discoveredAction(bank({}))).toBeNull();
    expect(discoveredAction(found({ downloadable: true }))).toBe("get");
    expect(discoveredAction(found({ downloadable: false }, "freepats", "restricted"))).toBe("source");
    expect(licenceTone(found({}, "x", "unclear"))).toBe("unclear");
    expect(licenceTone(found({ licence: { id: "CC-BY-NC", name: "", url: "", redistributable: false } }, "x", "restricted"))).toBe("restricted");
  });

  it("opens only web links from other people's pages", () => {
    expect(safeHref("https://example.org/a?b=1")).toBe("https://example.org/a?b=1");
    expect(safeHref("http://example.org/")).toBe("http://example.org/");
    for (const bad of ["javascript:alert(1)", "javascript://x%0aalert(1)", "data:text/html,x", "file:///etc/passwd", "", null, undefined, "not a url"]) expect(safeHref(bad)).toBeNull();
  });

  it("says where discovery is and what it found", () => {
    expect(discoveryText(null)).toBe("");
    expect(discoveryText({ state: "running", source: "FreePats", done: 0, total: 3 })).toBe("Searching FreePats (1/3)…");
    expect(discoveryText({ state: "failed", error: "no" })).toBe("Discovery failed: no");
    const r = (o: object) => ({ source: "s", name: "S", status: "ok" as const, pages: 1, from_cache: 0, found: 10, added: 4, updated: 0, unchanged: 6, removed: 0, skipped: 0, open: 5, restricted: 3, unclear: 2, downloadable: 2, errors: [], at: 1, ...o });
    expect(discoveryText({ state: "done", reports: [r({}), r({ status: "partial", added: 1 })] })).toBe("Found 20 (5 new), 1 source had trouble");
  });
});

describe("bank names", () => {
  it("leave out the format, which is shown beside them", () => {
    expect(plainName("Xylophone (medium mallets), SF2")).toBe("Xylophone (medium mallets)");
    expect(plainName("Salamander Grand Piano V3, SFZ+FLAC")).toBe("Salamander Grand Piano V3");
    expect(plainName("Double bass (Rubner 1958), arco")).toBe("Double bass (Rubner 1958), arco");
  });
});
