import type { Note } from "../src/api/types";
import { addTrackFromUi, expect, expectProject, gridAt, lanesAt, shot, test } from "./fixtures";

const notesOf = (p: { clips: { content: { type: string; notes?: Note[] } }[] }) => {
  const c = p.clips[0];
  return c.content.type === "midi" ? (c.content.notes ?? []) : [];
};

test("piano roll: scale lock, scale chords, chord names and scale-step arrows", async ({ studio: page, request }, testInfo) => {
  await addTrackFromUi(page, request);
  const { lanes, position } = await lanesAt(page, 0, 0);
  await lanes.dblclick({ position });
  await expectProject(request, (p) => p.clips.length === 1, "a clip is added");
  const roll = page.locator(".pianoroll");
  await expect(page.getByTestId("pianoroll-grid")).toBeVisible();

  // C major, locked: a click on C#4 lands on C4.
  const scaleField = roll.locator(".pr-field", { hasText: "Scale" });
  await scaleField.locator("select").nth(1).selectOption("Major");
  const lock = roll.getByRole("button", { name: "Lock" });
  await lock.click();
  await expect(lock).toHaveAttribute("aria-pressed", "true");
  let at = await gridAt(page, 61, 0);
  await at.grid.click({ position: at.position });
  let p = await expectProject(request, (p) => notesOf(p).length === 1, "a note is drawn");
  expect(notesOf(p)[0].pitch).toBe(60);

  // The arrow key moves it a scale step: C → D, not C#. The UI selects the new note once the
  // studio answers, which can be after the API already shows it: wait for the selection.
  await expect(roll.locator(".pr-count")).toHaveText("1 / 1 notes");
  await page.keyboard.press("ArrowUp");
  p = await expectProject(request, (p) => notesOf(p)[0]?.pitch === 62, "a scale step up");

  // The scale triad stamp on D gives D minor, and the readout names it.
  await roll.locator(".pr-field", { hasText: "Chord" }).locator("select").selectOption("Scale triad");
  at = await gridAt(page, 62, 2);
  await at.grid.click({ position: at.position });
  p = await expectProject(request, (p) => notesOf(p).length === 4, "a triad is stamped");
  expect(notesOf(p).filter((n) => n.start === 2).map((n) => n.pitch).sort()).toEqual([62, 65, 69]);
  await expect(roll.locator(".pr-chord")).toHaveText("Dm");

  // Invert up from the function menu: F A D, named as Dm over F.
  await roll.locator("select", { hasText: "Functions…" }).selectOption("Invert up");
  p = await expectProject(request, (p) => notesOf(p).filter((n) => n.start === 2).map((n) => n.pitch).sort().join() === "65,69,74", "inverted");
  await expect(roll.locator(".pr-chord")).toHaveText("Dm/F");
  await shot(page, testInfo, "harmony");

  // Arpeggiate: one note per step.
  await roll.locator("select", { hasText: "Functions…" }).selectOption("Arpeggiate up");
  p = await expectProject(request, (p) => new Set(notesOf(p).filter((n) => n.start >= 2).map((n) => n.start)).size === 3, "arpeggiated");
});
