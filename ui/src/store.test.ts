import { afterEach, describe, expect, it, vi } from "vitest";
import { api, dispatchMessage, midiIn } from "./api/client";
import type { IoStatus, Metronome, Project } from "./api/types";
import { SEEK_LOG_MS, useStudio, withDeviceNames } from "./store";

describe("store", () => {
  it("keeps the selection", () => {
    useStudio.getState().select({ selectedTrack: 3 });
    expect(useStudio.getState().selectedTrack).toBe(3);
  });
});

describe("moving the playhead on a slow studio", () => {
  afterEach(() => vi.restoreAllMocks());
  it("sends one seek at a time and of those waiting only the last, so an old one cannot win", async () => {
    const sent: [number, () => void][] = [];
    vi.spyOn(api, "transport").mockImplementation((_a, beats) => new Promise((done) => sent.push([beats!, () => done({ playing: false, position_beats: beats! })])));
    const s = useStudio.getState();
    const all = [s.seek(0), s.seek(4), s.seek(8)];
    expect(sent.map(([b]) => b)).toEqual([0]);
    expect(useStudio.getState().transport.position_beats).toBe(8);
    sent[0][1]();
    await vi.waitFor(() => expect(sent).toHaveLength(2));
    // The answer to the first does not take the playhead back while the next is on its way.
    expect(useStudio.getState().transport.position_beats).toBe(8);
    expect(sent[1][0]).toBe(8);
    sent[1][1]();
    await Promise.all(all);
    expect(sent).toHaveLength(2);
    expect(useStudio.getState().transport.position_beats).toBe(8);
  });
});

describe("selection through undo", () => {
  const song = (clips: number[], tracks: number[]) =>
    ({
      name: "s",
      tracks: tracks.map((id) => ({ id, name: `T${id}`, kind: "instrument", instrument: null, bus: { effects: [] } })),
      clips: clips.map((id) => ({ id, track: 1, name: "", start: 0, length: 4, content: { type: "midi", notes: [] } })),
      master: { effects: [] },
    }) as unknown as Project;
  const sel = () => (({ selectedTrack, selectedClip, selectedClips }) => ({ selectedTrack, selectedClip, selectedClips }))(useStudio.getState());

  it("a deleted clip or track is selected again when it comes back, unless something else was picked", () => {
    const s = useStudio.getState();
    s.setProject(song([5, 6], [1, 2]));
    s.select({ selectedTrack: 1, selectedClip: 5, selectedClips: [5, 6] });
    s.setProject(song([6], [1, 2]));
    expect(sel()).toEqual({ selectedTrack: 1, selectedClip: null, selectedClips: [6] });
    s.setProject(song([], [2]));
    expect(sel()).toEqual({ selectedTrack: null, selectedClip: null, selectedClips: [] });
    s.setProject(song([5, 6], [1, 2]));
    expect(sel()).toEqual({ selectedTrack: 1, selectedClip: 5, selectedClips: [5, 6] });

    s.setProject(song([], [1, 2]));
    s.select({ selectedTrack: 2 });
    s.setProject(song([5, 6], [1, 2]));
    expect(sel()).toEqual({ selectedTrack: 2, selectedClip: null, selectedClips: [] });
    useStudio.setState({ project: null, selectedTrack: null, selectedClip: null, selectedClips: [] });
  });
});

describe("selection through undo of a copy", () => {
  it("goes back to the clips that were selected before the copies, for an undo only", async () => {
    vi.stubGlobal("fetch", vi.fn(async () => Response.json({ undone: true })));
    const song = (clips: number[]) =>
      ({ name: "s", tracks: [{ id: 1, name: "T", kind: "instrument", instrument: null, bus: { effects: [] } }], clips: clips.map((id) => ({ id, track: 1, name: "", start: 0, length: 4, content: { type: "midi", notes: [] } })), master: { effects: [] } }) as unknown as Project;
    const s = useStudio.getState();
    try {
      s.setProject(song([5, 6]));
      s.select({ selectedTrack: 1, selectedClip: 5, selectedClips: [5, 6] });
      s.setProject(song([5, 6, 7, 8]));
      s.select({ selectedClip: 7, selectedClips: [7, 8] });
      const undone = s.undo();
      s.setProject(song([5, 6]));
      await undone;
      expect(useStudio.getState().selectedClips).toEqual([5, 6]);
      expect(useStudio.getState().selectedClip).toBe(5);
      // A redo brings the copies back, selected; deleting them selects nothing else.
      s.setProject(song([5, 6, 7, 8]));
      expect(useStudio.getState().selectedClips).toEqual([7, 8]);
      s.setProject(song([5, 6]));
      expect(useStudio.getState().selectedClips).toEqual([]);
    } finally {
      vi.unstubAllGlobals();
      useStudio.setState({ project: null, selectedTrack: null, selectedClip: null, selectedClips: [] });
    }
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

  it("asks for the live input again when a read of it failed, and does not take it for an older studio", async () => {
    vi.useFakeTimers();
    let broken = true;
    vi.stubGlobal("fetch", vi.fn(async () => (broken ? Response.json({ error: "the device list is busy" }, { status: 500 }) : Response.json(status()))));
    try {
      useStudio.setState({ io: null, ioAvailable: null, connected: true });
      await useStudio.getState().loadIo();
      expect(useStudio.getState()).toMatchObject({ ioAvailable: null, ioError: "The device list is busy" });
      broken = false;
      await vi.advanceTimersByTimeAsync(2500);
      expect(useStudio.getState()).toMatchObject({ ioAvailable: true, ioError: null });
    } finally {
      vi.useRealTimers();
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
