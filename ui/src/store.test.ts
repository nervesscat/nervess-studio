import { afterEach, describe, expect, it, vi } from "vitest";
import { api, dispatchMessage, midiIn } from "./api/client";
import type { IoStatus, Metronome } from "./api/types";
import { SEEK_LOG_MS, useStudio, withDeviceNames } from "./store";

describe("store", () => {
  it("keeps the selection", () => {
    useStudio.getState().select({ selectedTrack: 3 });
    expect(useStudio.getState().selectedTrack).toBe(3);
  });
});

describe("controller focus", () => {
  it("points the controllers at the selected device, only when it changes", () => {
    const fetchMock = vi.fn(async (_url: string, _init?: RequestInit) => Response.json({}));
    vi.stubGlobal("fetch", fetchMock);
    try {
      useStudio.setState({ ioAvailable: true, selectedTrack: null, selectedDevice: null });
      useStudio.getState().select({ selectedTrack: 1, selectedDevice: 5 });
      useStudio.getState().select({ selectedClip: 9 });
      useStudio.getState().select({ selectedDevice: 5 });
      useStudio.getState().select({ selectedTrack: 2 });
      const calls = fetchMock.mock.calls.map(([url, init]) => [url, JSON.parse(String(init?.body))]);
      expect(calls).toEqual([
        ["/api/io/focus", { track: 1, device: 5 }],
        ["/api/io/focus", { track: 2, device: 5 }],
      ]);
      useStudio.setState({ ioAvailable: false });
      useStudio.getState().select({ selectedDevice: 6 });
      expect(fetchMock).toHaveBeenCalledTimes(2);
    } finally {
      vi.unstubAllGlobals();
      useStudio.setState({ ioAvailable: null, selectedTrack: null, selectedDevice: null, selectedClip: null });
    }
  });
});

describe("withDeviceNames", () => {
  const devices = [
    { kind: "synth.poly", name: "Poly" },
    { kind: "fx.delay", name: "Delay" },
  ];
  it("names new instruments and effects after their device", () => {
    const out = withDeviceNames(
      [
        { type: "set_instrument", track: 1, kind: "synth.poly", name: null },
        { type: "add_effect", track: null, kind: "fx.delay", name: null, index: null },
      ],
      devices,
    );
    expect(out.map((c) => c.name)).toEqual(["Poly", "Delay"]);
  });
  it("keeps given names, unknown kinds and other commands as they are", () => {
    const cmds = [
      { type: "set_instrument", track: 1, kind: "synth.poly", name: "Lead" },
      { type: "add_effect", track: 1, kind: "fx.unknown", name: null, index: null },
      { type: "add_track", name: "", kind: "instrument", color: null, index: null },
    ];
    expect(withDeviceNames(cmds, devices)).toEqual([cmds[0], { ...cmds[1], name: null }, cmds[2]]);
  });
});

describe("taste events", () => {
  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it("logs a burst of seeks once, where it landed", async () => {
    vi.useFakeTimers();
    const event = vi.spyOn(api, "event").mockResolvedValue(null);
    vi.spyOn(api, "transport").mockResolvedValue(null as never);
    for (const b of [4, 8, 12]) void useStudio.getState().seek(b);
    expect(event).not.toHaveBeenCalled();
    vi.advanceTimersByTime(SEEK_LOG_MS);
    expect(event.mock.calls).toEqual([["seek", { beats: 12 }]]);
  });

  it("switches the project's metronome with a command, and play is left to the studio", async () => {
    const event = vi.spyOn(api, "event").mockResolvedValue(null);
    vi.spyOn(api, "transport").mockResolvedValue(null as never);
    const run = vi.fn(async () => []);
    const metronome = { enabled: false, volume_db: -6 } as Metronome;
    const prev = useStudio.getState();
    useStudio.setState({ run, project: { ...(prev.project ?? {}), metronome } as never });
    try {
      await useStudio.getState().toggleMetronome();
      expect(run.mock.calls).toEqual([[{ type: "set_metronome", metronome: { ...metronome, enabled: true } }]]);
      void useStudio.getState().play();
      expect(event).not.toHaveBeenCalled();
    } finally {
      useStudio.setState({ run: prev.run, project: prev.project });
    }
  });
});

