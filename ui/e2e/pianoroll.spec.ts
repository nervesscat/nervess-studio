import type { Note } from "../src/api/types";
import { addTrackFromUi, expect, expectProject, gridAt, lanesAt, shot, test } from "./fixtures";

const midiNotes = (c: { content: { type: string; notes?: Note[] } }) => (c.content.type === "midi" ? (c.content.notes ?? []) : []);

test("draws notes in the piano roll and removes one", async ({ studio: page, request }, testInfo) => {
  const track = await addTrackFromUi(page, request);

  // Double-click an empty lane: a one-bar MIDI clip, opened in the piano roll.
  const { lanes, position } = await lanesAt(page, 0, 0);
  await lanes.dblclick({ position });
  let p = await expectProject(request, (p) => p.clips.length === 1, "a clip is added");
  const clip = p.clips[0];
  expect(clip).toMatchObject({ track: track.id, start: 0, length: 4, content: { type: "midi", notes: [] } });
  await expect(page.getByTestId("pianoroll-grid")).toBeVisible();

  // The draw tool: a click is a note on the grid at the snapped start.
  const chord: [number, number][] = [
    [60, 0],
    [64, 1],
    [67, 2],
  ];
  for (const [i, [pitch, beat]] of chord.entries()) {
    const { grid, position } = await gridAt(page, pitch, beat);
    await grid.click({ position });
    await expectProject(request, (p) => midiNotes(p.clips[0]).length === i + 1, `note ${i + 1} is drawn`);
  }
  p = await expectProject(request, () => true);
  const drawn = midiNotes(p.clips[0])
    .map((n) => [n.pitch, n.start] as [number, number])
    .sort((a, b) => a[1] - b[1]);
  expect(drawn).toEqual(chord);
  for (const n of midiNotes(p.clips[0])) expect(n.length).toBeGreaterThan(0);
  await shot(page, testInfo, "three-notes");

  // Right-click deletes a note.
  const { grid, position: e4 } = await gridAt(page, 64, 1);
  await grid.click({ position: e4, button: "right" });
  p = await expectProject(request, (p) => midiNotes(p.clips[0]).length === 2, "the E is removed");
  expect(midiNotes(p.clips[0]).map((n) => n.pitch).sort()).toEqual([60, 67]);
  await shot(page, testInfo, "two-notes");
});
