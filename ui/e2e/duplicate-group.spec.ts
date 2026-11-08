import { addTrackFromUi, expect, expectProject, test } from "./fixtures";

// Ctrl+Alt+D on a group used to make an empty "Group 2" wedged between the group and its tracks.
test("duplicating a group copies the tracks inside it", async ({ studio: page, request }) => {
  const a = await addTrackFromUi(page, request);
  const b = await addTrackFromUi(page, request);
  const r = await request.post("/api/commands", { data: { commands: [{ type: "group_tracks", tracks: [a.id, b.id], name: "Band" }] } });
  expect(r.ok()).toBe(true);
  const group = (await r.json()).outcomes[0].created[0] as number;
  await page.locator(`[data-testid="track-header"][data-track-id="${group}"]`).click({ position: { x: 30, y: 10 } });
  await page.keyboard.press("Control+Alt+D");
  const p = await expectProject(request, (p) => p.tracks.length === 6, "the group and its two tracks are copied");
  const copy = p.tracks[3];
  expect(copy.kind).toBe("group");
  expect(p.tracks.slice(4).map((t) => t.group)).toEqual([copy.id, copy.id]);
  await expect(page.locator('[data-testid="track-header"]')).toHaveCount(6);
  await page.keyboard.press("Control+Z");
  await expectProject(request, (p) => p.tracks.length === 3, "one undo");
});
