// The binary peaks reply (GET /api/samples/peaks?format=bin; studio-files `Peaks::to_bytes`):
// a 32-byte little-endian header, then the minima and maxima as i16 (value × 32767). A long
// stem's fine level is a few hundred kB instead of megabytes of JSON, and reading it is two
// typed-array copies instead of a parse into a million JS numbers.

import type { SamplePeaks } from "./types";

const MAGIC = "NPK1";
const HEADER = 32;

/** Decodes the bytes; throws on anything that is not that format. */
export function decodePeaks(buf: ArrayBuffer, path: string): SamplePeaks {
  const v = new DataView(buf);
  if (buf.byteLength < HEADER || String.fromCharCode(v.getUint8(0), v.getUint8(1), v.getUint8(2), v.getUint8(3)) !== MAGIC) {
    throw new Error("not a peaks reply");
  }
  const sample_rate = v.getUint32(4, true);
  const channels = v.getUint32(8, true);
  const frames_per_bucket = v.getUint32(12, true);
  const n = v.getUint32(16, true);
  const frames = v.getFloat64(24, true);
  if (buf.byteLength < HEADER + n * 4) throw new Error("peaks reply cut short");
  const read = (offset: number) => {
    const out = new Float32Array(n);
    for (let i = 0; i < n; i++) out[i] = v.getInt16(offset + i * 2, true) / 32767;
    return out;
  };
  return {
    path,
    seconds: sample_rate ? frames / sample_rate : 0,
    sample_rate,
    channels,
    frames,
    frames_per_bucket,
    min: read(HEADER),
    max: read(HEADER + n * 2),
  };
}
