// The chord track: chord names along the top of the piano roll's grid, following edits.

import { addTrackFromUi, expect, expectProject, lanesAt, test } from "./fixtures";

test("piano roll: the chord track names the clip's chords and follows edits", async ({ studio: page, request }) => {
  await addTrackFromUi(page, request);
  const { lanes, position } = await lanesAt(page, 0, 0);
  await lanes.dblclick({ position });
  const p = await expectProject(request, (p) => p.clips.length === 1, "a clip");
  const clip = p.clips[0].id;
  const triad = (root: number, third: number, start: number) =>
    [0, third, 7].map((i) => ({ pitch: root + i, start, length: 1, velocity: 0.8 }));
  const r = await request.post("/api/commands", {
    data: { commands: [{ type: "add_notes", clip, notes: [...triad(60, 4, 0), ...triad(57, 3, 1), ...triad(65, 4, 2), ...triad(67, 4, 3)] }] },
  });
  expect(r.ok()).toBe(true);
  const grid = page.getByTestId("pianoroll-grid");
  await expect(grid).toHaveAttribute("data-chords", "C | Am | F | G");

  // An edit renames: the last chord a seventh.
  const r2 = await request.post("/api/commands", {
    data: { commands: [{ type: "add_notes", clip, notes: [{ pitch: 77, start: 3, length: 1, velocity: 0.8 }] }] },
  });
  expect(r2.ok()).toBe(true);
  await expect(grid).toHaveAttribute("data-chords", "C | Am | F | G7");

  // The toggle hides it.
  await page.locator(".pianoroll").getByRole("button", { name: "Chords" }).click();
  await expect(grid).toHaveAttribute("data-chords", "");
});
