import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { subscribe } from "../../api/client";
import type { ExportFormat, ExportMessage, ExportPreset, Exported, Project, Track } from "../../api/types";
import { useStudio } from "../../store";
import { ExportDialogBody } from ".";
import { useExportJob } from "./job";
import {
  folderOf,
  intoFolder,
  applyPreset,
  buildRequest,
  DEFAULT_OPTIONS,
  defaultStems,
  fitToFormats,
  isrcOk,
  loadOptions,
  problem,
  saveOptions,
  stemRows,
} from "./options";
import { fileFacts, ProgressView, ResultView } from "./Report";

const FORMATS: ExportFormat[] = [
  { id: "wav", name: "WAV", ext: "wav", bit_depths: ["16", "24", "32f"], lossy: false, bitrates_kbps: [] },
  { id: "flac", name: "FLAC", ext: "flac", bit_depths: ["16", "24"], lossy: false, bitrates_kbps: [] },
  { id: "mp3", name: "MP3", ext: "mp3", bit_depths: [], lossy: true, bitrates_kbps: [128, 192, 256, 320] },
];

const track = (id: number, extra: Partial<Track> = {}): Track => ({
  id,
  name: `T${id}`,
  kind: "instrument",
  color: "",
  instrument: null,
  bus: { volume_db: 0, pan: 0, effects: [] },
  mute: false,
  solo: false,
  armed: false,
  ...extra,
});

const project = (extra: Partial<Project> = {}) =>
  ({ name: "Song", tracks: [], clips: [], loop_region: null, ...extra }) as unknown as Project;

const exported = (extra: Partial<Exported> = {}): Exported => ({
  path: "/data/exports/Song.wav",
  track: null,
  name: "Song",
  format: "wav",
  bit_depth: "24",
  sample_rate: 48000,
  channels: 2,
  seconds: 62.5,
  bytes: 18_000_000,
  gain_db: -2.1,
  limited_db: 0,
  short_of_target: false,
  loudness: {
    integrated_lufs: -14.02,
    short_term_max_lufs: -11.4,
    momentary_max_lufs: -9.8,
    lra: 5.3,
    true_peak_db: -0.6,
    sample_peak_db: -0.9,
    plr_db: 13.4,
    short_term_lufs: [null, -20, -15, -12, -14, null, -13],
    platforms: [
      { name: "Spotify", target_lufs: -14, max_true_peak_db: -1, gain_db: 0, true_peak_over: true, verdict: "plays as is" },
      { name: "Apple Music", target_lufs: -16, max_true_peak_db: -1, gain_db: -2, true_peak_over: false, verdict: "turned down 2.0 dB" },
    ],
  },
  ...extra,
});

