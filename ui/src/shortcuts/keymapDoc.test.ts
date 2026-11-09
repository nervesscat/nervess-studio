import { readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import { globalShortcuts } from "./global";
import * as keymap from "./keymap";
import { bindKeys, KEYMAP, type KeyTable } from "./keymap";
import { docCombo, keymapMarkdown } from "./keymapDoc";
import { parseCombo } from "./keys";
import { TOOLS } from "../panels/PianoRoll/toolset";

const PAGE = fileURLToPath(new URL("../../../docs/manual/shortcuts.md", import.meta.url));
const SRC = (p: string) => readFileSync(fileURLToPath(new URL(`../${p}`, import.meta.url)), "utf8");

/** Where each table is bound to its handlers (and registered). */
const OWNERS: Record<string, string> = {
  GLOBAL_KEYS: "shortcuts/global.ts",
  TRANSPORT_KEYS: "panels/Transport/index.tsx",
  PREFERENCES_KEYS: "overlays/Preferences.tsx",
  UNDO_HISTORY_KEYS: "overlays/UndoHistory/index.tsx",
  ASK_AGENT_KEYS: "overlays/AskAgent.tsx",
  CONNECT_AGENT_KEYS: "overlays/ConnectAgent.tsx",
  PLAYLIST_KEYS: "panels/Playlist/index.tsx",
  PIANOROLL_KEYS: "panels/PianoRoll/index.tsx",
  AUDIO_CLIP_KEYS: "panels/AudioClip/index.tsx",
  MIXER_KEYS: "panels/Mixer/index.tsx",
  RACK_KEYS: "panels/DeviceRack/index.tsx",
};

const tables = Object.entries(keymap).filter(([name]) => name.endsWith("_KEYS")) as [string, KeyTable][];

describe("docs/manual/shortcuts.md", () => {
  it("is the keymap's page", () => {
    const want = keymapMarkdown();
    if (process.env.UPDATE_DOCS) writeFileSync(PAGE, want);
    const have = readFileSync(PAGE, "utf8");
    if (have !== want) {
      expect.fail(
        "docs/manual/shortcuts.md is stale: it is generated from ui/src/shortcuts/keymap.ts. " +
          "Run `UPDATE_DOCS=1 pnpm vitest run src/shortcuts/keymapDoc.test.ts` in ui/ and commit it.",
      );
    }
  });

  it("writes combos platform-neutral", () => {
    expect(docCombo("Ctrl+Shift+ArrowUp")).toBe("Ctrl+Shift+↑");
    expect(docCombo("Escape")).toBe("Esc");
    expect(docCombo("?")).toBe("?");
    expect(docCombo("Ctrl+Alt+N")).toBe("Ctrl+Alt+N");
  });
});

describe("the keymap", () => {
  it("lists every table, and every table is bound where it is registered", () => {
    expect(tables.map(([, t]) => t).sort()).toEqual([...KEYMAP].sort());
    expect(Object.keys(OWNERS).sort()).toEqual(tables.map(([n]) => n).sort());
    for (const [name, file] of Object.entries(OWNERS)) {
      expect(SRC(file), `${file} binds ${name}`).toMatch(new RegExp(`bindKeys\\(\\s*${name}\\b`));
    }
  });

  it("has keys that parse and labels unique within a scope (bindings are keyed scope:label)", () => {
    const seen = new Set<string>();
    for (const t of KEYMAP) {
      for (const d of t.defs) {
        for (const k of typeof d.keys === "string" ? [d.keys] : d.keys) expect(parseCombo(k).key, `${t.scope}:${d.label} ${k}`).not.toBe("");
        const id = `${t.scope}:${d.label}`;
        expect(seen.has(id), id).toBe(false);
        seen.add(id);
      }
    }
  });

  it("is what the app registers for the global keys", () => {
    const strip = ({ run: _run, ...s }: { run: unknown }) => s;
    expect(globalShortcuts().map(strip)).toEqual(bindKeys(keymap.GLOBAL_KEYS, globalHandlers()).map(strip));
  });

  it("has every shortcut the menu bar names (it finds them by label)", () => {
    const labels = new Set(KEYMAP.flatMap((t) => t.defs.map((d) => d.label)));
    const named = [...SRC("layout/menubar/model.ts").matchAll(/\b(?:sc|tab)\("([^"]+)"/g)].map((m) => m[1]);
    expect(named.length).toBeGreaterThan(10);
    expect(named.filter((l) => !labels.has(l))).toEqual([]);
  });

  it("names each piano roll tool's key as the toolset does", () => {
    const pr = KEYMAP.find((t) => t.scope === "pianoroll" && t.group === "Piano roll")!;
    for (const t of TOOLS) {
      const label = `${t.title.split(" (")[0]} tool`;
      expect(pr.defs.find((d) => d.label === label)?.keys, label).toBe(t.key);
    }
  });

  it("refuses a table with a label that has no handler", () => {
    const t = { scope: "x", defs: [{ keys: "A", label: "a" }] } as const;
    expect(() => bindKeys(t, {} as never)).toThrow(/x:a/);
  });
});

function globalHandlers() {
  return Object.fromEntries(keymap.GLOBAL_KEYS.defs.map((d) => [d.label, () => {}])) as never;
}
