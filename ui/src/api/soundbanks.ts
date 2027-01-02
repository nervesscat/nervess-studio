// The soundbank library's endpoints (`/api/soundbanks/*`, studio-server `routes/soundbanks.rs`).

import { request as fetch } from "../lib/errors";
import { json } from "./client";
import type { DiscoverySource, Id, SoundbankCredits, SoundbankFormat, SoundbankList, SoundbankStatus } from "./types";

const post = (tool: string, body: unknown = {}) =>
  fetch(`/api/soundbanks/${tool}`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body) });

export interface AddSoundbank {
  /** An .sf2, .sfz or folder on the server's disk (linked in place). */
  path?: string;
  /** An https link to the bank (nothing downloads until `download`). */
  url?: string;
  name?: string;
  family?: string;
  format?: SoundbankFormat;
  file?: string;
  licence_id?: string;
  licence_name?: string;
  licence_url?: string;
  attribution?: string;
}

export const soundbanksApi = {
  list: () => fetch("/api/soundbanks").then((r) => json<SoundbankList>(r)),
  status: () => fetch("/api/soundbanks/status").then((r) => json<SoundbankStatus>(r)),
  add: (body: AddSoundbank) => post("add_soundbank", body).then((r) => json<{ soundbank: { id: string } }>(r)),
  /** Starts the download and answers at once; follow it with `status`. */
  download: (id: string) => post("download_soundbank", { id }).then((r) => json<unknown>(r)),
  remove: (id: string) => post("remove_soundbank", { id }).then((r) => json<unknown>(r)),
  programs: (id: string) => post("soundbank_programs", { id }).then((r) => json<{ programs: string[] }>(r)),
  /** Plays the bank on a track (one undoable step). */
  assign: (track: Id, id: string, preset?: string) =>
    post("assign_soundbank", { track, id, ...(preset ? { preset } : {}) }).then((r) => json<unknown>(r)),
  /** The sources discovery reads and what their latest runs found. */
  sources: () => fetch("/api/soundbanks/sources").then((r) => json<{ sources: DiscoverySource[] }>(r)),
  /** Looks for free soundbanks on the known sources (all, or one) and adds them as candidates; answers at once, follow it with `status`. Nothing is downloaded. */
  discover: (source?: string, force = false) => post("discover_soundbanks", { ...(source ? { source } : {}), ...(force ? { force } : {}) }).then((r) => json<unknown>(r)),
  credits: () => post("soundbank_credits").then((r) => json<SoundbankCredits>(r)),
};
