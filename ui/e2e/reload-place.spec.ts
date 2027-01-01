import { expect, test } from "./fixtures";

test("a reload keeps the track, the open clip and the place in the playlist", async ({ studio: page, request }) => {
  const exec = async (commands: object[]) => (await (await request.post("/api/commands", { data: { commands } })).json()) as { outcomes: { created: number[] }[] };
  const track = (await exec([{ type: "add_track", name: "Keys", kind: "instrument", color: null, index: null }])).outcomes[0].created[0];
  await exec([
    { type: "add_midi_clip", track, start: 64, length: 16, name: "Chorus" },
    { type: "add_midi_clip", track, start: 300, length: 16, name: "End" },
  ]);
  await expect(page.getByText("1 track · 2 clips")).toBeVisible();
  const lanes = page.getByTestId("playlist-lanes");
  const box = (await lanes.boundingBox())!;
  const px = Number(await lanes.getAttribute("data-px-per-beat"));
  // The chorus, at the left edge: scrolled there, then opened.
  await page.mouse.move(box.x + 200, box.y + 20);
  await page.keyboard.down("Shift");
  await page.mouse.wheel(0, 64 * px);
  await page.keyboard.up("Shift");
  await page.mouse.dblclick(box.x + 60, box.y + 20);
  const roll = page.getByTestId("pianoroll-grid");
  await expect(roll).toBeVisible();
  const before = await lanes.getAttribute("data-scroll-x");
  expect(Number(before)).toBeGreaterThan(0);

  await page.reload();
  await expect(roll).toBeVisible();
  await expect(page.getByText("Track: Keys")).toBeVisible();
  await expect(lanes).toHaveAttribute("data-scroll-x", before!);
});
