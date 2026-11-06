import { expect, test } from "./fixtures";

test("the song overview scrolls the playlist and fits the song on double-click", async ({ studio: page, request }) => {
  const exec = async (commands: object[]) => (await (await request.post("/api/commands", { data: { commands } })).json()).outcomes;
  const track = (await exec([{ type: "add_track", name: "Drums", kind: "instrument", color: null, index: null }]))[0].created[0];
  await exec([0, 64, 128, 192].map((start) => ({ type: "add_midi_clip", track, start, length: 32, name: null })));
  await expect(page.getByText("1 tracks · 4 clips")).toBeVisible();

  const lanes = page.getByTestId("playlist-lanes");
  const scroll = async () => Number(await lanes.getAttribute("data-scroll-x"));
  const ov = page.getByTestId("song-overview");
  const box = (await ov.boundingBox())!;
  expect(await scroll()).toBe(0);
  // A click past the visible box jumps there.
  await page.mouse.click(box.x + box.width * 0.6, box.y + box.height / 2);
  await expect.poll(scroll).toBeGreaterThan(0);
  // Dragging back to the start scrolls back.
  const at = await scroll();
  await page.mouse.move(box.x + box.width * 0.6, box.y + 5);
  await page.mouse.down();
  await page.mouse.move(box.x + 1, box.y + 5, { steps: 6 });
  await page.mouse.up();
  await expect.poll(scroll).toBeLessThan(at);
  // Double-click: the whole song in view.
  await ov.dblclick({ position: { x: 5, y: 5 } });
  await expect.poll(scroll).toBe(0);
  const px = Number(await lanes.getAttribute("data-px-per-beat"));
  const width = (await lanes.boundingBox())!.width;
  expect(224 * px).toBeLessThanOrEqual(width);
});
