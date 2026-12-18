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

  it("ignores a stored layout rejected for out-of-range sizes and still uses a valid one", async () => {
    const bad = { ...PANE_LAYOUT, browserWidth: 5000, browserOpen: false, logOpen: false };
    const rejected = await loadController({
      ws: [{ key: "(unsaved)", ws: { active: "arrange", layouts: { arrange: bad } } }],
    });
    expect(rejected.latestWidePanes()).toBeNull();
    // A valid same-workspace UI save still wins over the rejected stored layout.
    rejected.mem.set("nervess.ui.v1", JSON.stringify({ workspace: "arrange", browserOpen: false, logOpen: true }));
    expect(rejected.latestWidePanes()).toEqual({ browserOpen: false, logOpen: true });

    // A valid stored layout at the size boundaries, with extra keys ignored, still supplies its flags.
    const valid = await loadController({
      ws: [
        {
          key: "(unsaved)",
          ws: {
            active: "arrange",
            layouts: {
              arrange: { ...PANE_LAYOUT, browserWidth: 480, logWidth: 560, bottomHeight: 900, extra: true },
            },
          },
        },
      ],
    });
    expect(valid.latestWidePanes()).toEqual({ browserOpen: true, logOpen: true });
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

describe("restoring workspaces on project switch", () => {
  it("does not throw when stored layouts are null and keeps the current window layout", async () => {
    const path = "/tmp/fix_null.nsp";
    const { mem, store, installWorkspaces } = await loadController({
      ui: { ...PANE_LAYOUT, workspace: "arrange" },
      ws: [{ key: path, ws: { active: "arrange", layouts: null } }],
    });
    const uninstall = installWorkspaces();
    try {
      expect(() => store.setState({ project: { file: { path } } as never })).not.toThrow();
      expect(store.getState().project?.file?.path).toBe(path);
      expect(store.getState().ui).toMatchObject({
        workspace: "arrange",
        browserOpen: true,
        logOpen: true,
        bottomTab: "pianoroll",
      });
      await wait(500);
      expect(store.getState().ui).toMatchObject({ workspace: "arrange", browserOpen: true, logOpen: true });
      const stored = JSON.parse(mem.get("nervess.workspaces.v1")!) as { key: string; ws: { layouts: unknown } }[];
      expect(stored.find((e) => e.key === path)?.ws.layouts).toBeNull();
    } finally {
      uninstall();
    }
  });

  it("ignores a partial stored layout and leaves that stored layout untouched", async () => {
    const path = "/tmp/fix_partial.nsp";
    const partial = { bottomTab: "mixer" };
    const { mem, store, installWorkspaces } = await loadController({
      ui: { ...PANE_LAYOUT, workspace: "arrange" },
      ws: [{ key: path, ws: { active: "arrange", layouts: { arrange: partial } } }],
    });
    const uninstall = installWorkspaces();
    try {
      store.setState({ project: { file: { path } } as never });
      expect(store.getState().ui).toMatchObject({
        workspace: "arrange",
        browserOpen: true,
        logOpen: true,
        bottomTab: "pianoroll",
      });
      await wait(600);
      const stored = JSON.parse(mem.get("nervess.workspaces.v1")!) as {
        key: string;
        ws: { layouts: Record<string, unknown> };
      }[];
      expect(stored.find((e) => e.key === path)?.ws.layouts).toEqual({ arrange: partial });
    } finally {
      uninstall();
    }
  });

  it("restores every field of a valid stored layout", async () => {
    const path = "/tmp/fix_valid.nsp";
    const storedLayout = {
      bottomTab: "mixer",
      bottomOpen: true,
      browserOpen: false,
      logOpen: true,
      browserWidth: 250,
      logWidth: 280,
      bottomHeight: 320,
    };
    const { store, installWorkspaces } = await loadController({
      ui: { ...PANE_LAYOUT, workspace: "arrange" },
      ws: [{ key: path, ws: { active: "arrange", layouts: { arrange: storedLayout } } }],
    });
    const uninstall = installWorkspaces();
    try {
      store.setState({ project: { file: { path } } as never });
      expect(store.getState().ui).toMatchObject({ ...storedLayout, workspace: "arrange" });
    } finally {
      uninstall();
    }
  });

  it("ignores a stored layout with wrong-typed fields and extra keys and keeps the window layout", async () => {
    const path = "/tmp/fix_wrong_types.nsp";
    const malformed = {
      bottomTab: "bogus",
      bottomOpen: "yes",
      browserOpen: false,
      logOpen: false,
      browserWidth: "wide",
      logWidth: null,
      bottomHeight: -5,
      theme: "not-a-theme",
      agentOpen: false,
      helpOpen: true,
      snap: "bogus",
      workspace: "mix",
    };
    const { mem, store, installWorkspaces } = await loadController({
      ui: { ...PANE_LAYOUT, workspace: "arrange" },
      ws: [{ key: path, ws: { active: "arrange", layouts: { arrange: malformed } } }],
    });
    const uninstall = installWorkspaces();
    try {
      store.setState({ project: { file: { path } } as never });
      expect(store.getState().ui).toMatchObject({
        ...PANE_LAYOUT,
        workspace: "arrange",
        theme: "graphite",
        agentOpen: true,
        helpOpen: false,
        snap: "auto",
      });
      await wait(500);
      const stored = JSON.parse(mem.get("nervess.workspaces.v1")!) as {
        key: string;
        ws: { layouts: Record<string, unknown> };
      }[];
      expect(stored.find((e) => e.key === path)?.ws.layouts).toEqual({ arrange: malformed });
      const savedUi = JSON.parse(mem.get("nervess.ui.v1")!) as Record<string, unknown>;
      expect(savedUi).not.toHaveProperty("theme", "not-a-theme");
      expect(savedUi).not.toHaveProperty("snap", "bogus");
    } finally {
      uninstall();
    }
  });

  it("drops extra keys and leaves global settings alone when a valid stored layout carries them", async () => {
    const path = "/tmp/fix_extra_keys.nsp";
    const storedLayout = {
      bottomTab: "mixer",
      bottomOpen: true,
      browserOpen: false,
      logOpen: true,
      browserWidth: 250,
      logWidth: 280,
      bottomHeight: 320,
      theme: "not-a-theme",
      snap: "bogus",
      agentOpen: false,
      helpOpen: true,
      workspace: "mix",
      workspaceId: "mix",
    };
    const { mem, store, installWorkspaces } = await loadController({
      ui: { ...PANE_LAYOUT, workspace: "arrange" },
      ws: [{ key: path, ws: { active: "arrange", layouts: { arrange: storedLayout } } }],
    });
    const uninstall = installWorkspaces();
    try {
      store.setState({ project: { file: { path } } as never });
      expect(store.getState().ui).toMatchObject({
        bottomTab: "mixer",
        bottomOpen: true,
        browserOpen: false,
        logOpen: true,
        browserWidth: 250,
        logWidth: 280,
        bottomHeight: 320,
        workspace: "arrange",
        theme: "graphite",
        snap: "auto",
        agentOpen: true,
        helpOpen: false,
      });
      const savedUi = JSON.parse(mem.get("nervess.ui.v1")!) as Record<string, unknown>;
      expect(savedUi).toMatchObject({
        bottomTab: "mixer",
        bottomOpen: true,
        browserOpen: false,
        logOpen: true,
        browserWidth: 250,
        logWidth: 280,
        bottomHeight: 320,
        workspace: "arrange",
        theme: "graphite",
        snap: "auto",
        agentOpen: true,
        helpOpen: false,
      });
      expect(savedUi).not.toHaveProperty("workspaceId");
    } finally {
      uninstall();
    }
  });

  it("ignores stored layouts whose sizes are zero or negative or whose tab is unknown", async () => {
    const cases = [
      ["unknown tab", { bottomTab: "bogus" }],
      ["negative height", { bottomHeight: -5 }],
      ["zero width", { browserWidth: 0 }],
      ["zero log width", { logWidth: 0 }],
    ] as const;
    for (const [label, bad] of cases) {
      const path = `/tmp/fix_bad_${label.replace(/ /g, "_")}.nsp`;
      const storedLayout = { ...PANE_LAYOUT, ...bad, browserOpen: false, logOpen: false };
      const { store, installWorkspaces } = await loadController({
        ui: { ...PANE_LAYOUT, workspace: "arrange" },
        ws: [{ key: path, ws: { active: "arrange", layouts: { arrange: storedLayout } } }],
      });
      const uninstall = installWorkspaces();
      try {
        store.setState({ project: { file: { path } } as never });
        expect(store.getState().ui, label).toMatchObject({ ...PANE_LAYOUT, workspace: "arrange" });
      } finally {
        uninstall();
      }
    }
  });

  it("ignores stored layouts whose pane sizes are outside LIMITS and keeps the window layout", async () => {
    const cases = [
      ["browserWidth above max", { browserWidth: 5000 }],
      ["browserWidth below min", { browserWidth: 159 }],
      ["logWidth above max", { logWidth: 1e12 }],
      ["logWidth below min", { logWidth: 0.5 }],
      ["bottomHeight above max", { bottomHeight: 999999 }],
      ["bottomHeight below min", { bottomHeight: 1 }],
    ] as const;
    for (const [label, bad] of cases) {
      const path = `/tmp/fix_out_of_range_${label.replace(/ /g, "_")}.nsp`;
      const storedLayout = { ...PANE_LAYOUT, ...bad, bottomTab: "mixer", bottomOpen: true, browserOpen: false, logOpen: false };
      const { mem, store, installWorkspaces } = await loadController({
        ui: { ...PANE_LAYOUT, workspace: "arrange" },
        ws: [{ key: path, ws: { active: "arrange", layouts: { arrange: storedLayout } } }],
      });
      const uninstall = installWorkspaces();
      try {
        store.setState({ project: { file: { path } } as never });
        expect(store.getState().ui, label).toMatchObject({ ...PANE_LAYOUT, workspace: "arrange" });
        await wait(500);
        const stored = JSON.parse(mem.get("nervess.workspaces.v1")!) as {
          key: string;
          ws: { layouts: Record<string, unknown> };
        }[];
        expect(stored.find((e) => e.key === path)?.ws.layouts, label).toEqual({ arrange: storedLayout });
        const savedUi = JSON.parse(mem.get("nervess.ui.v1")!) as Record<string, unknown>;
        expect(savedUi, label).toMatchObject({ browserWidth: 230, logWidth: 260, bottomHeight: 300 });
      } finally {
        uninstall();
      }
    }
  });

  it("accepts stored layouts at the pane size boundaries", async () => {
    const cases = [
      ["min", { browserWidth: 160, logWidth: 180, bottomHeight: 120 }],
      ["max", { browserWidth: 480, logWidth: 560, bottomHeight: 900 }],
    ] as const;
    for (const [label, sizes] of cases) {
      const path = `/tmp/fix_bounds_${label}.nsp`;
      const storedLayout = { bottomTab: "mixer", bottomOpen: true, browserOpen: false, logOpen: true, ...sizes };
      const { store, installWorkspaces } = await loadController({
        ui: { ...PANE_LAYOUT, workspace: "arrange" },
        ws: [{ key: path, ws: { active: "arrange", layouts: { arrange: storedLayout } } }],
      });
      const uninstall = installWorkspaces();
      try {
        store.setState({ project: { file: { path } } as never });
        expect(store.getState().ui, label).toMatchObject({ ...storedLayout, workspace: "arrange" });
      } finally {
        uninstall();
      }
    }
  });
});
