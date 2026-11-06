import { expect, expectProject, shot, test } from "./fixtures";

test("trims a clip's start from its left edge, notes staying put", async ({ studio: page, request }, testInfo) => {
  const exec = async (commands: object[]) => (await (await request.post("/api/commands", { data: { commands } })).json()).outcomes;
  const track = (await exec([{ type: "add_track", name: "Lead", kind: "instrument", color: null, index: null }]))[0].created[0];
  const clip = (await exec([{ type: "add_midi_clip", track, start: 0, length: 8, name: "Riff" }]))[0].created[0];
  await exec([{ type: "add_notes", clip, notes: [0, 2, 4, 6].map((start, i) => ({ pitch: 60 + i, start, length: 1 })) }]);

  // The drag hits the UI's copy of the clip, which arrives over the socket.
  await expect(page.getByText("1 tracks · 1 clips")).toBeVisible();
  const lanes = page.getByTestId("playlist-lanes");
  const px = Number(await lanes.getAttribute("data-px-per-beat"));
  const th = Number(await lanes.getAttribute("data-track-h"));
  const box = (await lanes.boundingBox())!;
  const y = box.y + th / 2;
  await page.mouse.move(box.x + 2, y);
  await page.mouse.down();
  await page.mouse.move(box.x + 2 * px + 2, y, { steps: 6 });
  await page.mouse.up();
  const p = await expectProject(request, (p) => p.clips[0].start === 2, "the start moved to beat 2");
  const c = p.clips[0];
  expect(c.length).toBe(6);
  // The notes at song beats 2, 4 and 6 stay there; the one at 0 is trimmed off.
  expect(c.content.type === "midi" && c.content.notes.map((n) => n.start)).toEqual([0, 2, 4]);
  await shot(page, testInfo, "trimmed");

  await page.keyboard.press("Control+z");
  await expectProject(request, (p) => p.clips[0].start === 0 && p.clips[0].length === 8, "undone in one step");
});
