import { afterEach, describe, expect, it, vi } from "vitest";

const PANE_LAYOUT = {
  bottomTab: "pianoroll",
  bottomOpen: false,
  browserOpen: true,
  logOpen: true,
  browserWidth: 230,
  logWidth: 260,
  bottomHeight: 300,
};

afterEach(() => {
  vi.unstubAllGlobals();
  vi.resetModules();
});

function memoryStorage() {
  const mem = new Map<string, string>();
  const storage = {
    getItem: (k: string) => mem.get(k) ?? null,
    setItem: (k: string, v: string) => void mem.set(k, v),
    removeItem: (k: string) => void mem.delete(k),
    clear: () => mem.clear(),
    key: () => null,
    length: 0,
  } as Storage;
  return { mem, storage };
}

async function loadController(options: {
  ui?: Record<string, unknown>;
  ws?: unknown;
  narrow?: () => boolean;
}) {
  const { mem, storage } = memoryStorage();
  if (options.ui) mem.set("nervess.ui.v1", JSON.stringify(options.ui));
  if (options.ws) mem.set("nervess.workspaces.v1", JSON.stringify(options.ws));
  const narrow = options.narrow ?? (() => true);
  vi.resetModules();
  vi.stubGlobal("localStorage", storage);
  vi.stubGlobal("window", {
    matchMedia: () => ({ matches: narrow() }),
    innerHeight: 900,
    addEventListener: () => {},
    removeEventListener: () => {},
  });
  vi.stubGlobal("document", { querySelector: () => null });
  vi.stubGlobal("requestAnimationFrame", (_cb: () => void) => 0);
  const { useStudio } = await import("../store");
  const controller = await import("./workspaceController");
  return { mem, store: useStudio, ...controller };
}

const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

