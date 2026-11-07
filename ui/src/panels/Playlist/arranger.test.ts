import { describe, expect, it } from "vitest";
import type { Marker } from "../../api/types";
import { deleteCommand, duplicateCommand, insertCommands, moveCommand, nearestSlot, reordered, sections, slots } from "./arranger";

const m = (id: number, beat: number, name: string): Marker => ({ id, beat, name, color: "" });
const song = [m(1, 0, "Intro"), m(3, 16, "Chorus"), m(2, 8, "Verse")];

describe("arranger", () => {
  it("lays sections out from each marker to the next, the last to the song's end", () => {
    const s = sections(song, 24, 4);
    expect(s.map((x) => [x.marker.name, x.start, x.end, x.editable])).toEqual([
      ["Intro", 0, 8, true],
      ["Verse", 8, 16, true],
      ["Chorus", 16, 24, true],
    ]);
    // A last section with nothing after it shows a bar long but cannot be edited.
    const empty = sections(song, 16, 4)[2];
    expect([empty.start, empty.end, empty.editable]).toEqual([16, 20, false]);
    expect(duplicateCommand(empty)).toBeNull();
    expect(deleteCommand(empty)).toBeNull();
  });

  it("moves a section to a slot with move_time, and not onto its own place", () => {
    const s = sections(song, 24, 4);
    expect(slots(s)).toEqual([0, 8, 16, 24]);
    expect(nearestSlot(s, 21)).toBe(3);
    expect(nearestSlot(s, 3)).toBe(0);
    // Swap verse and chorus: the chorus goes where the verse starts.
    expect(moveCommand(s, 2, 1)).toEqual({ type: "move_time", start: 16, end: 24, to: 8 });
    // The intro to the end.
    expect(moveCommand(s, 0, 3)).toEqual({ type: "move_time", start: 0, end: 8, to: 24 });
    expect(moveCommand(s, 1, 1)).toBeNull();
    expect(moveCommand(s, 1, 2)).toBeNull();
    expect(reordered(["a", "b", "c"], 2, 1)).toEqual(["a", "c", "b"]);
    expect(reordered(["a", "b", "c"], 0, 3)).toEqual(["b", "c", "a"]);
  });

  it("duplicates and deletes a section with the time edits", () => {
    const verse = sections(song, 24, 4)[1];
    expect(duplicateCommand(verse)).toEqual({ type: "duplicate_time", start: 8, end: 16 });
    expect(deleteCommand(verse)).toEqual({ type: "remove_time", start: 8, end: 16 });
  });

  it("inserts an empty section as long as the one clicked, before or after it", () => {
    const verse = sections(song, 24, 4)[1];
    expect(insertCommands(verse, "before", "Break")).toEqual([
      { type: "insert_time", at: 8, length: 8 },
      { type: "add_marker", beat: 8, name: "Break", color: null },
    ]);
    expect(insertCommands(verse, "after", "Break")[0]).toEqual({ type: "insert_time", at: 16, length: 8 });
  });
});
