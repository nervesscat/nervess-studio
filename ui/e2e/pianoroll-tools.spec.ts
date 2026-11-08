// Piano roll tools beyond draw and select: paint stamps notes along a drag, the scissors cut a
// note at the beat (or every note a line crosses), glue joins touching notes, and mute toggles
// notes muted (one undo step).

import type { APIRequestContext, Page } from "@playwright/test";
import type { Note, NoteSpec, Project } from "../src/api/types";
import { addTrackFromUi, expect, expectProject, gridAt, lanesAt, test } from "./fixtures";

const notesOf = (p: Project): Note[] => {
  const c = p.clips[0]?.content;
  return c && c.type === "midi" ? [...c.notes].sort((a, b) => a.start - b.start || a.pitch - b.pitch) : [];
};
const near = (a: number, b: number) => Math.abs(a - b) < 1e-6;

/** A track, a clip open in the piano roll, and these notes in it (added through the API). */
async function clipWith(page: Page, request: APIRequestContext, notes: NoteSpec[]) {
  await addTrackFromUi(page, request);
  const { lanes, position } = await lanesAt(page, 0, 0);
  await lanes.dblclick({ position });
  const p = await expectProject(request, (p) => p.clips.length === 1, "a clip");
  if (notes.length) {
    const r = await request.post("/api/commands", { data: { commands: [{ type: "add_notes", clip: p.clips[0].id, notes }] } });
    expect(r.ok()).toBe(true);
  }
  await expect(page.getByTestId("pianoroll-grid")).toHaveAttribute("data-note-count", String(notes.length));
}

/** Drags in the grid from (pitch, beat) to (pitch, beat) in a few steps. */
async function dragGrid(page: Page, from: [number, number], to: [number, number]) {
  const a = await gridAt(page, ...from);
  const b = await gridAt(page, ...to);
  const box = (await a.grid.boundingBox())!;
  await page.mouse.move(box.x + a.position.x, box.y + a.position.y);
  await page.mouse.down();
  for (let i = 1; i <= 8; i++) {
    const t = i / 8;
    await page.mouse.move(box.x + a.position.x + (b.position.x - a.position.x) * t, box.y + a.position.y + (b.position.y - a.position.y) * t);
  }
  await page.mouse.up();
}

const n = (pitch: number, start: number, length: number): NoteSpec => ({ pitch, start, length, velocity: 0.8 });

test("paint: a drag stamps a note per step, one undo step", async ({ studio: page, request }) => {
  await clipWith(page, request, []);
  await page.locator('[data-tool="paint"]').click();
  await expect(page.locator('[data-tool="paint"]')).toHaveAttribute("aria-checked", "true");
  // The last length is a beat: one note per beat from 0 to 3.
  await dragGrid(page, [60, 0], [60, 3.5]);
  const p = await expectProject(request, (p) => notesOf(p).length === 4, "four painted notes");
  expect(notesOf(p).map((x) => [x.pitch, x.start, x.length])).toEqual([
    [60, 0, 1],
    [60, 1, 1],
    [60, 2, 1],
    [60, 3, 1],
  ]);
  await page.keyboard.press("Control+z");
  await expectProject(request, (p) => notesOf(p).length === 0, "undo takes the whole stroke back");
});

test("scissors: a click splits a note at the beat, a line cuts every note it crosses", async ({ studio: page, request }) => {
  await clipWith(page, request, [n(60, 0, 1), n(64, 2, 2), n(62, 2, 2)]);
  const grid = page.getByTestId("pianoroll-grid");
  // The panel takes the tool keys (it has focus after a click in it).
  await page.locator(".panel.pianoroll").focus();
  await page.keyboard.press("c");
  await expect(page.locator('[data-tool="slice"]')).toHaveAttribute("aria-checked", "true");

  const at = await gridAt(page, 60, 0.5);
  await grid.click({ position: at.position });
  let p = await expectProject(request, (p) => notesOf(p).filter((x) => x.pitch === 60).length === 2, "the C4 is cut in two");
  const halves = notesOf(p).filter((x) => x.pitch === 60);
  expect(near(halves[0].start, 0) && near(halves[0].length, 0.5)).toBe(true);
  expect(near(halves[1].start, 0.5) && near(halves[1].length, 0.5)).toBe(true);

  // A vertical line at beat 3 across E4 and D4.
  await dragGrid(page, [65, 3], [61, 3]);
  p = await expectProject(request, (p) => notesOf(p).length === 6, "both crossed notes are cut");
  for (const pitch of [62, 64]) {
    const parts = notesOf(p).filter((x) => x.pitch === pitch);
    expect(parts.map((x) => [x.start, x.length])).toEqual([
      [2, 1],
      [3, 1],
    ]);
  }
  await page.keyboard.press("Control+z");
  await expectProject(request, (p) => notesOf(p).length === 4, "undo joins the line's cuts in one step");
});

test("glue: a click joins a note with the next one it touches", async ({ studio: page, request }) => {
  await clipWith(page, request, [n(60, 0, 1), n(60, 1, 1), n(64, 0, 1), n(64, 1, 1)]);
  await page.locator('[data-tool="glue"]').click();
  const grid = page.getByTestId("pianoroll-grid");
  await grid.click({ position: (await gridAt(page, 60, 0.25)).position });
  let p = await expectProject(request, (p) => notesOf(p).filter((x) => x.pitch === 60).length === 1, "the C4s are one note");
  const c = notesOf(p).find((x) => x.pitch === 60)!;
  expect(near(c.start, 0) && near(c.length, 2)).toBe(true);
  // A drag over both E4s glues them too.
  await dragGrid(page, [64, 0.25], [64, 1.5]);
  p = await expectProject(request, (p) => notesOf(p).length === 2, "the E4s are one note");
  expect(near(notesOf(p).find((x) => x.pitch === 64)!.length, 2)).toBe(true);
});

test("mute: a drag toggles notes muted and undo restores them in one step", async ({ studio: page, request }) => {
  await clipWith(page, request, [n(60, 0, 1), n(62, 1, 1), n(67, 0, 1)]);
  const grid = page.getByTestId("pianoroll-grid");
  await page.locator(".panel.pianoroll").focus();
  await page.keyboard.press("t");
  await expect(page.locator('[data-tool="mute"]')).toHaveAttribute("aria-checked", "true");
  await dragGrid(page, [60, 0.5], [62, 1.5]);
  let p = await expectProject(request, (p) => notesOf(p).filter((x) => x.muted).length === 2, "two notes muted");
  expect(notesOf(p).filter((x) => x.muted).map((x) => x.pitch)).toEqual([60, 62]);
  // A click on a muted note unmutes it.
  await grid.click({ position: (await gridAt(page, 60, 0.5)).position });
  p = await expectProject(request, (p) => notesOf(p).filter((x) => x.muted).length === 1, "the C4 unmuted");
  await page.keyboard.press("Control+z");
  await expectProject(request, (p) => notesOf(p).filter((x) => x.muted).length === 2, "undo re-mutes the C4");
  await page.keyboard.press("Control+z");
  await expectProject(request, (p) => notesOf(p).every((x) => !x.muted), "undo unmutes both in one step");
});
