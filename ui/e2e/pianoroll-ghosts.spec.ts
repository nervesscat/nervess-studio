// Ghost notes from other tracks: the bass under the lead, picked in the piano roll's sub-bar.

import { addTrackFromUi, expect, expectProject, lanesAt, test } from "./fixtures";

test("piano roll: ghost notes from this track, all tracks or one chosen track", async ({ studio: page, request }) => {
  const lead = await addTrackFromUi(page, request);
  const bass = await addTrackFromUi(page, request);
  // A clip on each track at beat 0; three bass notes, none on the lead.
  for (const row of [0, 1]) {
    const { lanes, position } = await lanesAt(page, 0, row);
    await lanes.dblclick({ position });
  }
  let p = await expectProject(request, (p) => p.clips.length === 2, "two clips");
  const bassClip = p.clips.find((c) => c.track === bass.id)!;
  const r = await request.post("/api/commands", {
    data: {
      commands: [
        {
          type: "add_notes",
          clip: bassClip.id,
          notes: [
            { pitch: 36, start: 0, length: 1, velocity: 0.8 },
            { pitch: 38, start: 1, length: 1, velocity: 0.8 },
            { pitch: 40, start: 2, length: 1, velocity: 0.8 },
          ],
        },
      ],
    },
  });
  expect(r.ok()).toBe(true);
  p = await expectProject(request, (p) => p.clips.some((c) => c.content.type === "midi" && c.content.notes.length === 3), "bass notes");

  // Open the lead's clip: its own track has no other clips, so no ghosts.
  const leadClip = p.clips.find((c) => c.track === lead.id)!;
  const { lanes, position } = await lanesAt(page, 0.5, 0);
  await lanes.dblclick({ position });
  const grid = page.getByTestId("pianoroll-grid");
  await expect(grid).toBeVisible();
  await expect(page.locator(".pr-clip")).toContainText(leadClip.name);
  await expect(grid).toHaveAttribute("data-ghost-count", "0");

  const from = page.getByRole("combobox", { name: "Ghost notes from" });
  await from.selectOption({ label: bass.name });
  await expect(grid).toHaveAttribute("data-ghost-count", "3");
  await from.selectOption({ label: "All tracks" });
  await expect(grid).toHaveAttribute("data-ghost-count", "3");
  await from.selectOption({ label: "This track" });
  await expect(grid).toHaveAttribute("data-ghost-count", "0");

  // The Ghosts toggle hides them; picking a source shows them again.
  await from.selectOption({ label: bass.name });
  await page.locator(".pianoroll").getByRole("button", { name: "Ghosts" }).click();
  await expect(grid).toHaveAttribute("data-ghost-count", "0");
  await from.selectOption({ label: "All tracks" });
  await expect(grid).toHaveAttribute("data-ghost-count", "3");
});
