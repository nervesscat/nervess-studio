// Piano roll selection and clipboard: an off-grid note (Alt) quantised with Q, a Shift-marquee
// over two of three notes, Ctrl+C and Ctrl+V at a cursor set on the ruler, Ctrl+X, and the
// select tool (V) whose empty-grid clicks draw nothing.

import type { Note, Project } from "../src/api/types";
import { addTrackFromUi, expect, expectProject, gridAt, lanesAt, test } from "./fixtures";

const notesOf = (p: Project): Note[] => {
  const c = p.clips[0]?.content;
  return c && c.type === "midi" ? c.notes : [];
};
const starts = (p: Project) => notesOf(p).map((n) => [n.pitch, n.start] as [number, number]).sort((a, b) => a[1] - b[1] || a[0] - b[0]);

test("piano roll: quantise, marquee, copy, paste at the cursor, cut, select tool", async ({ studio: page, request }) => {
  await addTrackFromUi(page, request);
  const { lanes, position } = await lanesAt(page, 0, 0);
  await lanes.dblclick({ position });
  await expectProject(request, (p) => p.clips.length === 1, "a clip");
  const grid = page.getByTestId("pianoroll-grid");

  // Alt-click draws off the grid; Q pulls its start onto the grid.
  {
    const { position } = await gridAt(page, 62, 1.1);
    await grid.click({ position, modifiers: ["Alt"] });
  }
  let p = await expectProject(request, (p) => notesOf(p).length === 1, "an off-grid note");
  expect(notesOf(p)[0].start).toBeGreaterThan(1.02);
  await expect(grid).toHaveAttribute("data-selected-count", "1");
  await grid.focus();
  await page.keyboard.press("q");
  p = await expectProject(request, (p) => Math.abs(notesOf(p)[0].start - 1) < 1e-6, "quantised to beat 1");

  // Two more notes (C at 0, G at 2).
  for (const [pitch, beat] of [
    [60, 0],
    [67, 2],
  ]) {
    const { position } = await gridAt(page, pitch, beat);
    await grid.click({ position });
  }
  p = await expectProject(request, (p) => notesOf(p).length === 3, "three notes");
  await expect(grid).toHaveAttribute("data-note-count", "3");

  // Shift-drag a marquee from above-left of the C to below-right of the D: two notes selected.
  await page.keyboard.press("Escape");
  await expect(grid).toHaveAttribute("data-selected-count", "0");
  {
    const box = (await grid.boundingBox())!;
    const tl = await gridAt(page, 64, 0);
    const br = await gridAt(page, 59, 1.6);
    await page.keyboard.down("Shift");
    await page.mouse.move(box.x + tl.position.x - 2, box.y + tl.position.y);
    await page.mouse.down();
    for (let i = 1; i <= 6; i++) {
      await page.mouse.move(box.x + tl.position.x - 2 + ((br.position.x - tl.position.x) * i) / 6, box.y + tl.position.y + ((br.position.y - tl.position.y) * i) / 6);
    }
    await page.mouse.up();
    await page.keyboard.up("Shift");
  }
  await expect(grid).toHaveAttribute("data-selected-count", "2");

  // Copy them; click the ruler at beat 3 (the cursor); paste: two more notes from beat 3.
  await page.keyboard.press("Control+c");
  {
    const { position } = await gridAt(page, 60, 3);
    await grid.click({ position: { x: position.x - 3, y: 8 } });
  }
  await grid.focus();
  // The marquee's selection is two notes too: the inspector's start tells the pasted ones apart.
  const start = page.locator(".pr-inspector .pr-field", { hasText: "Start" });
  const startBefore = (await start.textContent()) ?? "";
  await page.keyboard.press("Control+v");
  p = await expectProject(request, (p) => notesOf(p).length === 5, "pasted two notes");
  expect(starts(p)).toEqual([
    [60, 0],
    [62, 1],
    [67, 2],
    [60, 3],
    [62, 4],
  ]);

  // The pasted notes are selected once the studio's reply arrives: Ctrl+X takes them away again.
  await expect(grid).toHaveAttribute("data-selected-count", "2");
  await expect(start).not.toHaveText(startBefore);
  await page.keyboard.press("Control+x");
  p = await expectProject(request, (p) => notesOf(p).length === 3, "cut");
  expect(starts(p)).toEqual([
    [60, 0],
    [62, 1],
    [67, 2],
  ]);

  // V: the select tool; a click on an empty cell draws nothing.
  await page.keyboard.press("v");
  {
    const { position } = await gridAt(page, 65, 3);
    await grid.click({ position });
  }
  await page.waitForTimeout(300);
  await expect(grid).toHaveAttribute("data-note-count", "3");
});

test("notes duplicated past the clip's end are heard: the clip grows, or says what is in the way", async ({ studio: page, request }) => {
  const send = async (...commands: unknown[]) => (await (await request.post("/api/commands", { data: { commands } })).json()).outcomes as { created: number[] }[];
  const track = (await send({ type: "add_track", name: "Keys", kind: "instrument" }))[0].created[0];
  const clip = (await send({ type: "add_midi_clip", track, start: 0, length: 4, name: "Riff" }))[0].created[0];
  await send({ type: "add_notes", clip, notes: [0, 1, 2, 3].map((start) => ({ pitch: 60, start, length: 1, velocity: 0.8 })) });
  const { lanes, position } = await lanesAt(page, 1, 0);
  await lanes.dblclick({ position });
  const len = (n: number) => (p: { clips: { id: number; length: number }[] }) => p.clips.find((c) => c.id === clip)!.length === n;
  await page.keyboard.press("Control+a");
  await page.keyboard.press("Control+d");
  await expectProject(request, len(8), "the clip holds the copies");
  await page.keyboard.press("Control+z");
  await expectProject(request, len(4), "one undo takes back both");
  await send({ type: "add_midi_clip", track, start: 4, length: 4, name: "Next" });
  await page.keyboard.press("Control+a");
  await page.keyboard.press("Control+d");
  await expect(page.getByText(/where the next clip starts/)).toBeVisible();
  await expectProject(request, len(4), "left alone");
  await page.getByRole("button", { name: "Lengthen the clip" }).click();
  await expectProject(request, len(8), "lengthened when asked");
});