describe("export request", () => {
  it("builds a stems body with tracks, loudness, tags and a selection", () => {
    const req = buildRequest(
      {
        ...DEFAULT_OPTIONS,
        what: "both",
        tracks: [3, 5],
        range: "selection",
        fromBeats: 8,
        toBeats: 24,
        format: "flac",
        bitDepth: "16",
        dither: "shaped",
        normalize: "lufs",
        lufs: -16,
        truePeakDb: -1,
        limit: true,
        channels: "mono",
        path: " /out ",
        meta: { ...DEFAULT_OPTIONS.meta, title: "Song", artist: " Me ", isrc: "us-abc-26-00001", track_number: "3" },
      },
      FORMATS,
    );
    expect(req).toEqual({
      kind: "stems",
      path: "/out",
      range: { kind: "selection", from_beats: 8, to_beats: 24 },
      format: "flac",
      bit_depth: "16",
      sample_rate: 48000,
      dither: "shaped",
      normalize: { mode: "lufs", lufs: -16, true_peak_db: -1, limit: true },
      tail_seconds: 2,
      channels: "mono",
      metadata: { title: "Song", artist: "Me", isrc: "USABC2600001", track_number: 3 },
      stems: { tracks: [3, 5], master_fx: true, mix: true, same_gain_as_mix: true },
    });
  });

  it("a lossy mix sends its bitrate, no dither, no stems and no path", () => {
    const req = buildRequest({ ...DEFAULT_OPTIONS, format: "mp3", bitrateKbps: 256, normalize: "peak", peakDb: -0.3 }, FORMATS);
    expect(req.kind).toBe("mix");
    expect(req.bitrate_kbps).toBe(256);
    expect(req.dither).toBe("none");
    expect(req.normalize).toEqual({ mode: "peak", db: -0.3 });
    expect(req.range).toEqual({ kind: "song" });
    expect("stems" in req || "path" in req).toBe(false);
    // 32-bit float is not dithered either.
    expect(buildRequest({ ...DEFAULT_OPTIONS, bitDepth: "32f" }, FORMATS).dither).toBe("none");
  });

  it("fits remembered options to the formats offered, and checks ISRC and ranges", () => {
    expect(fitToFormats({ ...DEFAULT_OPTIONS, format: "opus" }, FORMATS).format).toBe("wav");
    expect(fitToFormats({ ...DEFAULT_OPTIONS, format: "flac", bitDepth: "32f" }, FORMATS).bitDepth).toBe("24");
    expect(fitToFormats({ ...DEFAULT_OPTIONS, format: "mp3", bitrateKbps: 300 }, FORMATS).bitrateKbps).toBe(320);
    expect(isrcOk("US-ABC-26-00001")).toBe(true);
    expect(isrcOk("")).toBe(true);
    expect(isrcOk("US-AB-26-0001")).toBe(false);
    const p = project();
    expect(problem({ ...DEFAULT_OPTIONS, range: "loop" }, p, FORMATS)).toMatch(/loop/i);
    expect(problem({ ...DEFAULT_OPTIONS, range: "selection", fromBeats: 4, toBeats: 4 }, p, FORMATS)).toMatch(/must end after/);
    expect(problem({ ...DEFAULT_OPTIONS, meta: { ...DEFAULT_OPTIONS.meta, isrc: "nope" } }, p, FORMATS)).toMatch(/ISRC/);
    expect(problem(DEFAULT_OPTIONS, p, FORMATS)).toBeNull();
  });

  it("lists groups with their tracks and picks the server's default stems", () => {
    const tracks = [track(1), track(2, { kind: "group" }), track(3, { group: 2 }), track(4, { mute: true }), track(5, { kind: "return", mute: true })];
    expect(stemRows(tracks).map((r) => [r.track.id, r.depth])).toEqual([[1, 0], [2, 0], [3, 1], [4, 0], [5, 0]]);
    expect(defaultStems(tracks)).toEqual([1, 2, 5]);
  });

  it("remembers options but not the title or the tracks, and survives broken storage", () => {
    const mem = new Map<string, string>();
    const storage = { getItem: (k: string) => mem.get(k) ?? null, setItem: (k: string, v: string) => void mem.set(k, v) };
    saveOptions({ ...DEFAULT_OPTIONS, format: "flac", tracks: [1], meta: { ...DEFAULT_OPTIONS.meta, title: "X", artist: "A" } }, "/a.nervess", storage);
    const back = loadOptions("/a.nervess", storage);
    expect(back.format).toBe("flac");
    expect(back.tracks).toBeNull();
    expect(back.meta).toMatchObject({ title: "", artist: "A" });
    const broken = {
      getItem: () => {
        throw new Error("denied");
      },
      setItem: () => {
        throw new Error("denied");
      },
    };
    expect(loadOptions("", broken)).toEqual(DEFAULT_OPTIONS);
    expect(() => saveOptions(DEFAULT_OPTIONS, "", broken)).not.toThrow();
  });
});

describe("the options in another song", () => {
  const data = new Map<string, string>();
  const storage = { getItem: (k: string) => data.get(k) ?? null, setItem: (k: string, v: string) => void data.set(k, v) };
  it("keep the folder but not the file, which would be written over", () => {
    const meta = { ...DEFAULT_OPTIONS.meta, artist: "Me", isrc: "AA-BBB-27-00001", track_number: "3" };
    saveOptions({ ...DEFAULT_OPTIONS, format: "flac", range: "selection", path: "/music/out/beat.flac", meta }, "/beat.nervess", storage);
    expect(loadOptions("/beat.nervess", storage)).toMatchObject({ path: "/music/out/beat.flac", range: "selection", meta: { isrc: "AA-BBB-27-00001", track_number: "3" } });
    expect(loadOptions("/other.nervess", storage)).toMatchObject({ path: "/music/out", range: "song", format: "flac", meta: { artist: "Me", isrc: "", track_number: "" } });
  });
  it("keep a folder as it is", () => {
    saveOptions({ ...DEFAULT_OPTIONS, path: "/music/out/" }, "/beat.nervess", storage);
    expect(loadOptions("/other.nervess", storage).path).toBe("/music/out");
  });
});