describe("live input in the store", () => {
  const status = (over: Partial<IoStatus> = {}): IoStatus => ({
    hardware: true,
    midi_inputs: [{ id: "k1", name: "Keys", connected: true }],
    audio_inputs: [],
    audio_input: null,
    monitoring: false,
    input_peak: [0, 0],
    settings: { mode: "overdub", quantize: null, punch: null, count_in: true, monitor: "off", audio_offset_ms: 0, midi_offset_ms: 0, pre_roll_bars: 0, loop_merge: false },
    state: "idle",
    record_start: null,
    learn: null,
    ...over,
  });
  const handlers = () => {
    const s = useStudio.getState();
    return { project: s.setProject, transport: s.setTransport, io: s.setIo };
  };

  it("takes io status and counting_in from the socket", () => {
    dispatchMessage({ type: "io", ...status({ state: "count_in", learn: { type: "tempo" } }) }, handlers());
    const io = useStudio.getState().io!;
    expect(io.state).toBe("count_in");
    expect(io.learn).toEqual({ type: "tempo" });
    expect("type" in io).toBe(false);
    expect(useStudio.getState().ioAvailable).toBe(true);
    dispatchMessage({ type: "transport", playing: false, position_beats: 0, counting_in: true }, handlers());
    expect(useStudio.getState().transport.counting_in).toBe(true);
    // An older server's transport message has no counting_in: not counting.
    dispatchMessage({ type: "transport", playing: true, position_beats: 1 }, handlers());
    expect(useStudio.getState().transport.counting_in).toBe(false);
  });

  it("buffers controller activity for the activity light", () => {
    dispatchMessage({ type: "midi_in", kind: "cc", channel: 0, number: 74, value: 64 }, handlers());
    expect(midiIn.latest).toEqual({ kind: "cc", channel: 0, number: 74, value: 64 });
  });

  it("fails soft without /api/io, and records / stops through it", async () => {
    const fetchMock = vi.fn(async (url: string) => {
      if (url === "/api/io") return new Response("not found", { status: 404 });
      if (url === "/api/io/record") return Response.json(status({ state: "recording" }));
      if (url === "/api/io/record/stop") return Response.json({ status: status(), created: [9] });
      return new Response("?", { status: 500 });
    });
    vi.stubGlobal("fetch", fetchMock);
    try {
      useStudio.setState({ io: null, ioAvailable: null });
      await useStudio.getState().loadIo();
      expect(useStudio.getState().ioAvailable).toBe(false);
      await useStudio.getState().toggleRecord();
      expect(fetchMock).toHaveBeenCalledTimes(1); // no record call without IO

      useStudio.getState().setIo(status());
      await useStudio.getState().toggleRecord();
      expect(useStudio.getState().io?.state).toBe("recording");
      await useStudio.getState().toggleRecord();
      expect(useStudio.getState().io?.state).toBe("idle");
      expect(fetchMock.mock.calls.map((c) => c[0])).toEqual(["/api/io", "/api/io/record", "/api/io/record/stop"]);
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it("a quick second record press stops what the first one started", async () => {
    let release: () => void = () => {};
    const fetchMock = vi.fn(async (url: string) => {
      if (url === "/api/io/record") {
        // The start answers late, after the second press.
        await new Promise<void>((r) => (release = r));
        return Response.json(status({ state: "count_in" }));
      }
      if (url === "/api/io/record/stop") return Response.json({ status: status(), created: [] });
      return new Response("?", { status: 500 });
    });
    vi.stubGlobal("fetch", fetchMock);
    try {
      useStudio.getState().setIo(status());
      const first = useStudio.getState().toggleRecord();
      const second = useStudio.getState().toggleRecord();
      await new Promise((r) => setTimeout(r, 0));
      release();
      await Promise.all([first, second]);
      expect(fetchMock.mock.calls.map((c) => c[0])).toEqual(["/api/io/record", "/api/io/record/stop"]);
      expect(useStudio.getState().io?.state).toBe("idle");
    } finally {
      vi.unstubAllGlobals();
    }
  });
});

describe("narrow window pane drawers and the wide layout", () => {
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.resetModules();
  });

  const memoryStorage = () => {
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
  };

  const loadStore = async (storage: Storage, narrow: () => boolean) => {
    vi.resetModules();
    vi.stubGlobal("localStorage", storage);
    vi.stubGlobal("window", { matchMedia: () => ({ matches: narrow() }) });
    const { useStudio: store } = await import("./store");
    return store;
  };

  it("toggles narrow drawers without touching the wide layout or its save", async () => {
    const { mem, storage } = memoryStorage();
    mem.set("nervess.ui.v1", JSON.stringify({ browserOpen: true, logOpen: false, workspace: "arrange" }));
    const store = await loadStore(storage, () => true);
    expect(store.getState().ui).toMatchObject({ browserOpen: true, logOpen: false });
    expect(store.getState().drawer).toBeNull();
    store.getState().togglePane("browser");
    expect(store.getState().drawer).toBe("browser");
    expect(store.getState().ui).toMatchObject({ browserOpen: true, logOpen: false });
    store.getState().togglePane("log");
    expect(store.getState().drawer).toBe("log");
    store.getState().togglePane("log");
    expect(store.getState().drawer).toBeNull();
    // Another setting saved narrow keeps the wide pane flags as they were.
    store.getState().setUi({ theme: "daylight" });
    const saved = JSON.parse(mem.get("nervess.ui.v1")!) as Record<string, unknown>;
    expect(saved).toMatchObject({ browserOpen: true, logOpen: false, theme: "daylight" });
  });

  it("keeps the wide layout another page saved while this narrow page changes drawers or theme", async () => {
    const { mem, storage } = memoryStorage();
    mem.set("nervess.ui.v1", JSON.stringify({ browserOpen: true, logOpen: false }));
    const store = await loadStore(storage, () => true);
    mem.set("nervess.ui.v1", JSON.stringify({ browserOpen: false, logOpen: true }));
    store.getState().togglePane("browser");
    store.getState().togglePane("browser");
    store.getState().setUi({ theme: "daylight" });
    const saved = JSON.parse(mem.get("nervess.ui.v1")!) as Record<string, unknown>;
    expect(saved).toMatchObject({ browserOpen: false, logOpen: true, theme: "daylight" });
  });

  it("does not borrow another workspace's pane flags when a narrow page saves a setting", async () => {
    const { mem, storage } = memoryStorage();
    mem.set("nervess.ui.v1", JSON.stringify({ browserOpen: true, logOpen: true, workspace: "arrange" }));
    const store = await loadStore(storage, () => true);
    // Another page switched to Mix (closed) while this narrow page still shows Arrange.
    mem.set("nervess.ui.v1", JSON.stringify({ browserOpen: false, logOpen: false, workspace: "mix" }));
    store.getState().setUi({ theme: "daylight" });
    const saved = JSON.parse(mem.get("nervess.ui.v1")!) as Record<string, unknown>;
    expect(saved).toMatchObject({ browserOpen: true, logOpen: true, workspace: "arrange", theme: "daylight" });
  });

  it("keeps the active workspace's stored wide layout when the UI save names another workspace", async () => {
    const { mem, storage } = memoryStorage();
    mem.set("nervess.ui.v1", JSON.stringify({ browserOpen: true, logOpen: true, workspace: "arrange" }));
    const store = await loadStore(storage, () => true);
    // Another page closed Browser wide in Arrange, then switched to Mix.
    const arrangeLeft = {
      bottomTab: "pianoroll",
      bottomOpen: false,
      browserOpen: false,
      logOpen: true,
      browserWidth: 230,
      logWidth: 260,
      bottomHeight: 300,
    };
    const mixLeft = { ...arrangeLeft, bottomTab: "mixer", bottomOpen: true, browserOpen: false, logOpen: false };
    mem.set(
      "nervess.workspaces.v1",
      JSON.stringify([{ key: "(unsaved)", ws: { active: "mix", layouts: { arrange: arrangeLeft, mix: mixLeft } } }]),
    );
    mem.set("nervess.ui.v1", JSON.stringify({ browserOpen: false, logOpen: false, workspace: "mix" }));
    store.getState().setUi({ theme: "daylight" });
    const saved = JSON.parse(mem.get("nervess.ui.v1")!) as Record<string, unknown>;
    expect(saved).toMatchObject({ browserOpen: false, logOpen: true, workspace: "arrange", theme: "daylight" });
  });

  it("does not borrow another workspace's stored flags when this workspace has none", async () => {
    const { mem, storage } = memoryStorage();
    mem.set("nervess.ui.v1", JSON.stringify({ browserOpen: true, logOpen: true, workspace: "arrange" }));
    const store = await loadStore(storage, () => true);
    const mixLeft = {
      bottomTab: "mixer",
      bottomOpen: true,
      browserOpen: false,
      logOpen: false,
      browserWidth: 230,
      logWidth: 260,
      bottomHeight: 300,
    };
    mem.set("nervess.workspaces.v1", JSON.stringify([{ key: "(unsaved)", ws: { active: "mix", layouts: { mix: mixLeft } } }]));
    mem.set("nervess.ui.v1", JSON.stringify({ browserOpen: false, logOpen: false, workspace: "mix" }));
    store.getState().setUi({ theme: "daylight" });
    const saved = JSON.parse(mem.get("nervess.ui.v1")!) as Record<string, unknown>;
    expect(saved).toMatchObject({ browserOpen: true, logOpen: true, workspace: "arrange", theme: "daylight" });
  });

  it("keeps current pane flags when the stored workspace layout is rejected for out-of-range sizes", async () => {
    const stored = {
      bottomTab: "pianoroll",
      bottomOpen: false,
      browserOpen: false,
      logOpen: true,
      browserWidth: 5000,
      logWidth: 260,
      bottomHeight: 300,
    };
    // This narrow page shows Arrange with browser open and log closed; another page saved the UI naming Mix.
    const bad = memoryStorage();
    bad.mem.set("nervess.ui.v1", JSON.stringify({ workspace: "arrange", browserOpen: true, logOpen: false }));
    bad.mem.set(
      "nervess.workspaces.v1",
      JSON.stringify([{ key: "(unsaved)", ws: { active: "arrange", layouts: { arrange: stored } } }]),
    );
    const badStore = await loadStore(bad.storage, () => true);
    bad.mem.set("nervess.ui.v1", JSON.stringify({ workspace: "mix", browserOpen: false, logOpen: false }));
    badStore.getState().setUi({ theme: "daylight" });
    let saved = JSON.parse(bad.mem.get("nervess.ui.v1")!) as Record<string, unknown>;
    expect(saved).toMatchObject({ browserOpen: true, logOpen: false, workspace: "arrange", theme: "daylight" });

    // A valid stored layout (boundary sizes, extra keys ignored) still supplies the wide flags.
    const good = memoryStorage();
    good.mem.set("nervess.ui.v1", JSON.stringify({ workspace: "arrange", browserOpen: true, logOpen: false }));
    good.mem.set(
      "nervess.workspaces.v1",
      JSON.stringify([
        {
          key: "(unsaved)",
          ws: {
            active: "arrange",
            layouts: {
              arrange: {
                bottomTab: "pianoroll",
                bottomOpen: false,
                browserOpen: false,
                logOpen: true,
                browserWidth: 480,
                logWidth: 560,
                bottomHeight: 900,
                extra: true,
              },
            },
          },
        },
      ]),
    );
    const goodStore = await loadStore(good.storage, () => true);
    good.mem.set("nervess.ui.v1", JSON.stringify({ workspace: "mix", browserOpen: false, logOpen: false }));
    goodStore.getState().setUi({ theme: "daylight" });
    saved = JSON.parse(good.mem.get("nervess.ui.v1")!) as Record<string, unknown>;
    expect(saved).toMatchObject({ browserOpen: false, logOpen: true, workspace: "arrange", theme: "daylight" });
  });

  it("still saves a narrow setting when stored workspace layouts are malformed", async () => {
    const { mem, storage } = memoryStorage();
    mem.set("nervess.ui.v1", JSON.stringify({ browserOpen: true, logOpen: true, workspace: "arrange" }));
    const store = await loadStore(storage, () => true);
    mem.set("nervess.workspaces.v1", JSON.stringify([{ key: "(unsaved)", ws: { active: "mix", layouts: null } }]));
    mem.set("nervess.ui.v1", JSON.stringify({ browserOpen: false, logOpen: false, workspace: "mix" }));
    store.getState().setUi({ theme: "daylight" });
    const saved = JSON.parse(mem.get("nervess.ui.v1")!) as Record<string, unknown>;
    expect(saved).toMatchObject({ browserOpen: true, logOpen: true, workspace: "arrange", theme: "daylight" });
  });

  it("saves a narrow layout command's wide pane flags and brings the drawer in line", async () => {
    const { mem, storage } = memoryStorage();
    mem.set("nervess.ui.v1", JSON.stringify({ browserOpen: true, logOpen: true, workspace: "arrange" }));
    const store = await loadStore(storage, () => true);
    store.getState().setLayout({ browserOpen: false, logOpen: false, workspace: "mix" });
    expect(store.getState().drawer).toBeNull();
    let saved = JSON.parse(mem.get("nervess.ui.v1")!) as Record<string, unknown>;
    expect(saved).toMatchObject({ browserOpen: false, logOpen: false, workspace: "mix" });
    store.getState().setLayout({ browserOpen: true, logOpen: true, workspace: "arrange" });
    expect(store.getState().drawer).toBe("browser");
    saved = JSON.parse(mem.get("nervess.ui.v1")!) as Record<string, unknown>;
    expect(saved).toMatchObject({ browserOpen: true, logOpen: true, workspace: "arrange" });
  });

  it("updates the wide pane flags from wide toggles, and only the drawer when narrow", async () => {
    const { mem, storage } = memoryStorage();
    mem.set("nervess.ui.v1", JSON.stringify({ browserOpen: true, logOpen: true }));
    let narrow = false;
    const store = await loadStore(storage, () => narrow);
    expect(store.getState().drawer).toBeNull();
    store.getState().togglePane("browser");
    expect(store.getState().ui.browserOpen).toBe(false);
    expect(store.getState().drawer).toBeNull();
    store.getState().showPane("browser");
    expect(store.getState().ui.browserOpen).toBe(true);
    store.getState().togglePane("log");
    expect(store.getState().ui.logOpen).toBe(false);
    const saved = JSON.parse(mem.get("nervess.ui.v1")!) as Record<string, unknown>;
    expect(saved).toMatchObject({ browserOpen: true, logOpen: false });
    narrow = true;
    store.getState().togglePane("log");
    expect(store.getState().drawer).toBe("log");
    expect(store.getState().ui).toMatchObject({ browserOpen: true, logOpen: false });
  });

  it("keeps stored wide flags when a same-workspace UI save is partial or an array", async () => {
    const arrangeLeft = {
      bottomTab: "pianoroll",
      bottomOpen: false,
      browserOpen: false,
      logOpen: true,
      browserWidth: 230,
      logWidth: 260,
      bottomHeight: 300,
    };
    const seedWs = JSON.stringify([{ key: "(unsaved)", ws: { active: "arrange", layouts: { arrange: arrangeLeft } } }]);

    // A partial object naming Arrange has no readable pane flags: fall back to Arrange's stored layout.
    const partial = memoryStorage();
    partial.mem.set("nervess.ui.v1", JSON.stringify({ workspace: "arrange", browserOpen: true }));
    partial.mem.set("nervess.workspaces.v1", seedWs);
    const partialStore = await loadStore(partial.storage, () => true);
    partialStore.getState().setUi({ theme: "daylight" });
    let saved = JSON.parse(partial.mem.get("nervess.ui.v1")!) as Record<string, unknown>;
    expect(saved).toMatchObject({ browserOpen: false, logOpen: true, workspace: "arrange", theme: "daylight" });

    // An array UI save is equally unreadable and falls back the same way.
    const array = memoryStorage();
    array.mem.set("nervess.ui.v1", JSON.stringify([]));
    array.mem.set("nervess.workspaces.v1", seedWs);
    const arrayStore = await loadStore(array.storage, () => true);
    arrayStore.getState().setUi({ theme: "daylight" });
    saved = JSON.parse(array.mem.get("nervess.ui.v1")!) as Record<string, unknown>;
    expect(saved).toMatchObject({ browserOpen: false, logOpen: true, workspace: "arrange", theme: "daylight" });
  });

  it("prefers a valid same-workspace UI save and keeps explicit layout commands as given", async () => {
    const arrangeLeft = {
      bottomTab: "pianoroll",
      bottomOpen: false,
      browserOpen: false,
      logOpen: true,
      browserWidth: 230,
      logWidth: 260,
      bottomHeight: 300,
    };
    const { mem, storage } = memoryStorage();
    mem.set("nervess.ui.v1", JSON.stringify({ workspace: "arrange", browserOpen: true, logOpen: true }));
    mem.set(
      "nervess.workspaces.v1",
      JSON.stringify([{ key: "(unsaved)", ws: { active: "arrange", layouts: { arrange: arrangeLeft } } }]),
    );
    const store = await loadStore(storage, () => true);
    // Another page saved a valid wide layout for Arrange while this narrow page stayed open.
    mem.set("nervess.ui.v1", JSON.stringify({ workspace: "arrange", browserOpen: true, logOpen: false }));
    store.getState().setUi({ theme: "daylight" });
    let saved = JSON.parse(mem.get("nervess.ui.v1")!) as Record<string, unknown>;
    expect(saved).toMatchObject({ browserOpen: true, logOpen: false, workspace: "arrange", theme: "daylight" });

    // A layout command with pane flags keeps its own flags even when the saved UI is partial.
    mem.set("nervess.ui.v1", JSON.stringify({ workspace: "arrange", browserOpen: true }));
    store.getState().setLayout({ browserOpen: true, logOpen: true, workspace: "arrange" });
    saved = JSON.parse(mem.get("nervess.ui.v1")!) as Record<string, unknown>;
    expect(saved).toMatchObject({ browserOpen: true, logOpen: true, workspace: "arrange" });
  });
});
