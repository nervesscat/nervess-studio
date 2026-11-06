import { describe, expect, it } from "vitest";
import type { MidiDecoded, MonitoredMidi } from "../../api/types";
import {
  ALL_CATEGORIES,
  categoryOf,
  channelOf,
  cleared,
  describeData,
  EMPTY_VIEW,
  filterMessages,
  hexOf,
  kindLabel,
  mergePage,
  timeOf,
} from "./monitor";

let seq = 0;
const msg = (d: MidiDecoded, bytes: number[], port = "Keys", length = bytes.length): MonitoredMidi => ({
  seq: ++seq,
  at_ms: seq * 1.5,
  port,
  bytes,
  length,
  ...d,
});

const noteOn = msg({ kind: "note_on", channel: 1, note: 60, velocity: 100 }, [0x90, 60, 100]);
const silent = msg({ kind: "note_on", channel: 2, note: 61, velocity: 0 }, [0x91, 61, 0]);
const cc = msg({ kind: "control_change", channel: 16, cc: 74, value: 127 }, [0xbf, 74, 127], "Knobs");
const bend = msg({ kind: "pitch_bend", channel: 1, value: 8191 }, [0xe0, 0x7f, 0x7f]);
const at = msg({ kind: "channel_pressure", channel: 1, value: 40 }, [0xd0, 40], "Knobs");
const prog = msg({ kind: "program_change", channel: 3, program: 0 }, [0xc2, 0]);
const clock = msg({ kind: "clock" }, [0xf8]);
const sysex = msg({ kind: "sysex" }, [0xf0, 0x7e, 0x7f, 0x06], "Keys", 40);
const all = [noteOn, silent, cc, bend, at, prog, clock, sysex];

describe("MIDI monitor decode", () => {
  it("names the data of every kind", () => {
    expect(describeData(noteOn)).toBe("C4 (60) vel 100");
    expect(describeData(silent)).toBe("C#4 (61) vel 0 = off");
    expect(describeData(cc)).toBe("CC 74 = 127");
    expect(describeData(bend)).toBe("+8191");
    expect(describeData(prog)).toBe("1 (0)");
    expect(describeData(sysex)).toBe("40 bytes");
    expect(describeData(clock)).toBe("");
    expect(kindLabel(at.kind)).toBe("Chan AT");
    expect(channelOf(cc)).toBe("16");
    expect(channelOf(clock)).toBe("");
    expect(timeOf(msg({ kind: "stop" }, [0xfc]))).toMatch(/^\d+\.\d{3}$/);
  });

  it("shows bytes as hex, marking SysEx it kept only the start of", () => {
    expect(hexOf(noteOn)).toBe("90 3C 64");
    expect(hexOf(clock)).toBe("F8");
    expect(hexOf(sysex)).toBe("F0 7E 7F 06 … (40 bytes)");
  });
});

describe("MIDI monitor filters", () => {
  it("groups kinds and filters by kind and port", () => {
    expect(all.map((m) => categoryOf(m.kind))).toEqual(["notes", "notes", "cc", "bend", "pressure", "program", "other", "other"]);
    expect(filterMessages(all, { categories: ALL_CATEGORIES, port: null })).toEqual(all);
    expect(filterMessages(all, { categories: new Set(["notes", "pressure"]), port: null })).toEqual([noteOn, silent, at]);
    expect(filterMessages(all, { categories: ALL_CATEGORIES, port: "Knobs" })).toEqual([cc, at]);
    expect(filterMessages(all, { categories: new Set(["other"]), port: "Knobs" })).toEqual([]);
  });
});

describe("MIDI monitor polling", () => {
  it("appends new pages, skips repeats, keeps the newest and starts over after a restart", () => {
    let v = mergePage(EMPTY_VIEW, { messages: [noteOn, silent], next: silent.seq, dropped: 0 });
    expect(v.messages).toEqual([noteOn, silent]);
    v = mergePage(v, { messages: [silent, cc], next: cc.seq, dropped: 0 });
    expect(v.messages).toEqual([noteOn, silent, cc]);
    expect(v.since).toBe(cc.seq);
    const same = mergePage(v, { messages: [], next: cc.seq, dropped: 0 });
    expect(same).toBe(v);
    v = mergePage(v, { messages: [bend, at, prog], next: prog.seq, dropped: 3 }, 4);
    expect(v.messages).toEqual([silent, cc, bend, at, prog].slice(-4));
    expect(v.dropped).toBe(3);
    const c = cleared(v);
    expect(c).toEqual({ messages: [], since: prog.seq, dropped: 0 });
    const restarted = mergePage(c, { messages: [{ ...clock, seq: 1 }], next: 1, dropped: 0 });
    expect(restarted.since).toBe(1);
    expect(restarted.messages).toHaveLength(1);
  });
});
