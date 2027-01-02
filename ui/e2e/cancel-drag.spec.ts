import { expect, project, test } from "./fixtures";

test("Escape in the middle of a drag takes it back, and keeps the selection", async ({ studio: page, request }) => {
  const exec = async (commands: object[]) => (await (await request.post("/api/commands", { data: { commands } })).json()) as { outcomes: { created: number[] }[] };
  const track = (await exec([{ type: "add_track", name: "Keys", kind: "instrument", color: null, index: null }])).outcomes[0].created[0];
  await exec([{ type: "add_midi_clip", track, start: 4, length: 8, name: "Riff" }]);
  await expect(page.getByText("1 track · 1 clip")).toBeVisible();
  const before = await project(request);
  const drag = async (x: number, y: number, dx: number, dy: number) => {
    await page.mouse.move(x, y);
    await page.mouse.down();
    await page.mouse.move(x + dx, y + dy, { steps: 5 });
    await page.keyboard.press("Escape");
    await page.mouse.up();
  };

  // A knob.
  const knob = (await page.locator(".pl-track .w-knob").first().boundingBox())!;
  await drag(knob.x + knob.width / 2, knob.y + knob.height / 2, 0, -40);
  // A clip, selected by the press.
  const lanes = page.getByTestId("playlist-lanes");
  const box = (await lanes.boundingBox())!;
  const px = Number(await lanes.getAttribute("data-px-per-beat"));
  await drag(box.x + 8 * px, box.y + 30, 120, 0);
  await expect(page.getByText("1 selected")).toBeVisible();
  // The loop, drawn on the ruler.
  const ruler = (await page.locator("canvas.pl-ruler").boundingBox())!;
  await drag(ruler.x + 100, ruler.y + 4, 200, 0);

  // An edit that got through would be in by the time a later one is.
  await exec([{ type: "rename_track", track, name: "After" }]);
  const after = await project(request);
  expect(after.tracks[0].bus.volume_db).toBe(before.tracks[0].bus.volume_db);
  expect(after.clips[0].start).toBe(4);
  expect(after.loop_region).toEqual(before.loop_region);
});
