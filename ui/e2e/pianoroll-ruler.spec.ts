// The piano roll's ruler and keys: dragging the clip's end on the ruler lengthens the clip
// (and undoes in one step), and pressing a key on the keyboard strip auditions that pitch,
// logged as an audition on the track's synth.

import { addTrackFromUi, expect, expectProject, gridAt, lanesAt, test } from "./fixtures";

test("piano roll: drag the clip end on the ruler; the key strip auditions", async ({ studio: page, request }) => {
  const track = await addTrackFromUi(page, request);
  const { lanes, position } = await lanesAt(page, 0, 0);
  await lanes.dblclick({ position });
  await expectProject(request, (p) => p.clips.length === 1 && p.clips[0].length === 4, "a one-bar clip");
  const grid = page.getByTestId("pianoroll-grid");
  const box = (await grid.boundingBox())!;

  // The clip end sits at beat 4 on the ruler (y within its 20 px): drag it to beat 8.
  const end = await gridAt(page, 60, 4);
  const to = await gridAt(page, 60, 8);
  const x0 = box.x + end.position.x - 3;
  await page.mouse.move(x0, box.y + 10);
  await page.mouse.down();
  for (let i = 1; i <= 8; i++) await page.mouse.move(x0 + ((to.position.x - end.position.x) * i) / 8, box.y + 10);
  await page.mouse.up();
  await expectProject(request, (p) => p.clips[0].length === 8, "the clip is two bars");
  await page.locator(".tp").getByRole("button", { name: "Undo", exact: true }).click();
  await expectProject(request, (p) => p.clips[0].length === 4, "undo: one bar again");

  // With a synth on the track, a press on the key strip at E4 auditions E4 on it.
  await request.post("/api/commands", { data: { commands: [{ type: "set_instrument", track: track.id, kind: "synth.poly" }] } });
  const synth = (await expectProject(request, (p) => !!p.tracks[0].instrument, "a synth")).tracks[0].instrument!.id;
  await expect(page.locator(`[data-testid="track-header"][data-track-id="${track.id}"]`)).toContainText(/poly/i);
  const e4 = await gridAt(page, 64, 0);
  await grid.click({ position: { x: 20, y: e4.position.y } });
  await expect
    .poll(async () => {
      const actions = (await (await request.get("/api/actions?limit=30")).json()) as { what?: string; detail?: { pitch?: number; device?: number } }[];
      return actions.some((a) => a.what === "audition" && a.detail?.pitch === 64 && a.detail.device === synth);
    })
    .toBe(true);
});
