// The piano roll's Detect button: the scale highlight set from the clip's notes.

import { addTrackFromUi, expect, expectProject, lanesAt, test } from "./fixtures";

test("piano roll: Detect sets the key and scale from the notes", async ({ studio: page, request }) => {
  await addTrackFromUi(page, request);
  const { lanes, position } = await lanesAt(page, 0, 0);
  await lanes.dblclick({ position });
  const p = await expectProject(request, (p) => p.clips.length === 1, "a clip");
  const clip = p.clips[0].id;
  // A G major line, leaning on G.
  const pitches = [55, 59, 62, 66, 67, 64, 60, 62, 55, 43];
  const r = await request.post("/api/commands", {
    data: { commands: [{ type: "add_notes", clip, notes: pitches.map((pitch, i) => ({ pitch, start: i * 0.5, length: 0.5, velocity: 0.8 })) }] },
  });
  expect(r.ok()).toBe(true);
  const grid = page.getByTestId("pianoroll-grid");
  await expect(grid).toHaveAttribute("data-note-count", String(pitches.length));

  const roll = page.locator(".pianoroll");
  await roll.getByRole("button", { name: "Detect" }).click();
  const scale = roll.locator(".pr-field", { hasText: "Scale" }).locator("select");
  await expect(scale.nth(0).locator("option:checked")).toHaveText("G");
  await expect(scale.nth(1).locator("option:checked")).toHaveText("Major");
  // The Lock toggle is now available (the scale is no longer chromatic).
  await expect(roll.getByRole("button", { name: "Lock" })).toBeEnabled();
});
