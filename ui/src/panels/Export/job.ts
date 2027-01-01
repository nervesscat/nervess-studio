// The export job the dialog follows: started by POST, then moved along by `{type:"export"}`
// socket messages. It outlives the dialog, so closing and reopening it finds the job again.

import { plainError } from "../../lib/errors";
import { create } from "zustand";
import { api } from "../../api/client";
import type { ExportJob, ExportMessage, ExportProgress, ExportRequest, Exported } from "../../api/types";

export type JobPhase = "idle" | "starting" | "running" | "done" | "failed" | "cancelled";

export interface JobView {
  job: number | null;
  phase: JobPhase;
  progress: ExportProgress | null;
  files: Exported[];
  error: string | null;
}

interface JobStore extends JobView {
  /** Messages for jobs not (yet) known: the socket can beat the POST's reply. */
  early: Map<number, ExportMessage>;
  start: (req: ExportRequest) => Promise<void>;
  cancel: () => Promise<void>;
  /** A socket message. */
  receive: (msg: ExportMessage) => void;
  /** Picks up a running job (or the last one) the server knows of, when nothing is followed. */
  resume: () => Promise<void>;
  /** Back to the form. */
  reset: () => void;
}

const IDLE: JobView = { job: null, phase: "idle", progress: null, files: [], error: null };

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));

/** A job's view after a message about it. */
export function applyMessage(view: JobView, msg: ExportMessage): JobView {
  switch (msg.state) {
    case "running":
      return { ...view, job: msg.job, phase: "running", progress: msg.progress, error: null };
    case "done":
      return { ...view, job: msg.job, phase: "done", files: msg.files ?? [], error: null };
    case "failed":
      return { ...view, job: msg.job, phase: "failed", error: msg.error ? plainError(msg.error) : "The export failed." };
    case "cancelled":
      return { ...view, job: msg.job, phase: "cancelled" };
  }
}

/** A `GET /api/export/jobs` entry as a view. */
export function viewOfJob(j: ExportJob): JobView {
  return {
    job: j.job,
    phase: j.state,
    progress: j.progress ?? null,
    files: j.files ?? [],
    error: j.state === "failed" ? (j.error ? plainError(j.error) : "The export failed.") : null,
  };
}

const view = (s: JobStore): JobView => ({ job: s.job, phase: s.phase, progress: s.progress, files: s.files, error: s.error });

export const useExportJob = create<JobStore>((set, get) => ({
  ...IDLE,
  early: new Map(),

  start: async (req) => {
    if (get().phase === "starting" || get().phase === "running") return;
    set({ ...IDLE, phase: "starting" });
    try {
      const { job } = await api.export.start(req);
      const early = get().early.get(job);
      get().early.clear();
      if (get().phase !== "starting") return; // reset meanwhile
      set(early ? applyMessage({ ...view(get()), job }, early) : { job, phase: "running" });
    } catch (e) {
      set({ phase: "failed", error: message(e) });
    }
  },

  cancel: async () => {
    const { job, phase } = get();
    if (job === null || phase !== "running") return;
    try {
      await api.export.cancel(job);
    } catch (e) {
      set({ error: message(e) });
    }
  },

  receive: (msg) => {
    const s = get();
    if (s.job === msg.job) return set(applyMessage(view(s), msg));
    if (s.phase === "starting") {
      // Keep the newest message for a job whose id has not arrived yet (only a few at once).
      if (s.early.size > 16) s.early.clear();
      s.early.set(msg.job, msg);
    }
  },

  resume: async () => {
    if (get().phase !== "idle") return;
    try {
      const jobs = await api.export.jobs();
      if (get().phase !== "idle" || !jobs.length) return;
      const running = jobs.filter((j) => j.state === "running");
      const pick = running.length ? running[running.length - 1] : null;
      if (pick) set(viewOfJob(pick));
    } catch {
      // An older studio without the jobs list: start from the form.
    }
  },

  reset: () => {
    if (get().phase === "running" || get().phase === "starting") return;
    set({ ...IDLE });
  },
}));

/** For the socket: every `{type:"export"}` message. */
export const receiveExportMessage = (msg: ExportMessage) => useExportJob.getState().receive(msg);
