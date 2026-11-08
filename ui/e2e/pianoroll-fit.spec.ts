// Zoom to fit in the piano roll (F, or the Fit button): the notes, then the selection, framed.

import { addTrackFromUi, expect, expectProject, lanesAt, test } from "./fixtures";

const KEYS_W = 52;
const RULER_H = 20;
const VEL_H = 64;

test("piano roll: zoom to fit the notes and the selection", async ({ studio: page, request }) => {
  await addTrackFromUi(page, request);
  const { lanes, position } = await lanesAt(page, 0, 0);
  await lanes.dblclick({ position });
  const p0 = await expectProject(request, (p) => p.clips.length === 1, "a clip");
  const clip = p0.clips[0];
  // A long clip: a low note early, a high one late.
  const r = await request.post("/api/commands", {
    data: {
      commands: [
        { type: "resize_clip", clip: clip.id, length: 32 },
        {
          type: "add_notes",
          clip: clip.id,
          notes: [
            { pitch: 48, start: 1, length: 1, velocity: 0.8 },
            { pitch: 72, start: 28, length: 2, velocity: 0.8 },
          ],
        },
      ],
    },
  });
  expect(r.ok()).toBe(true);
  const grid = page.getByTestId("pianoroll-grid");
  await expect(grid).toHaveAttribute("data-note-count", "2");
  const view = async () => {
    const n = async (a: string) => Number(await grid.getAttribute(a));
    const box = (await grid.boundingBox())!;
    return { beatPx: await n("data-beat-px"), keyH: await n("data-key-h"), scroll: await n("data-scroll-beat"), top: await n("data-top-pitch"), w: box.width, h: box.height };
  };
  const onScreen = (v: Awaited<ReturnType<typeof view>>, pitch: number, start: number, end: number) => {
    const y = RULER_H + (v.top - pitch) * v.keyH;
    const x0 = KEYS_W + (start - v.scroll) * v.beatPx;
    const x1 = KEYS_W + (end - v.scroll) * v.beatPx;
    return y >= RULER_H - 1 && y + v.keyH <= v.h - VEL_H + 1 && x0 >= KEYS_W - 1 && x1 <= v.w + 1;
  };

  await page.locator(".pianoroll").getByRole("button", { name: "Fit" }).click();
  await expect.poll(async () => {
    const v = await view();
    return onScreen(v, 48, 1, 2) && onScreen(v, 72, 28, 30);
  }).toBe(true);

  // Click the high note (select it), then F: it fills the view, much closer in.
  const wide = (await view()).beatPx;
  let v = await view();
  await grid.click({ position: { x: KEYS_W + (28.5 - v.scroll) * v.beatPx, y: RULER_H + (v.top - 72) * v.keyH + v.keyH / 2 } });
  await expect(grid).toHaveAttribute("data-selected-count", "1");
  await page.keyboard.press("f");
  await expect.poll(async () => (await view()).beatPx).toBeGreaterThan(wide * 4);
  v = await view();
  expect(onScreen(v, 72, 28, 30)).toBe(true);
  expect(onScreen(v, 48, 1, 2)).toBe(false);
});
