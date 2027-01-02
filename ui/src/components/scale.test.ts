import { describe, expect, it } from "vitest";
import {
  dbToFader, faderToDb, parseDb, parsePan, parseValue, formatDb, formatPan, formatValue, fromNorm, isLogParam, meterNorm, snapStep, toNorm, typedNumber,
} from "./scale";

const cutoff = { min: 20, max: 20000, default: 1000, unit: "hz" as const };
const linear = { min: 0, max: 1, default: 0.5, unit: "normal" as const };
const choice = { min: 0, max: 3, default: 0, unit: "choice" as const, choices: ["Saw", "Square", "Tri", "Sine"] };

describe("normalisation", () => {
  it("is logarithmic for Hz and round-trips", () => {
    expect(isLogParam(cutoff)).toBe(true);
    expect(toNorm(632.46, cutoff)).toBeCloseTo(0.5, 3);
    for (const v of [20, 100, 440, 5000, 20000]) expect(fromNorm(toNorm(v, cutoff), cutoff)).toBeCloseTo(v, 6);
  });

  it("is linear otherwise and clamps", () => {
    expect(isLogParam(linear)).toBe(false);
    expect(toNorm(0.25, linear)).toBe(0.25);
    expect(toNorm(4, linear)).toBe(1);
    expect(fromNorm(-1, linear)).toBe(0);
  });

  it("uses log for ms only when it spans two decades", () => {
    expect(isLogParam({ min: 1, max: 2000, default: 10, unit: "ms" })).toBe(true);
    expect(isLogParam({ min: 0, max: 2000, default: 10, unit: "ms" })).toBe(false);
    expect(isLogParam({ min: 10, max: 50, default: 10, unit: "ms" })).toBe(false);
  });

  it("snaps choices to integers", () => {
    expect(fromNorm(0.4, choice)).toBe(1);
    expect(fromNorm(0.9, choice)).toBe(3);
  });
});

describe("formatting", () => {
  it("formats each unit", () => {
    expect(formatValue(440, "hz")).toBe("440 Hz");
    expect(formatValue(2400, "hz")).toBe("2.4 kHz");
    expect(formatValue(-6, "db")).toBe("-6.0 dB");
    expect(formatValue(0.5, "normal")).toBe("50%");
    expect(formatValue(7, "semitones")).toBe("+7 st");
    expect(formatValue(4, "ratio")).toBe("4.0:1");
    expect(formatValue(250, "ms")).toBe("250 ms");
    expect(formatValue(1, "choice", choice.choices)).toBe("Square");
    expect(formatValue(1, "toggle")).toBe("On");
    expect(formatDb(-144)).toBe("-inf dB");
    expect(formatDb(0)).toBe("0.0 dB");
    expect(formatPan(0)).toBe("C");
    expect(formatPan(-0.32)).toBe("L 32");
    expect(formatPan(1)).toBe("R 100");
  });
});

describe("fader curve", () => {
  it("puts unity at 75% and is monotonic", () => {
    expect(dbToFader(0)).toBeCloseTo(0.75);
    expect(dbToFader(6)).toBe(1);
    expect(dbToFader(-Infinity)).toBe(0);
    let prev = -1;
    for (let db = -90; db <= 6; db += 0.5) {
      const p = dbToFader(db);
      expect(p).toBeGreaterThanOrEqual(prev);
      prev = p;
    }
  });

  it("round-trips", () => {
    for (const db of [-60, -24, -12.5, -3, 0, 4.5]) expect(faderToDb(dbToFader(db))).toBeCloseTo(db, 6);
    expect(faderToDb(0)).toBe(-Infinity);
  });
});

describe("helpers", () => {
  it("maps the meter scale", () => {
    expect(meterNorm(-60)).toBe(0);
    expect(meterNorm(6)).toBe(1);
    expect(meterNorm(-Infinity)).toBe(0);
  });

  it("snaps to a step without float dust", () => {
    expect(snapStep(0.30000000000000004, 0.1)).toBe(0.3);
    expect(snapStep(121.4, 0.5)).toBe(121.5);
    expect(snapStep(7, 2, 1)).toBe(7);
  });
});

describe("typed dB", () => {
  it("reads numbers, units and -inf", () => {
    expect(parseDb("-6")).toBe(-6);
    expect(parseDb(" +3 dB")).toBe(3);
    expect(parseDb("-inf")).toBe(-144);
    expect(parseDb("loud")).toBeNull();
  });
});

describe("typed values", () => {
  it("reads a bare number in the unit its readout shows", () => {
    const decay = { min: 0, max: 5, default: 0.3, unit: "seconds" as const };
    expect(parseValue("250", decay, 0.3)).toBe(0.25);
    expect(parseValue("2", decay, 1.2)).toBe(2);
    expect(parseValue("250", decay, 1.2)).toBe(0.25);
    expect(parseValue("2 s", decay, 0.3)).toBe(2);
    expect(parseValue("2", cutoff, 1500)).toBe(2000);
    expect(parseValue("800", cutoff, 1500)).toBe(800);
    expect(parseValue("800", cutoff, 440)).toBe(800);
    expect(parseValue("2", { min: 1, max: 4000, default: 375, unit: "ms" }, 1500)).toBe(2000);
  });
  it("reads values in each unit and clamps them", () => {
    expect(parseValue("2.4k", cutoff)).toBe(2400);
    expect(parseValue("440 Hz", cutoff)).toBe(440);
    expect(parseValue("5", cutoff)).toBe(20);
    expect(parseValue("50%", linear)).toBe(0.5);
    expect(parseValue("0.25", linear)).toBe(0.25);
    expect(parseValue("tri", choice)).toBe(2);
    expect(parseValue("1", choice)).toBe(1);
    expect(parseValue("1.5 s", { min: 1, max: 5000, default: 10, unit: "ms" })).toBe(1500);
    expect(parseValue("-6", { min: -60, max: 6, default: 0, unit: "db" })).toBe(-6);
    expect(parseValue("loud", linear)).toBeNull();
    expect(parseValue("1", linear)).toBe(0.01);
    expect(parsePan("L 32")).toBe(-0.32);
    expect(parsePan("r100")).toBe(1);
    expect(parsePan("C")).toBe(0);
  });

  it("keeps a typed number as written, whole only where the steps are", () => {
    expect(snapStep(0.36, 0.125)).toBe(0.375);
    expect(typedNumber(0.5, 0.125, 1 / 64)).toBe(0.5);
    expect(typedNumber(0.3, 0.125, 1 / 64)).toBe(0.3);
    expect(typedNumber(93.75, 0.1, 20, 999)).toBe(93.75);
    expect(typedNumber(0, 0.125, 1 / 64)).toBe(1 / 64);
    expect(typedNumber(61.6, 1, 0, 127)).toBe(62);
  });
});