describe("workspaces in narrow windows", () => {
  it("keeps a saved workspace layout on a fresh narrow load and through drawer toggles", async () => {
    const seedWs = [{ key: "(unsaved)", ws: { active: "arrange", layouts: { arrange: PANE_LAYOUT } } }];
    const { mem, store, installWorkspaces } = await loadController({
      ui: { browserOpen: true, logOpen: true, workspace: "arrange" },
      ws: seedWs,
    });
    const uninstall = installWorkspaces();
    try {
      await wait(500);
      store.getState().togglePane("browser");
      store.getState().togglePane("log");
      store.getState().setDrawer(null);
      store.getState().setUi({ theme: "daylight" });
      await wait(500);
      const stored = JSON.parse(mem.get("nervess.workspaces.v1")!) as { ws: { layouts: Record<string, unknown> } }[];
      expect(stored[0].ws.layouts.arrange).toEqual(PANE_LAYOUT);
      const storedUi = JSON.parse(mem.get("nervess.ui.v1")!) as Record<string, unknown>;
      expect(storedUi).toMatchObject({ browserOpen: true, logOpen: true, theme: "daylight", workspace: "arrange" });
    } finally {
      uninstall();
    }
  });

  it("switching workspace narrow updates the wide layout and drawer and saves Mix closed", async () => {
    const { mem, store, applyWorkspace } = await loadController({
      ui: { browserOpen: true, logOpen: true, workspace: "arrange" },
    });
    applyWorkspace("mix");
    expect(store.getState().ui).toMatchObject({ workspace: "mix", browserOpen: false, logOpen: false });
    expect(store.getState().drawer).toBeNull();
    const storedUi = JSON.parse(mem.get("nervess.ui.v1")!) as Record<string, unknown>;
    expect(storedUi).toMatchObject({ workspace: "mix", browserOpen: false, logOpen: false });
    const storedWs = JSON.parse(mem.get("nervess.workspaces.v1")!) as {
      ws: { active: string; layouts: Record<string, Record<string, unknown>> };
    }[];
    expect(storedWs[0].ws.active).toBe("mix");
    expect(storedWs[0].ws.layouts.mix).toMatchObject({ browserOpen: false, logOpen: false });
    expect(storedWs[0].ws.layouts.arrange).toMatchObject({ browserOpen: true, logOpen: true });
  });

  it("asks for Arrange from closed panes narrow: opens its drawer and remembers both panes wide", async () => {
    const { mem, store, applyWorkspace, latestWidePanes } = await loadController({
      ui: { browserOpen: false, logOpen: false, workspace: "arrange" },
    });
    applyWorkspace("arrange");
    expect(store.getState().ui).toMatchObject({ workspace: "arrange", browserOpen: true, logOpen: true });
    expect(store.getState().drawer).toBe("browser");
    expect(latestWidePanes()).toEqual({ browserOpen: true, logOpen: true });
    const storedUi = JSON.parse(mem.get("nervess.ui.v1")!) as Record<string, unknown>;
    expect(storedUi).toMatchObject({ workspace: "arrange", browserOpen: true, logOpen: true });
    const storedWs = JSON.parse(mem.get("nervess.workspaces.v1")!) as {
      ws: { active: string; layouts: Record<string, Record<string, unknown>> };
    }[];
    expect(storedWs[0].ws.layouts.arrange).toMatchObject({ browserOpen: true, logOpen: true });
  });

  it("ignores partial or malformed stored workspace layouts and never borrows another workspace's flags", async () => {
    // (a) A partial stored layout is not a pane layout: no fallback to stale local flags.
    const partial = await loadController({
      ws: [{ key: "(unsaved)", ws: { active: "arrange", layouts: { arrange: { bottomTab: "pianoroll" } } } }],
    });
    expect(partial.latestWidePanes()).toBeNull();

    // (b) Null layouts do not throw or fall back to a UI save of another workspace.
    const malformed = await loadController({
      ws: [{ key: "(unsaved)", ws: { active: "arrange", layouts: null } }],
    });
    expect(malformed.latestWidePanes()).toBeNull();
    malformed.mem.set("nervess.ui.v1", JSON.stringify({ browserOpen: false, logOpen: false, workspace: "mix" }));
    expect(malformed.latestWidePanes()).toBeNull();

    // (c) Saved UI names Mix and the active Arrange has no stored layout: do not borrow Mix.
    const borrowed = await loadController({
      ui: { browserOpen: true, logOpen: true, workspace: "arrange" },
    });
    borrowed.mem.set("nervess.ui.v1", JSON.stringify({ browserOpen: false, logOpen: false, workspace: "mix" }));
    expect(borrowed.latestWidePanes()).toBeNull();
  });

  it("uses a valid stored layout even when the UI save is partial or names another workspace", async () => {
    const { mem, latestWidePanes } = await loadController({
      ui: { browserOpen: true, logOpen: true, workspace: "arrange" },
      ws: [{ key: "(unsaved)", ws: { active: "arrange", layouts: { arrange: PANE_LAYOUT } } }],
    });
    mem.set("nervess.ui.v1", JSON.stringify({ browserOpen: false, workspace: "arrange" }));
    expect(latestWidePanes()).toEqual({ browserOpen: true, logOpen: true });
    mem.set("nervess.ui.v1", JSON.stringify({ browserOpen: false, logOpen: false, workspace: "mix" }));
    expect(latestWidePanes()).toEqual({ browserOpen: true, logOpen: true });
  });

  it("reads the latest wide layout another page saved for the same workspace", async () => {
    const { mem, store, latestWidePanes } = await loadController({
      ui: { browserOpen: true, logOpen: true, workspace: "arrange" },
    });
    mem.set("nervess.ui.v1", JSON.stringify({ browserOpen: false, logOpen: true, workspace: "arrange" }));
    expect(latestWidePanes()).toEqual({ browserOpen: false, logOpen: true });
    // Another page switched to Mix: this narrow page's Arrange layout comes from its workspace.
    mem.set("nervess.ui.v1", JSON.stringify({ browserOpen: false, logOpen: false, workspace: "mix" }));
    const arrangeClosed = { ...PANE_LAYOUT, browserOpen: false, logOpen: true };
    mem.set(
      "nervess.workspaces.v1",
      JSON.stringify([{ key: "(unsaved)", ws: { active: "mix", layouts: { arrange: arrangeClosed } } }]),
    );
    expect(latestWidePanes()).toEqual({ browserOpen: false, logOpen: true });
    expect(store.getState().ui.workspace).toBe("arrange");
  });
});
