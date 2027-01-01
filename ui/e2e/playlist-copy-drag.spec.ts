// Ctrl-dragging a clip onto another track copies it there in one command, so one Ctrl+Z takes
// the copy away (it used to be a duplicate and then a move: the first undo left the copy
// stacked on top of the original).

import { addTrackFromUi, expect, expectProject, lanesAt, test } from "./fixtures";

test("playlist: a Ctrl-drag copy onto another track is one undo step", async ({ studio: page, request }) => {
  const a = await addTrackFromUi(page, request);
  const b = await addTrackFromUi(page, request);
  const { lanes, position } = await lanesAt(page, 0, 0);
  await lanes.dblclick({ position });
  const p0 = await expectProject(request, (p) => p.clips.length === 1, "a clip on A");
  const original = p0.clips[0];

  // Grab the clip at beat 1 on A, Ctrl-drag to beat 9 on B.
  const from = await lanesAt(page, 1, 0);
  const to = await lanesAt(page, 9, 1);
  const box = (await lanes.boundingBox())!;
  await page.keyboard.down("Control");
  await page.mouse.move(box.x + from.position.x, box.y + from.position.y);
  await page.mouse.down();
  for (let i = 1; i <= 8; i++) {
    await page.mouse.move(
      box.x + from.position.x + ((to.position.x - from.position.x) * i) / 8,
      box.y + from.position.y + ((to.position.y - from.position.y) * i) / 8,
    );
  }
  await page.mouse.up();
  await page.keyboard.up("Control");

  const p = await expectProject(request, (p) => p.clips.some((c) => c.id !== original.id && c.track === b.id), "a copy on B");
  const copy = p.clips.find((c) => c.id !== original.id)!;
  expect(copy).toMatchObject({ track: b.id, start: 8, length: original.length });
  expect(p.clips.find((c) => c.id === original.id)).toMatchObject({ track: a.id, start: 0 });
  // The track it landed on is the one in use now.
  await expect(page.locator(".pl-track.is-selected")).toContainText(b.name);

  // One undo: only the original is left.
  await page.locator(".tp").getByRole("button", { name: "Undo", exact: true }).click();
  const after = await expectProject(request, (p) => p.clips.length === 1, "the copy is undone in one step");
  expect(after.clips[0]).toMatchObject({ id: original.id, track: a.id, start: 0 });
});
