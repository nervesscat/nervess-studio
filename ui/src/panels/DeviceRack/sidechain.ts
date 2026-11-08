import type { Command, Device, Id, Project } from "../../api/types";
import { ownerOf } from "./helpers";

export interface KeyChoice {
  /** The track keying the effect; null: its own input. */
  id: Id | null;
  name: string;
}

/** What can key an effect: its own input, or any other track (a group or return too). */
export function keyChoices(project: Project, device: Id): KeyChoice[] {
  const owner = ownerOf(project, device);
  return [{ id: null, name: "Own input" }, ...project.tracks.filter((t) => t.id !== owner).map((t) => ({ id: t.id, name: t.name }))];
}

export function keyCommand(device: Device, source: Id | null): Command | null {
  if ((device.sidechain ?? null) === source) return null;
  return { type: "set_sidechain", device: device.id, source };
}
