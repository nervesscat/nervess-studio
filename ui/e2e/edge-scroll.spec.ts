import { expect, expectProject, test } from "./fixtures";

test("a clip or a note held at the edge scrolls the view on, and lands at the pointer", async ({ studio: page, request }) => {
  const exec = async (commands: object[]) => (await (await request.post("/api/commands", { data: { commands } })).json()) as { outcomes: { created: number[] }[] };
  const track = (await exec([{ type: "add_track", name: "Keys", kind: "instrument", color: null, index: null }])).outcomes[0].created[0];
  const clip = (await exec([{ type: "add_midi_clip", track, start: 4, length: 64, name: "Riff" }])).outcomes[0].created[0];
  await exec([{ type: "add_notes", clip, notes: [{ pitch: 60, start: 0, length: 4, velocity: 0.8 }] }]);
  const lanes = page.getByTestId("playlist-lanes");
  await expect(page.getByText("1 track · 1 clip")).toBeVisible();
  const box = (await lanes.boundingBox())!;
  const px = Number(await lanes.getAttribute("data-px-per-beat"));
  const scroll = async () => Number(await lanes.getAttribute("data-scroll-x"));

  const y = box.y + 30;
  const grab = box.x + 6 * px;
  await page.mouse.move(grab, y);
  await page.mouse.down();
  await page.mouse.move(grab + 200, y, { steps: 4 });
  const edge = box.x + box.width - 6;
  await page.mouse.move(edge, y, { steps: 4 });
  await expect.poll(scroll).toBeGreaterThan(200);
  // Back from the edge it stands still; the clip is where the pointer is, two beats into it.
  await page.mouse.move(box.x + box.width / 2, y, { steps: 3 });
  const stood = await scroll();
  await page.mouse.up();
  const at = (stood + box.width / 2) / px - 2;
  await expectProject(request, (p) => Math.abs(p.clips[0].start - at) <= 1, "the clip is at the pointer");
  expect(await scroll()).toBe(stood);
});

test("the middle button pans the playlist", async ({ studio: page, request }) => {
  await request.post("/api/commands", { data: { commands: [{ type: "add_track", name: "Keys", kind: "instrument", color: null, index: null }] } });
  const lanes = page.getByTestId("playlist-lanes");
  const box = (await lanes.boundingBox())!;
  await page.mouse.move(box.x + 500, box.y + 30);
  await page.mouse.down({ button: "middle" });
  await page.mouse.move(box.x + 200, box.y + 30, { steps: 4 });
  await page.mouse.up({ button: "middle" });
  await expect(lanes).toHaveAttribute("data-scroll-x", "300");
});
