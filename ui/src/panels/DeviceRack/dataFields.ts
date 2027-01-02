import type { Device } from "../../api/types";
import type { FaceKind } from "./faces/detect";
import { MIDI_OUT_KINDS } from "./MidiOutPort";

export interface DataField {
  key: string;
  label: string;
  value: string;
}

/** What the card's own controls already show and edit: pads and patterns on their face, a port in its list. */
const ON_FACE: Partial<Record<FaceKind, RegExp>> = { pads: /^(kit|pad\..+|pattern\..+)$/, zones: /^(zone|region)\./ };

/** A plugin's own memory, kept as code: nothing a person can read, and a typing slip would lose its sound. */
const PLUGIN_STATE = /^plugin_(controller_)?state$/;

const LABELS: Record<string, string> = {
  sample: "Sample",
  slices: "Slice points",
  folder: "Folder",
  sfz: "SFZ file",
  sf2: "SoundFont",
  sf2_preset: "Sound",
  kit: "Kit",
  chain: "Pattern chain",
  chord: "Chord notes",
  partials: "Partials",
  stream_over: "Stream from disk over",
};

function label(key: string): string {
  const [kind, which] = key.split(/\.(.*)/s);
  const word = LABELS[kind] ?? kind.charAt(0).toUpperCase() + kind.slice(1).replace(/_/g, " ");
  return which ? `${word} ${which}` : word;
}

/** The texts a device keeps besides its knobs that nothing else on its card shows. */
export function dataFields(device: Pick<Device, "kind" | "data">, face: FaceKind | null): DataField[] {
  const data = device.data ?? {};
  const entries = Object.entries(data);
  // A SoundFont with no stored preset still shows its dropdown: the first preset is the default.
  if (device.kind === "synth.multisampler" && data.sf2 && !("sf2_preset" in data)) entries.push(["sf2_preset", ""]);
  return entries.filter(([key]) => !PLUGIN_STATE.test(key) && !(key === "port" && MIDI_OUT_KINDS.includes(device.kind)) && !(face && ON_FACE[face]?.test(key))).map(([key, value]) => ({ key, label: label(key), value }));
}
