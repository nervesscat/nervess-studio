import type { Device, Project } from "../api/types";

/**
 * The project with a display name on every device that was left unnamed. Without one the studio
 * stores the kind, so what an agent or a tool adds would read "synth.poly" in the rack, the log,
 * the sidechain list and wherever else a device is named. The same object when nothing is missing.
 */
export function nameDevices(project: Project, infos: readonly { kind: string; name: string }[]): Project {
  const names = new Map(infos.map((d) => [d.kind, d.name]));
  const named = <T extends Device | null | undefined>(d: T): T => {
    const name = d && (!d.name || d.name === d.kind) ? names.get(d.kind) : undefined;
    return d && name && name !== d.name ? { ...d, name } : d;
  };
  const chain = (effects: Device[]): Device[] => {
    const out = effects.map(named);
    return out.some((d, i) => d !== effects[i]) ? out : effects;
  };
  const tracks = project.tracks.map((t) => {
    const instrument = named(t.instrument);
    const effects = chain(t.bus.effects);
    return instrument === t.instrument && effects === t.bus.effects ? t : { ...t, instrument, bus: { ...t.bus, effects } };
  });
  const effects = chain(project.master.effects);
  const same = effects === project.master.effects && tracks.every((t, i) => t === project.tracks[i]);
  return same ? project : { ...project, tracks, master: { ...project.master, effects } };
}
