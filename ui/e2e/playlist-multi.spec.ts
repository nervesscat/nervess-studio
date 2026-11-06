// Several clips at once in the playlist: a marquee over empty lane space selects the clips it
// touches across tracks; dragging one selected clip's end resizes all of them by the same
// amount; Delete removes the selection and one undo brings it back.

import type { Page } from "@playwright/test";
import { addTrackFromUi, expect, expectProject, lanesAt, test } from "./fixtures";

async function drag(page: Page, from: [number, number], to: [number, number], dx0 = 0) {
  const a = await lanesAt(page, from[0], from[1]);
  const b = await lanesAt(page, to[0], to[1]);
  const box = (await a.lanes.boundingBox())!;
  const x0 = box.x + a.position.x + dx0;
  const y0 = box.y + a.position.y;
  await page.mouse.move(x0, y0);
  await page.mouse.down();
  for (let i = 1; i <= 8; i++) await page.mouse.move(x0 + ((b.position.x - a.position.x) * i) / 8, y0 + ((b.position.y - a.position.y) * i) / 8);
  await page.mouse.up();
}

test("playlist: marquee across tracks, resize the selection, delete and undo", async ({ studio: page, request }) => {
  const a = await addTrackFromUi(page, request);
  const b = await addTrackFromUi(page, request);
  await request.post("/api/commands", {
    data: { commands: [
      { type: "add_midi_clip", track: a.id, start: 4, length: 4 },
      { type: "add_midi_clip", track: b.id, start: 4, length: 4 },
      { type: "add_midi_clip", track: a.id, start: 16, length: 4 },
    ] },
  });
  await expectProject(request, (p) => p.clips.length === 3, "three clips");

  // Marquee from empty space at beat 2 on A down to beat 6 on B: the two clips at 4.
  await drag(page, [2, 0], [6, 1]);
  // Drag the end of A's first clip (beat 8) two beats right: both selected clips grow.
  await drag(page, [8, 0], [10, 0], -7);
  let p = await expectProject(request, (p) => p.clips.filter((c) => c.start === 4).every((c) => c.length === 6), "both selected clips resized");
  expect(p.clips.find((c) => c.start === 16)!.length).toBe(4);

  // Delete removes the two; undo brings them back.
  await page.keyboard.press("Delete");
  p = await expectProject(request, (p) => p.clips.length === 1 && p.clips[0].start === 16, "the selection deleted");
  await page.keyboard.press("Control+z");
  await expectProject(request, (p) => p.clips.length === 3, "undo brings both back");
});
