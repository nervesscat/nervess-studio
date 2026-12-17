import { describe, expect, it } from "vitest";
import type { ChainPreset, DeviceInfoWithPresets, ListedUserPreset, Project, Template } from "../../api/types";
import {
  NO_FILTER,
  NO_GENRE,
  canRevertAudition,
  chainKey,
  deviceKey,
  filterChains,
  filterPresets,
  parseTags,
  presetEntries,
  targetDevice,
  templateKey,
  templatesByGenre,
} from "./model";

const fm: DeviceInfoWithPresets = {
  kind: "synth.fm4", name: "FM4", role: "instrument", category: "FM", description: "", params: [],
  presets: [
    { name: "Glass Bell", tags: ["bell", "bright"], params: [] },
    { name: "E-Piano", tags: ["keys"], params: {} },
  ],
};
const delay: DeviceInfoWithPresets = {
  kind: "fx.delay", name: "Delay", role: "effect", category: "Time", description: "", params: [],
  presets: [{ name: "Slapback", tags: ["short"], params: [] }],
};
const userPreset = (name: string, kind: string, extra: Partial<ListedUserPreset> = {}): ListedUserPreset => ({
  name, kind, tags: [], category: "", params: {}, data: {}, created: 0, modified: 0, favourite: false, ...extra,
});

describe("favourite keys", () => {
  it("use the server's string form", () => {
    expect(deviceKey("synth.fm4", "Glass Bell")).toBe("device:synth.fm4:Glass Bell");
    expect(chainKey("Dub Bass")).toBe("chain:Dub Bass");
    expect(templateKey("House")).toBe("template:House");
  });
});

describe("preset entries", () => {
  const user = [userPreset("Dark Bell", "synth.fm4", { tags: ["bell", "dark"], category: "Keys", favourite: true })];
  const entries = presetEntries([fm, delay], user, new Set([deviceKey("fx.delay", "Slapback")]));

  it("lists factory and user presets together, by device then name, marking favourites", () => {
    expect(entries.map((e) => `${e.device}/${e.name}/${e.source}`)).toEqual([
      "Delay/Slapback/factory",
      "FM4/Dark Bell/user",
      "FM4/E-Piano/factory",
      "FM4/Glass Bell/factory",
    ]);
    expect(entries.filter((e) => e.favourite).map((e) => e.name)).toEqual(["Slapback", "Dark Bell"]);
  });

  it("searches name, tags and device; every word must match", () => {
    const q = (query: string) => filterPresets(entries, { ...NO_FILTER, query }).map((e) => e.name);
    expect(q("bell")).toEqual(["Dark Bell", "Glass Bell"]);
    expect(q("BELL dark")).toEqual(["Dark Bell"]);
    expect(q("delay")).toEqual(["Slapback"]);
    expect(q("keys")).toEqual(["E-Piano"]);
    expect(q("  ")).toHaveLength(4);
  });

  it("filters by kind, category and favourites", () => {
    expect(filterPresets(entries, { ...NO_FILTER, kind: "synth.fm4" })).toHaveLength(3);
    expect(filterPresets(entries, { ...NO_FILTER, category: "Keys" }).map((e) => e.name)).toEqual(["Dark Bell"]);
    expect(filterPresets(entries, { ...NO_FILTER, favouritesOnly: true, kind: "fx.delay" }).map((e) => e.name)).toEqual(["Slapback"]);
  });

  it("finds an imported SoundFont preset by its name and shows its bank category", () => {
    const imported = presetEntries(
      [],
      [userPreset("Pokemon DPP – Ocarina", "synth.multisampler", { tags: ["soundfont", "pokemon-dpp"], category: "Pokemon DPP" })],
      new Set(),
    );
    expect(imported[0]).toMatchObject({ kind: "synth.multisampler", source: "user", category: "Pokemon DPP" });
    expect(filterPresets(imported, { ...NO_FILTER, query: "ocarina" }).map((e) => e.name)).toEqual(["Pokemon DPP – Ocarina"]);
    expect(filterPresets(imported, { ...NO_FILTER, kind: "synth.multisampler" })).toHaveLength(1);
  });
});

describe("chains and templates", () => {
  const chain = (name: string, tags: string[] = []): ChainPreset => ({ name, tags, category: "", instrument: null, effects: [], created: 0, modified: 0 });
  const tpl = (name: string, genre: string, builtin = true): Template => ({ name, genre, description: "", tags: [], builtin, created: 0, modified: 0 });

  it("filters chains by search and favourites", () => {
    const cs = [chain("Dub Bass", ["bass"]), chain("Airy Pad")];
    const favs = new Set([chainKey("Airy Pad")]);
    expect(filterChains(cs, favs, NO_FILTER).map((c) => c.name)).toEqual(["Airy Pad", "Dub Bass"]);
    expect(filterChains(cs, favs, { ...NO_FILTER, query: "bass" }).map((c) => c.name)).toEqual(["Dub Bass"]);
    expect(filterChains(cs, favs, { ...NO_FILTER, favouritesOnly: true }).map((c) => c.name)).toEqual(["Airy Pad"]);
  });

  it("groups templates by genre, the user's unsorted ones last", () => {
    const ts = [tpl("Mine", "", false), tpl("Techno", "Techno"), tpl("House", "House"), tpl("Deep", "House", false)];
    const groups = templatesByGenre(ts, new Set(), NO_FILTER);
    expect(groups.map(([g, list]) => [g, list.map((t) => t.name)])).toEqual([
      ["House", ["Deep", "House"]],
      ["Techno", ["Techno"]],
      [NO_GENRE, ["Mine"]],
    ]);
    expect(templatesByGenre(ts, new Set(), { ...NO_FILTER, category: "House" }).map(([g]) => g)).toEqual(["House"]);
  });
});

describe("target device", () => {
  const dev = (id: number, kind: string) => ({ id, kind, name: kind, params: {}, data: {}, bypass: false });
  const project = {
    tracks: [{ id: 1, kind: "instrument", instrument: dev(10, "synth.fm4"), bus: { effects: [dev(11, "fx.delay")] } }],
    master: { effects: [dev(20, "fx.comp")] },
  } as unknown as Project;

  it("is the selected device, else the selected track's instrument", () => {
    expect(targetDevice(project, 1, 11)?.id).toBe(11);
    expect(targetDevice(project, null, 20)?.id).toBe(20);
    expect(targetDevice(project, 1, null)?.id).toBe(10);
    expect(targetDevice(project, 1, 99)?.id).toBe(10);
    expect(targetDevice(project, null, null)).toBeNull();
  });
});

describe("tags", () => {
  it("are trimmed, lower-cased and deduped", () => {
    expect(parseTags(" Warm, bass,,warm ")).toEqual(["bass", "warm"]);
  });
});

describe("canRevertAudition", () => {
  it("reverts only at the audition's own revision", () => {
    expect(canRevertAudition(5, 5)).toBe(true);
    expect(canRevertAudition(5, 6)).toBe(false);
    expect(canRevertAudition(5, 4)).toBe(false);
    expect(canRevertAudition(undefined, 5)).toBe(false);
    expect(canRevertAudition(5, undefined)).toBe(false);
  });
});
