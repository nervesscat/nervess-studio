// Ctrl+L in the piano roll: the transport loops the selected notes (or the clip); again, off.

import { addTrackFromUi, expect, expectProject, gridAt, lanesAt, test } from "./fixtures";

test("piano roll: loop the selection, the clip, and turn it off", async ({ studio: page, request }) => {
  await addTrackFromUi(page, request);
  // A clip at bar 2 (beat 4).
  const { lanes, position } = await lanesAt(page, 4, 0);
  await lanes.dblclick({ position });
  const p0 = await expectProject(request, (p) => p.clips.length === 1, "a clip");
  const clip = p0.clips[0];
  const r = await request.post("/api/commands", {
    data: {
      commands: [
        {
          type: "add_notes",
          clip: clip.id,
          notes: [
            { pitch: 60, start: 1.1, length: 0.5, velocity: 0.8 },
            { pitch: 64, start: 2, length: 0.3, velocity: 0.8 },
          ],
        },
      ],
    },
  });
  expect(r.ok()).toBe(true);
  const grid = page.getByTestId("pianoroll-grid");
  await expect(grid).toHaveAttribute("data-note-count", "2");

  // Both notes selected: the loop spans them, widened to the 1/16 grid, in song time.
  const roll = page.locator(".pianoroll");
  await roll.focus();
  await page.keyboard.press("Control+a");
  await page.keyboard.press("Control+l");
  await expectProject(request, (p) => JSON.stringify(p.loop_region) === JSON.stringify([clip.start + 1, clip.start + 2.5]), "looping the notes");
  await expect(grid).toHaveAttribute("data-loop", `${clip.start + 1},${clip.start + 2.5}`);

  // Again: off.
  await page.keyboard.press("Control+l");
  await expectProject(request, (p) => p.loop_region === null || p.loop_region === undefined, "loop off");

  // Nothing selected, from the menu: the whole clip.
  await page.keyboard.press("Escape");
  const at = await gridAt(page, 72, 3);
  await grid.click({ position: at.position, button: "right", modifiers: ["Shift"] });
  await page.getByRole("menu").getByRole("menuitem").filter({ has: page.locator(".cm-label", { hasText: /^Loop the clip$/ }) }).click();
  await expectProject(request, (p) => JSON.stringify(p.loop_region) === JSON.stringify([clip.start, clip.start + clip.length]), "looping the clip");
});