describe("choosing the folder", () => {
  it("starts where the typed path is, and keeps the file name of a mix", () => {
    expect(folderOf("/music/out/song.wav")).toBe("/music/out");
    expect(folderOf("/music/out/")).toBe("/music/out");
    expect(folderOf("song.wav")).toBe("");
    expect(intoFolder("/music/out/song.wav", "/tmp/x", "mix")).toBe("/tmp/x/song.wav");
    expect(intoFolder("song.wav", "/", "mix")).toBe("/song.wav");
    expect(intoFolder("", "/tmp/x", "mix")).toBe("/tmp/x");
    expect(intoFolder("/a/b.wav", "/tmp/x", "stems")).toBe("/tmp/x");
  });
});

describe("export job", () => {
  const fetchMock = vi.fn();
  beforeEach(() => {
    useExportJob.setState({ job: null, phase: "idle", progress: null, files: [], error: null, early: new Map() });
    fetchMock.mockReset();
    vi.stubGlobal("fetch", fetchMock);
  });
  afterEach(() => vi.unstubAllGlobals());

  const reply = (status: number, body: unknown) => new Response(JSON.stringify(body), { status });

  it("posts the request, then progress messages move the bar", async () => {
    fetchMock.mockResolvedValueOnce(reply(202, { job: 7 }));
    const req = buildRequest(DEFAULT_OPTIONS, FORMATS);
    await useExportJob.getState().start(req);
    const [url, init] = fetchMock.mock.calls[0];
    expect(url).toBe("/api/export");
    expect(init.method).toBe("POST");
    expect(JSON.parse(init.body)).toEqual(req);
    expect(useExportJob.getState()).toMatchObject({ job: 7, phase: "running" });

    const s = useExportJob.getState();
    // Another job's message is not ours.
    s.receive({ type: "export", job: 3, state: "running", progress: { stage: "x", file: "x", index: 0, count: 1, fraction: 0.9 } });
    expect(useExportJob.getState().progress).toBeNull();
    s.receive({ type: "export", job: 7, state: "running", progress: { stage: "Rendering", file: "02 Bass.wav", index: 1, count: 5, fraction: 0.42 } });
    const html = renderToStaticMarkup(<ProgressView progress={useExportJob.getState().progress} onCancel={() => {}} />);
    expect(html).toContain("Rendering");
    expect(html).toContain("2/5");
    expect(html).toContain("02 Bass.wav");
    expect(html).toContain("width:42%");
  });

  it("a message that beats the POST reply is kept for the job", async () => {
    let resolve: (r: Response) => void = () => {};
    fetchMock.mockReturnValueOnce(new Promise<Response>((r) => (resolve = r)));
    const started = useExportJob.getState().start(buildRequest(DEFAULT_OPTIONS, FORMATS));
    useExportJob.getState().receive({ type: "export", job: 9, state: "done", files: [exported()] });
    resolve(reply(202, { job: 9 }));
    await started;
    expect(useExportJob.getState()).toMatchObject({ job: 9, phase: "done" });
  });

  it("an error reply shows inline", async () => {
    fetchMock.mockResolvedValueOnce(reply(400, { error: "cover: not a PNG or JPEG" }));
    await useExportJob.getState().start(buildRequest(DEFAULT_OPTIONS, FORMATS));
    expect(useExportJob.getState()).toMatchObject({ phase: "failed", error: "Cover: not a PNG or JPEG" });
  });

  it("cancel posts to the job, and the cancelled message ends it", async () => {
    useExportJob.setState({ job: 4, phase: "running" });
    fetchMock.mockResolvedValueOnce(reply(200, { ok: true }));
    await useExportJob.getState().cancel();
    expect(fetchMock.mock.calls[0][0]).toBe("/api/export/4/cancel");
    expect(fetchMock.mock.calls[0][1].method).toBe("POST");
    useExportJob.getState().receive({ type: "export", job: 4, state: "cancelled" });
    expect(useExportJob.getState().phase).toBe("cancelled");
  });

  it("a reopened dialog finds the running job", async () => {
    fetchMock.mockResolvedValueOnce(
      reply(200, { jobs: [{ job: 1, state: "done", files: [] }, { job: 2, state: "running", progress: { stage: "Encoding", file: "a", index: 0, count: 1, fraction: 0.5 } }] }),
    );
    await useExportJob.getState().resume();
    expect(fetchMock.mock.calls[0][0]).toBe("/api/export/jobs");
    expect(useExportJob.getState()).toMatchObject({ job: 2, phase: "running", progress: { stage: "Encoding" } });
  });
});

