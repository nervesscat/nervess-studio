import { expect, expectProject, lanesAt, test } from "./fixtures";

// Ripple editing: deleting a clip closes the gap on its track; resizing pushes what follows.
test("ripple mode closes gaps on delete and pushes clips on resize, only on that track", async ({ studio: page, request }) => {
  const exec = async (commands: object[]) => (await (await request.post("/api/commands", { data: { commands } })).json()).outcomes;
  const [bass, keys] = (
    await exec([
      { type: "add_track", name: "Bass", kind: "instrument", color: null, index: null },
      { type: "add_track", name: "Keys", kind: "instrument", color: null, index: null },
    ])
  ).map((o: { created: number[] }) => o.created[0]);
  await exec([
    { type: "add_midi_clip", track: bass, start: 0, length: 4, name: "A" },
    { type: "add_midi_clip", track: bass, start: 4, length: 4, name: "B" },
    { type: "add_midi_clip", track: bass, start: 8, length: 4, name: "C" },
    { type: "add_midi_clip", track: keys, start: 8, length: 4, name: "K" },
  ]);
  const start = (p: { clips: { name: string; start: number }[] }, name: string) => p.clips.find((c) => c.name === name)?.start;

  const ripple = page.getByRole("button", { name: "Ripple" });
  await ripple.click();
  await expect(ripple).toHaveAttribute("aria-pressed", "true");

  // Right-click B: it goes, C closes up to beat 4; the keys clip stays at 8.
  await expect.poll(async () => (await lanesAt(page, 5, 0)).position.x).toBeGreaterThan(0);
  const b = await lanesAt(page, 5, 0);
  await b.lanes.click({ position: b.position, button: "right" });
  await expectProject(request, (p) => p.clips.length === 3 && start(p, "C") === 4 && start(p, "K") === 8, "C closed the gap");

  // Drag A's end a bar longer: C is pushed along with it.
  const a = await lanesAt(page, 4, 0);
  const box = (await a.lanes.boundingBox())!;
  const x = box.x + a.position.x - 7;
  const y = box.y + a.position.y;
  await page.mouse.move(x, y);
  await page.mouse.down();
  const px = Number(await a.lanes.getAttribute("data-px-per-beat"));
  await page.mouse.move(x + 2 * px, y, { steps: 4 });
  await page.mouse.move(x + 4 * px, y, { steps: 4 });
  await page.mouse.up();
  await expectProject(request, (p) => p.clips.find((c) => c.name === "A")?.length === 8 && start(p, "C") === 8 && start(p, "K") === 8);

  // One undo takes back the resize and the push together.
  await request.post("/api/undo");
  await expectProject(request, (p) => p.clips.find((c) => c.name === "A")?.length === 4 && start(p, "C") === 4);

  // Ripple off: a delete leaves its gap.
  await ripple.click();
  await expect(ripple).toHaveAttribute("aria-pressed", "false");
  const a2 = await lanesAt(page, 1, 0);
  await a2.lanes.click({ position: a2.position, button: "right" });
  await expectProject(request, (p) => p.clips.length === 2 && start(p, "C") === 4);
});
