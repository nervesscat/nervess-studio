// Playlist clip editing by mouse and keys: move a clip in time and onto another track, resize
// it by its end, Ctrl-drag a copy, split at the playhead, duplicate, nudge, delete and undo,
// and M / S on the selected track.

import type { Page } from "@playwright/test";
import { addTrackFromUi, expect, expectProject, lanesAt, test } from "./fixtures";

/** A pointer drag across the lanes from (beat, row) to (beat, row), in small steps. */
async function drag(page: Page, from: [number, number], to: [number, number], opts: { ctrl?: boolean; fromEnd?: boolean } = {}) {
  const a = await lanesAt(page, from[0], from[1]);
  const b = await lanesAt(page, to[0], to[1]);
  const box = (await a.lanes.boundingBox())!;
  // lanesAt aims 4 px right of the beat; a clip's end handle is just left of its edge.
  const x0 = box.x + a.position.x - (opts.fromEnd ? 7 : 0);
  const y0 = box.y + a.position.y;
  const dx = b.position.x - a.position.x;
  const dy = b.position.y - a.position.y;
  if (opts.ctrl) await page.keyboard.down("Control");
  await page.mouse.move(x0, y0);
  await page.mouse.down();
  for (let i = 1; i <= 8; i++) await page.mouse.move(x0 + (dx * i) / 8, y0 + (dy * i) / 8);
  await page.mouse.up();
  if (opts.ctrl) await page.keyboard.up("Control");
}

test("playlist: move, move to another track, resize, copy-drag, split, duplicate, delete", async ({ studio: page, request }) => {
  const a = await addTrackFromUi(page, request);
  const b = await addTrackFromUi(page, request);
  const { lanes, position } = await lanesAt(page, 0, 0);
  await lanes.dblclick({ position });
  let p = await expectProject(request, (p) => p.clips.length === 1, "a clip");
  const clip = p.clips[0];
  expect(clip).toMatchObject({ track: a.id, start: 0, length: 4 });
  const one = () => expectProject(request, () => true).then((p) => p.clips.find((c) => c.id === clip.id)!);

  // Grab it at beat 1 and drop it a bar later: start 4, same track.
  await drag(page, [1, 0], [5, 0]);
  p = await expectProject(request, (p) => p.clips[0].start === 4, "moved a bar later");
  expect(p.clips).toHaveLength(1);
  expect(p.clips[0].track).toBe(a.id);

  // Down a row: onto track B, same start.
  await drag(page, [5, 0], [5, 1]);
  await expectProject(request, (p) => p.clips[0].track === b.id && p.clips[0].start === 4, "moved onto track B");

  // Its end dragged a bar right: 8 beats long.
  await drag(page, [8, 1], [12, 1], { fromEnd: true });
  await expectProject(request, (p) => p.clips[0].length === 8 && p.clips[0].start === 4, "resized to two bars");

  // Ctrl-drag: a copy on track A at beat 12; the original stays.
  await drag(page, [5, 1], [13, 0], { ctrl: true });
  p = await expectProject(request, (p) => p.clips.length === 2 && p.clips.some((c) => c.id !== clip.id && c.track === a.id), "copied onto A");
  const copy = p.clips.find((c) => c.id !== clip.id)!;
  expect(copy).toMatchObject({ track: a.id, start: 12, length: 8 });
  expect(await one()).toMatchObject({ track: b.id, start: 4, length: 8 });

  // Playhead to bar 3 (beat 8) from the position display; select the original; Ctrl+E splits it.
  await page.locator(".tp").getByTitle(/^Position/).click();
  await page.locator(".tp-lcd input").fill("3:1:000");
  await page.locator(".tp-lcd input").press("Enter");
  await expect(page.locator(".tp-lcd-main")).toHaveText("3:1:000");
  await drag(page, [5, 1], [5, 1]);
  await page.keyboard.press("Control+e");
  p = await expectProject(request, (p) => p.clips.filter((c) => c.track === b.id).length === 2, "split in two");
  const halves = p.clips.filter((c) => c.track === b.id).sort((x, y) => x.start - y.start);
  expect(halves.map((c) => [c.start, c.length])).toEqual([
    [4, 4],
    [8, 4],
  ]);

  // Undo the split; Delete removes the selected clip; undo brings it back.
  await page.keyboard.press("Control+z");
  await expectProject(request, (p) => p.clips.length === 2, "split undone");
  await drag(page, [5, 1], [5, 1]);
  await page.keyboard.press("Delete");
  await expectProject(request, (p) => p.clips.length === 1 && p.clips[0].id === copy.id, "deleted");
  await page.keyboard.press("Control+z");
  await expectProject(request, (p) => p.clips.length === 2, "delete undone");

  // Ctrl+D on the copy: another one right after it.
  await drag(page, [13, 0], [13, 0]);
  await page.keyboard.press("Control+d");
  p = await expectProject(request, (p) => p.clips.filter((c) => c.track === a.id).length === 2, "duplicated");
  const dup = p.clips.filter((c) => c.track === a.id).sort((x, y) => x.start - y.start)[1];
  expect(dup.start).toBeGreaterThanOrEqual(20);

  // M and S act on the selected track (A, from the last click).
  await page.keyboard.press("m");
  await expectProject(request, (p) => p.tracks.find((t) => t.id === a.id)!.mute, "A muted by M");
  await page.keyboard.press("s");
  await expectProject(request, (p) => p.tracks.find((t) => t.id === a.id)!.solo, "A soloed by S");
});
