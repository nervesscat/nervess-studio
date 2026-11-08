import { describe, expect, it } from "vitest";
import type { MeterFrame } from "../../api/types";
import { meterTicks } from "./helpers";
import {
  kReference,
  loadMeterMode,
  METER_MODE_KEY,
  METER_MODES,
  meterRange,
  meterShows,
  modeNorm,
  modeTicks,
  modeY,
  modeZones,
  rmsFrom,
  saveMeterMode,
  scaleTitle,
  smoothRms,
  zoneOf,
} from "./meterModes";

describe("meter modes", () => {
  it("peak scales keep the mixer's -60..+6 dB layout", () => {
    expect(meterRange("peak")).toEqual({ min: -60, max: 6 });
    expect(meterRange("peak-rms")).toEqual({ min: -60, max: 6 });
    const old = meterTicks(104);
    expect(modeTicks("peak", 104).map((t) => [t.value, t.y])).toEqual(old.map((t) => [t.db, t.y]));
  });

  it("K-scales are re-zeroed: their 0 sits at -20/-14/-12 dBFS and they top out at full scale", () => {
    expect([kReference("k20"), kReference("k14"), kReference("k12"), kReference("rms")]).toEqual([-20, -14, -12, null]);
    for (const [mode, ref] of [["k20", -20], ["k14", -14], ["k12", -12]] as const) {
      const ticks = modeTicks(mode, 200);
      const zero = ticks.find((t) => t.zero)!;
      expect(zero.dbfs).toBe(ref);
      expect(zero.label).toBe("0");
      expect(ticks[0].dbfs).toBe(0);
      expect(ticks[0].label).toBe(`+${-ref}`);
      expect(modeNorm(mode, 0)).toBe(1);
      expect(modeNorm(mode, ref - 40)).toBe(0);
      // Top-down and inside the meter.
      for (let i = 1; i < ticks.length; i++) expect(ticks[i].y).toBeGreaterThan(ticks[i - 1].y);
      expect(ticks.at(-1)!.y).toBe(200);
    }
    // K-12's zero sits higher than K-20's: less headroom above it.
    expect(modeY("k12", -12, 200)).toBeLessThan(modeY("k20", -20, 200));
  });

  it("maps levels into range, silence at the bottom", () => {
    expect(modeNorm("peak", -Infinity)).toBe(0);
    expect(modeNorm("peak", 20)).toBe(1);
    expect(modeY("peak", 6, 104)).toBe(4);
    expect(modeY("peak", -60, 104)).toBe(104);
  });

  it("colours K-scales green below 0, amber 0..+4, red above", () => {
    expect(zoneOf("k14", -14.5)).toBe("ok");
    expect(zoneOf("k14", -14)).toBe("warn");
    expect(zoneOf("k14", -10.5)).toBe("warn");
    expect(zoneOf("k14", -9.9)).toBe("hot");
    expect(zoneOf("k20", -17)).toBe("warn");
    expect(zoneOf("peak", -13)).toBe("ok");
    expect(zoneOf("peak", -6)).toBe("warn");
    expect(zoneOf("peak", -1)).toBe("hot");
    // Zones tile the whole range.
    for (const { value } of METER_MODES) {
      const z = modeZones(value);
      const r = meterRange(value);
      expect(z[0].lo).toBe(r.min);
      expect(z.at(-1)!.hi).toBe(r.max);
      for (let i = 1; i < z.length; i++) expect(z[i].lo).toBe(z[i - 1].hi);
    }
  });

  it("says what each mode draws and titles its scale", () => {
    expect(meterShows("peak")).toEqual({ bar: "peak", peakLine: false });
    expect(meterShows("rms")).toEqual({ bar: "rms", peakLine: false });
    expect(meterShows("peak-rms")).toEqual({ bar: "rms", peakLine: true });
    expect(meterShows("k14").bar).toBe("rms");
    expect(scaleTitle("k14")).toBe("K-14 scale: 0 = -14 dBFS");
    expect(scaleTitle("peak")).toBe("dBFS");
  });

  it("integrates RMS with a time constant and never overshoots", () => {
    expect(smoothRms(0, 1, 0)).toBe(0);
    const tau = smoothRms(0, 1, 0.3, 0.3);
    expect(tau).toBeCloseTo(1 - Math.exp(-1), 6);
    let v = 0;
    for (let i = 0; i < 120; i++) v = smoothRms(v, 0.5, 1 / 60);
    expect(v).toBeGreaterThan(0.49);
    expect(v).toBeLessThanOrEqual(0.5);
    expect(smoothRms(0.5, 0, 1 / 60)).toBeLessThan(0.5);
  });

  it("reads track and master RMS from a fresh frame only", () => {
    const f: MeterFrame = { tracks: { "3": [0.5, 0.5] }, track_rms: { "3": [0.2, 0.1] }, master: [0.5, 0.5], master_rms: [0.3, 0.3] };
    expect(rmsFrom(f, 1000, 1100, 3)).toEqual([0.2, 0.1]);
    expect(rmsFrom(f, 1000, 1100, "master")).toEqual([0.3, 0.3]);
    expect(rmsFrom(f, 1000, 1100, 9)).toBeNull();
    expect(rmsFrom(f, 1000, 2000, 3)).toBeNull();
    expect(rmsFrom({ tracks: {}, master: [0, 0] }, 1000, 1100, 3)).toBeNull();
  });

  it("remembers the choice, ignoring junk and blocked storage", () => {
    const m = new Map<string, string>();
    const s = { getItem: (k: string) => m.get(k) ?? null, setItem: (k: string, v: string) => void m.set(k, v) };
    expect(loadMeterMode(s)).toBe("peak");
    saveMeterMode("k14", s);
    expect(m.get(METER_MODE_KEY)).toBe("k14");
    expect(loadMeterMode(s)).toBe("k14");
    m.set(METER_MODE_KEY, "vu");
    expect(loadMeterMode(s)).toBe("peak");
    const blocked = {
      getItem: () => {
        throw new Error("blocked");
      },
      setItem: () => {
        throw new Error("blocked");
      },
    };
    expect(loadMeterMode(blocked)).toBe("peak");
    expect(() => saveMeterMode("rms", blocked)).not.toThrow();
  });
});
