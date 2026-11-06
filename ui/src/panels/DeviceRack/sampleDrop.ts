// Samples dropped from the browser onto a sample-based instrument: the sampler takes it as its
// sample, the drum sampler on a pad (the one dropped on, or the one its name suggests).

import { api } from "../../api/client";
import type { Device } from "../../api/types";
import { useStudio } from "../../store";
import { isSampleDrag, readSamplePayload } from "../Browser/samples";

/** The devices that take a dropped sample. */
export const takesSamples = (kind: string) => kind === "synth.sampler" || kind === "synth.drumsampler";

/** Whether a drag over `device` is a sample it can take. */
export const acceptsSampleDrag = (device: Pick<Device, "kind">, dt: DataTransfer) => takesSamples(device.kind) && isSampleDrag(dt);

/**
 * The drum sampler pad (1..16) a sample's name suggests, as kit folders are laid out: kick 1,
 * rim 2, snare 3, clap 4, low tom 6, closed hat 7, pedal hat 9, mid tom 10, open hat 11, high
 * tom 13, crash 14, ride 16; a leading number 1..16 names the pad; else the first pad without
 * a sample of its own (`taken`), else 1.
 */
export function padForName(name: string, taken: ReadonlySet<number> = new Set()): number {
  const lower = name.toLowerCase();
  const tokens = lower.split(/[^a-z0-9]+/).filter(Boolean);
  const has = (...w: string[]) => w.some((x) => lower.includes(x));
  const tok = (...w: string[]) => tokens.some((t) => w.includes(t));
  const num = /^(\d+)/.exec(lower);
  if (num && Number(num[1]) >= 1 && Number(num[1]) <= 16 && !/^\d+\s*bpm/.test(lower)) return Number(num[1]);
  let wanted: number[] = [];
  if ((has("open") && has("hat", "hh")) || tok("oh", "ohh")) wanted = [11];
  else if (has("pedal") || tok("phh")) wanted = [9];
  else if (has("hat", "hihat") || tok("hh", "ch", "chh")) wanted = [7, 9];
  else if (has("kick", "kik") || tok("bd")) wanted = [1];
  else if (has("rim", "stick") || tok("rs")) wanted = [2];
  else if (has("snare", "snr") || tok("sd")) wanted = [3, 5];
  else if (has("clap") || tok("cp")) wanted = [4];
  else if (has("tom")) wanted = has("low", "floor") ? [6, 8] : has("mid") ? [10, 12] : has("high", "hi") ? [13, 15] : [6, 10, 13];
  else if (has("crash", "cym")) wanted = [14];
  else if (has("ride")) wanted = [16];
  const free = wanted.find((p) => !taken.has(p)) ?? wanted[0];
  if (free) return free;
  for (const p of [5, 8, 12, 15, 1, 2, 3, 4, 6, 7, 9, 10, 11, 13, 14, 16]) if (!taken.has(p)) return p;
  return 1;
}

/** Pads of a drum sampler that hold a sample of their own (`pad.<n>` data). */
export function takenPads(device: Pick<Device, "data">): Set<number> {
  const out = new Set<number>();
  for (const [k, v] of Object.entries(device.data ?? {})) {
    const m = /^pad\.(\d+)$/.exec(k);
    if (m && v) out.add(Number(m[1]));
  }
  return out;
}

/** The data key a sample dropped on `device` goes to (`pad` given for a drop on a pad). */
export function sampleKey(device: Pick<Device, "kind" | "data">, name: string, pad?: number): string | null {
  if (device.kind === "synth.sampler") return "sample";
  if (device.kind === "synth.drumsampler") return `pad.${pad ?? padForName(name, takenPads(device))}`;
  return null;
}

/**
 * Loads the sample being dropped: copied into the studio's samples folder first (so the
 * project keeps working if the original moves), then one undoable data change.
 */
export async function dropSample(device: Device, dt: DataTransfer, pad?: number): Promise<boolean> {
  const s = readSamplePayload(dt);
  if (!s || /\.midi?$/i.test(s.path)) return false;
  const key = sampleKey(device, s.name, pad);
  if (!key) return false;
  const st = useStudio.getState();
  try {
    const stored = await api.placeSample(s.path);
    await st.run({ type: "set_device_data", device: device.id, key, value: stored.path });
    st.note("sample_load", { device: device.id, kind: device.kind, key, sample: s.name });
    return true;
  } catch (e) {
    st.setError(`${s.name}: ${e instanceof Error ? e.message : e}`);
    return false;
  }
}
