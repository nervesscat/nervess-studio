// Pure helpers for the audio settings dialog: what to offer and what to send.

import type { AudioDeviceDetail, AudioDevices, AudioHost } from "../../api/types";

/** Buffer sizes a studio offers (frames). */
export const BUFFERS = [32, 64, 128, 256, 512, 1024, 2048, 4096];

/** The form: "" and 0 mean "the default". */
export interface AudioForm {
  host: string;
  device: string;
  sample_rate: number;
  buffer_size: number;
  remember: boolean;
}

/** The form as the studio's current choice fills it. */
export function formFrom(d: AudioDevices): AudioForm {
  return {
    host: d.host ?? "",
    device: d.device ?? "",
    sample_rate: d.sample_rate ?? 0,
    buffer_size: d.buffer_size ?? 0,
    remember: true,
  };
}

/** A host's label: "JACK (PipeWire's JACK too)", "(not running)" when it is not there. */
export function hostLabel(h: AudioHost): string {
  const name = h.id === "jack" ? "JACK / PipeWire-JACK" : h.id.toUpperCase();
  return `${name}${h.default ? " (default)" : ""}${h.available ? "" : " (not running)"}`;
}

/** The device the form names, or the host's default one. */
export function deviceFor(details: AudioDeviceDetail[], name: string): AudioDeviceDetail | undefined {
  return details.find((d) => d.name === name) ?? details.find((d) => d.default);
}

/** Sample rates to offer for a device: the ones it supports, or the usual ones if it does not say. */
export function ratesFor(d: AudioDeviceDetail | undefined): number[] {
  return d && d.sample_rates.length > 0 ? d.sample_rates : [44100, 48000, 96000];
}

/** Buffer sizes to offer for a device: the usual ones inside its range. */
export function buffersFor(d: AudioDeviceDetail | undefined): number[] {
  const r = d?.buffer_range;
  if (!r) return BUFFERS;
  const inside = BUFFERS.filter((b) => b >= r[0] && b <= r[1]);
  return inside.length > 0 ? inside : BUFFERS;
}

/** "5.3 ms" for `frames` at `rate` (the latency one buffer adds), "" when either is unknown. */
export function bufferMs(frames: number, rate: number): string {
  if (!(frames > 0) || !(rate > 0)) return "";
  return `${((frames * 1000) / rate).toFixed(1)} ms`;
}

/** The reopen request for the form (every field sent, so the choice is exactly the form). */
export function requestFor(f: AudioForm): {
  host: string;
  device: string;
  sample_rate: number;
  buffer_size: number;
  remember: boolean;
} {
  return {
    host: f.host,
    device: f.device,
    sample_rate: Math.max(0, Math.round(f.sample_rate)),
    buffer_size: Math.max(0, Math.round(f.buffer_size)),
    remember: f.remember,
  };
}
