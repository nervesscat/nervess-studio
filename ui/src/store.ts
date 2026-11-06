import { create } from "zustand";
import { api } from "./api/client";
import type { Command, DeviceInfo, Id, Project } from "./api/types";

interface StudioState {
  project: Project | null;
  devices: DeviceInfo[];
  /** Selection, shared by the panels. */
  selectedTrack: Id | null;
  selectedClip: Id | null;
  selectedDevice: Id | null;
  error: string | null;
  setProject: (p: Project) => void;
  setDevices: (d: DeviceInfo[]) => void;
  select: (s: Partial<Pick<StudioState, "selectedTrack" | "selectedClip" | "selectedDevice">>) => void;
  /** Sends commands to the studio; the new project arrives over the socket. */
  run: (...commands: Command[]) => Promise<number[][]>;
}

export const useStudio = create<StudioState>((set) => ({
  project: null,
  devices: [],
  selectedTrack: null,
  selectedClip: null,
  selectedDevice: null,
  error: null,
  setProject: (project) => set({ project }),
  setDevices: (devices) => set({ devices }),
  select: (s) => set(s),
  run: async (...commands) => {
    try {
      const r = await api.execute(commands);
      set({ error: null });
      return r.outcomes.map((o) => o.created);
    } catch (e) {
      set({ error: String(e) });
      return [];
    }
  },
}));
