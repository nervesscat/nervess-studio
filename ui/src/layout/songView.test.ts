import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Project } from "../api/types";
import { getAb, setAb } from "../panels/DeviceRack/abStore";
import { useExportJob } from "../panels/Export/job";
import { useStudio } from "../store";
import { anotherSong, installSongView } from "./songView";

const song = (path: string | null, revision = 0, name = path ?? "new") =>
  ({ tracks: [{ id: 1, name, bus: { effects: [] } }], clips: [], master: { effects: [] }, revision, file: { path, dirty: false } }) as unknown as Project;
const open = (p: Project) => useStudio.getState().setProject(p);
const ui = () => useStudio.getState().ui;

describe("what is open in a song stays with the song", () => {
  let off = () => {};
  beforeEach(() => {
    const data = new Map<string, string>();
    vi.stubGlobal("localStorage", { getItem: (k: string) => data.get(k) ?? null, setItem: (k: string, v: string) => void data.set(k, v), removeItem: (k: string) => void data.delete(k) });
    useStudio.setState({ project: null });
    useStudio.getState().setUi({ automationOpen: [], collapsedGroups: [] });
    off = installSongView();
  });
  afterEach(() => {
    off();
    vi.unstubAllGlobals();
  });

  it("does not turn up in another song, and is back with its own", () => {
    open(song("/a.nervess"));
    useStudio.getState().setUi({ automationOpen: [1], collapsedGroups: [7] });
    useStudio.getState().select({ selectedTrack: 1 });
    open(song("/b.nervess"));
    expect(useStudio.getState().selectedTrack).toBeNull();
    expect(ui()).toMatchObject({ automationOpen: [], collapsedGroups: [] });
    open(song("/a.nervess"));
    expect(ui()).toMatchObject({ automationOpen: [1], collapsedGroups: [7] });
  });

  it("leaves the last export's report behind, and one still running alone", () => {
    open(song("/a.nervess"));
    useExportJob.setState({ job: 1, phase: "done" });
    open(song("/b.nervess"));
    expect(useExportJob.getState().phase).toBe("idle");
    useExportJob.setState({ job: 2, phase: "running" });
    open(song("/a.nervess"));
    expect(useExportJob.getState()).toMatchObject({ job: 2, phase: "running" });
    useExportJob.setState({ job: null, phase: "idle" });
  });

  it("leaves behind the last loop and the devices' A/B slots, which are another song's by id", () => {
    open({ ...song("/a.nervess"), loop_region: [4, 8] } as unknown as Project);
    open(song("/a.nervess", 1));
    expect(useStudio.getState().lastLoop).toEqual([4, 8]);
    setAb(1, { ...getAb(1), active: "b" } as never);
    open(song("/b.nervess"));
    expect(useStudio.getState().lastLoop).toBeNull();
    expect(getAb(1)).not.toMatchObject({ active: "b" });
  });

  it("is back in an unsaved song after a reload, but not in the next unsaved one", () => {
    open(song(null, 5));
    useStudio.getState().setUi({ automationOpen: [1] });
    const reload = (p: Project) => {
      off();
      useStudio.setState({ project: null });
      useStudio.getState().setUi({ automationOpen: [1], collapsedGroups: [] });
      off = installSongView();
      open(p);
    };
    reload(song(null, 6));
    expect(ui().automationOpen).toEqual([1]);
    reload({ ...song(null, 0), tracks: [] } as Project);
    expect(ui().automationOpen).toEqual([]);
  });

  it("stays through a save under a name, and is gone in a new song", () => {
    const p = song(null, 5);
    open(p);
    useStudio.getState().setUi({ automationOpen: [1] });
    open({ ...p, file: { path: "/c.nervess", dirty: false } } as Project);
    expect(ui().automationOpen).toEqual([1]);
    open(song(null, 6, "other"));
    expect(ui().automationOpen).toEqual([]);
  });

  it("tells a new unsaved song from edits of the last one, and from undoing them all", () => {
    const p = { ...song(null, 5), can_undo: true };
    const undone = { ...p, tracks: [], revision: 6, can_undo: false, can_redo: true } as unknown as Project;
    expect(anotherSong(p, { ...p, tracks: [...p.tracks], revision: 6 })).toBe(false);
    expect(anotherSong(p, undone)).toBe(false);
    expect(anotherSong(p, { ...undone, can_redo: false })).toBe(true);
  });

  it("knows an unsaved song from the next one by when it was opened, however fast it was edited", () => {
    const at = (opened_at_ms: number, can_undo: boolean) => ({ ...song(null, 1), can_undo, file: { path: null, dirty: true, opened_at_ms } }) as unknown as Project;
    expect(anotherSong(at(1, true), at(2, true))).toBe(true);
    expect(anotherSong(at(1, true), at(1, false))).toBe(false);
  });
});
