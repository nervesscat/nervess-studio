// The piano roll's folded views: Fold shows only the rows the clip's notes use (and drawing lands
// on the clicked row), and the drum map names GM drums, switching on for a drum instrument.

import type { Locator, Page } from "@playwright/test";
import type { Note, Project } from "../src/api/types";
import { addTrackFromUi, expect, expectProject, lanesAt, test } from "./fixtures";

const notesOf = (p: Project): Note[] => {
  const c = p.clips[0]?.content;
  return c && c.type === "midi" ? c.notes : [];
};
const num = async (l: Locator, attr: string) => Number(await l.getAttribute(attr));
// Piano roll layout constants (src/panels/PianoRoll/geometry.ts).
const KEYS_W = 52;
const RULER_H = 20;

/** The shown pitches, top row first (folded views only). */
async function shownRows(page: Page): Promise<number[]> {
  const rows = await page.getByTestId("pianoroll-grid").getAttribute("data-rows");
  return rows ? rows.split(",").map(Number) : [];
}

/** The point on a folded view's row of `pitch` at `beat` (x = 0 lands in the key strip). */
async function foldedAt(page: Page, pitch: number, beat: number | null) {
  const grid = page.getByTestId("pianoroll-grid");
  const rows = await shownRows(page);
  const row = rows.length - 1 - rows.indexOf(pitch);
  expect(rows, `pitch ${pitch} has a row`).toContain(pitch);
  const keyH = await num(grid, "data-key-h");
  const y = RULER_H + ((await num(grid, "data-top-pitch")) - row) * keyH + keyH / 2;
  const x = beat === null ? KEYS_W / 2 : KEYS_W + (beat - (await num(grid, "data-scroll-beat"))) * (await num(grid, "data-beat-px")) + 3;
  return { grid, position: { x, y } };
}

test("fold shows only the used rows and draws on the clicked one", async ({ studio: page, request }) => {
  const track = await addTrackFromUi(page, request);
  const { lanes, position } = await lanesAt(page, 0, 0);
  await lanes.dblclick({ position });
  const clip = (await expectProject(request, (p) => p.clips.length === 1, "a clip")).clips[0];
  await expect(page.getByTestId("pianoroll-grid")).toBeVisible();
  const notes = [
    { pitch: 48, start: 0, length: 1, velocity: 0.8 },
    { pitch: 60, start: 1, length: 1, velocity: 0.8 },
    { pitch: 67, start: 2, length: 1, velocity: 0.8 },
  ];
  expect((await request.post("/api/commands", { data: { commands: [{ type: "add_notes", clip: clip.id, notes }] } })).ok()).toBe(true);
  await expectProject(request, (p) => notesOf(p).length === 3, "three notes");

  const grid = page.getByTestId("pianoroll-grid");
  await expect(grid).not.toHaveAttribute("data-rows");
  await page.getByRole("button", { name: "Fold", exact: true }).click();
  await expect(grid).toHaveAttribute("data-rows", "67,60,48");

  // The middle row is C4 though it is 12 semitones from both neighbours: a click there draws a C4.
  {
    const { grid, position } = await foldedAt(page, 60, 3);
    await grid.click({ position });
  }
  let p = await expectProject(request, (p) => notesOf(p).length === 4, "a note is drawn");
  expect(notesOf(p).find((n) => n.start === 3)).toMatchObject({ pitch: 60, start: 3 });

  // Dragging the G4 one row down lands it on C4, not on F#4.
  {
    const from = await foldedAt(page, 67, 2);
    const to = await foldedAt(page, 60, 2);
    const box = (await from.grid.boundingBox())!;
    await page.mouse.move(box.x + from.position.x + 1, box.y + from.position.y);
    await page.mouse.down();
    for (let i = 1; i <= 4; i++) await page.mouse.move(box.x + from.position.x + 1, box.y + from.position.y + ((to.position.y - from.position.y) * i) / 4);
    await page.mouse.up();
  }
  p = await expectProject(request, (p) => notesOf(p).find((n) => n.start === 2)?.pitch === 60, "the G4 moved down a row to C4");
  await expect(grid).toHaveAttribute("data-rows", "60,48");

  // Fold off: one row per pitch again.
  await page.getByRole("button", { name: "Fold", exact: true }).click();
  await expect(grid).not.toHaveAttribute("data-rows");
  expect(track.id).toBe(clip.track);
});

test("drum map names GM drums and follows a drum instrument", async ({ studio: page, request }) => {
  const track = await addTrackFromUi(page, request);
  const { lanes, position } = await lanesAt(page, 0, 0);
  await lanes.dblclick({ position });
  await expectProject(request, (p) => p.clips.length === 1, "a clip");
  const grid = page.getByTestId("pianoroll-grid");
  await expect(grid).toBeVisible();
  await expect(grid).not.toHaveAttribute("data-drums");

  // A drum machine on the track: the drum map comes on by itself.
  expect((await request.post("/api/commands", { data: { commands: [{ type: "set_instrument", track: track.id, kind: "synth.drums" }] } })).ok()).toBe(true);
  await expect(grid).toHaveAttribute("data-drums", "true");
  await expect(page.getByRole("button", { name: "Drums", exact: true })).toHaveAttribute("aria-pressed", "true");
  expect(await shownRows(page)).toContain(38);

  // Hovering a key names its drum.
  const snare = await foldedAt(page, 38, null);
  await grid.hover({ position: snare.position });
  await expect(page.getByTestId("pianoroll-row-name")).toHaveText("Acoustic Snare");

  // A click on the closed hat row writes a hat at the start.
  const hat = await foldedAt(page, 42, 1);
  await grid.click({ position: hat.position });
  await expectProject(request, (p) => notesOf(p).some((n) => n.pitch === 42 && n.start === 1), "a closed hat");

  // Off by hand.
  await page.getByRole("button", { name: "Drums", exact: true }).click();
  await expect(grid).not.toHaveAttribute("data-drums");
});