describe("export report", () => {
  it("names each section of a sections export, and the one file of a whole song the mix", () => {
    const html = (...files: Parameters<typeof exported>[0][]) => renderToStaticMarkup(<ResultView files={files.map((f) => exported(f))} />);
    expect(html({ name: "Intro", path: "/s/01 Intro.wav" }, { name: "Verse", path: "/s/02 Verse.wav" })).toMatch(/>Intro<.*>Verse</);
    expect(html({ name: "Song" })).toContain(">Mix<");
  });

  it("says which stem is silent", () => {
    const quiet = exported({ track: 2, name: "Bass", path: "/s/02 Bass.wav" });
    const html = renderToStaticMarkup(<ResultView files={[exported(), { ...quiet, loudness: { ...quiet.loudness, integrated_lufs: null, sample_peak_db: -200 } }]} />);
    expect(html.match(/>Silent</g)).toHaveLength(1);
  });

  it("done shows the loudness numbers, the sparkline and the platforms", () => {
    const html = renderToStaticMarkup(<ResultView files={[exported({ track: 2, name: "Bass", path: "/s/02 Bass.wav" }), exported()]} />);
    expect(html).toContain("Mix");
    expect(html).toContain("Copy path");
    expect(html).toContain("-14.0 LUFS");
    expect(html).toContain("-11.4 LUFS");
    expect(html).toContain("5.3 LU");
    expect(html).toContain("-0.6 dBTP");
    expect(html).toMatch(/<svg[^>]*class="exd-spark"/);
    // Silent seconds break the line into two runs.
    expect((html.match(/d="([^"]*)"/)?.[1].match(/M/g) ?? []).length).toBe(2);
    expect(html).toContain("Apple Music");
    expect(html).toContain("turned down 2.0 dB");
    expect(html).toMatch(/Peak (too high|[\d.]+ dB over)/);
    expect(html).toContain("-2.0 dB");
  });
});

describe("export socket messages", () => {
  it("reach the export handler", () => {
    const sockets: { onmessage?: (e: { data: string }) => void; close: () => void }[] = [];
    class FakeSocket {
      onmessage?: (e: { data: string }) => void;
      onopen?: () => void;
      onclose?: () => void;
      constructor() {
        sockets.push(this);
      }
      close() {}
    }
    vi.stubGlobal("WebSocket", FakeSocket);
    vi.stubGlobal("location", { protocol: "http:", host: "localhost" });
    const got: ExportMessage[] = [];
    const off = subscribe({ project: () => {}, export: (m) => got.push(m) });
    const msg: ExportMessage = { type: "export", job: 1, state: "failed", error: "disk full" };
    sockets[0].onmessage?.({ data: JSON.stringify(msg) });
    expect(got).toEqual([msg]);
    off();
    vi.unstubAllGlobals();
  });
});

describe("export dialog", () => {
  it("opens on the form with the project's name as the title", () => {
    useExportJob.setState({ job: null, phase: "idle", progress: null, files: [], error: null, early: new Map() });
    useStudio.setState({ dialog: "export", project: project({ name: "Night Drive", tracks: [track(1, { name: "Lead" })] }) });
    const html = renderToStaticMarkup(<ExportDialogBody />);
    expect(html).toContain('role="dialog"');
    expect(html).toContain('value="Night Drive"');
    expect(html).toContain("Loop (none set)");
    useStudio.setState({ dialog: null });
  });
});

describe("presets, sections and wrap tail", () => {
  const CD: ExportPreset = {
    id: "cd",
    name: "CD master",
    description: "16-bit at 44.1 kHz",
    kind: "mix",
    options: {
      range: { kind: "song" },
      format: "wav",
      bit_depth: "16",
      sample_rate: 44100,
      render_rate: 48000,
      dither: "shaped",
      normalize: { mode: "peak", db: -0.3 },
      tail_seconds: 4,
      wrap_tail: false,
      channels: "stereo",
    },
  };
  const STEMS: ExportPreset = {
    id: "stems",
    name: "Stems for mixing",
    description: "one file per track",
    kind: "stems",
    options: {
      range: { kind: "loop" },
      format: "wav",
      bit_depth: "24",
      sample_rate: 48000,
      dither: "none",
      normalize: { mode: "none" },
      tail_seconds: 0,
      wrap_tail: true,
      channels: "stereo",
    },
    stems: { master_fx: false, mix: true, same_gain_as_mix: false },
  };

  it("a preset sets format, level and range but keeps tags, path and tracks", () => {
    const base = {
      ...DEFAULT_OPTIONS,
      format: "flac",
      path: "/out/master",
      tracks: [3],
      meta: { ...DEFAULT_OPTIONS.meta, artist: "Nervess" },
    };
    const o = applyPreset(base, CD);
    expect(o.format).toBe("wav");
    expect(o.bitDepth).toBe("16");
    expect(o.sampleRate).toBe(44100);
    expect(o.normalize).toBe("peak");
    expect(o.peakDb).toBe(-0.3);
    expect(o.tailSeconds).toBe(4);
    expect(o.meta.artist).toBe("Nervess");
    expect(o.path).toBe("/out/master");
    expect(o.tracks).toEqual([3]);
  });

  it("a stems preset sets what is rendered, its stem options and the loop range", () => {
    const o = applyPreset(DEFAULT_OPTIONS, STEMS);
    expect(o.what).toBe("both");
    expect(o.masterFx).toBe(false);
    expect(o.sameGainAsMix).toBe(false);
    expect(o.range).toBe("loop");
    expect(o.wrapTail).toBe(true);
    const req = buildRequest(o, FORMATS);
    expect(req.kind).toBe("stems");
    expect(req.wrap_tail).toBe(true);
    expect(req.stems).toEqual({ master_fx: false, mix: true, same_gain_as_mix: false });
  });

  it("sections need markers, send kind sections, and wrap_tail is only sent when on", () => {
    const sections = { ...DEFAULT_OPTIONS, what: "sections" as const };
    expect(problem(sections, project({ markers: [] }), FORMATS)).toMatch(/markers/);
    const marked = project({ markers: [{ id: 1, beat: 0, name: "Intro", color: "" }] });
    expect(problem(sections, marked, FORMATS)).toBeNull();
    // A range or an empty track list left from another render does not stand in the way.
    expect(problem({ ...sections, range: "loop" }, marked, FORMATS)).toBeNull();
    expect(problem({ ...sections, range: "selection", fromBeats: 4, toBeats: 4, tracks: [] }, marked, FORMATS)).toBeNull();
    const req = buildRequest(sections, FORMATS);
    expect(req.kind).toBe("sections");
    expect(req.stems).toBeUndefined();
    expect(req).not.toHaveProperty("wrap_tail");
    expect(buildRequest({ ...sections, wrapTail: true }, FORMATS).wrap_tail).toBe(true);
  });
});

describe("a file's facts", () => {
  it("name the units, and a lossy file's bitrate in place of its depth", () => {
    expect(fileFacts(exported({ format: "wav", bit_depth: "24", sample_rate: 48000, channels: 2 }))).toBe("WAV · 24-bit · 48 kHz · stereo");
    expect(fileFacts(exported({ format: "mp3", bitrate_kbps: 320, sample_rate: 44100, channels: 1 }))).toBe("MP3 · 320 kbps · 44.1 kHz · mono");
  });
});
