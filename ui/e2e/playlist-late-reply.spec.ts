// A late reply to Ctrl+D used to select the new clips even when the human had clicked another
// clip in the meantime, so the next Delete removed the copies instead of what was clicked.
// The duplicate_clip reply is held back here so the click lands first.

import { addTrackFromUi, expect, expectProject, lanesAt, test } from "./fixtures";

test("playlist: a late duplicate reply keeps a clip clicked since", async ({ studio: page, request }) => {
  const track = await addTrackFromUi(page, request);
  await request.post("/api/commands", {
    data: { commands: [
      { type: "add_midi_clip", track: track.id, start: 0, length: 4 },
      { type: "add_midi_clip", track: track.id, start: 12, length: 4 },
    ] },
  });
  const p0 = await expectProject(request, (p) => p.clips.length === 2, "two clips");
  const [first, second] = [...p0.clips].sort((a, b) => a.start - b.start);
  const click = async (beat: number) => {
    const at = await lanesAt(page, beat, 0);
    await at.lanes.click({ position: at.position });
  };
  await click(1);

  await page.route("**/api/commands", async (route) => {
    const body = route.request().postData() ?? "";
    const response = await route.fetch();
    if (body.includes('"duplicate_clip"')) await new Promise((r) => setTimeout(r, 1000));
    await route.fulfill({ response });
  });
  await page.keyboard.press("Control+d");
  await expectProject(request, (p) => p.clips.length === 3, "duplicated");
  // While the reply is held back: click the second clip.
  await click(13);
  await page.waitForTimeout(1300);
  await page.unroute("**/api/commands");

  await page.keyboard.press("Delete");
  const p = await expectProject(request, (p) => p.clips.length === 2, "one clip deleted");
  expect(p.clips.map((c) => c.id)).toContain(first.id);
  expect(p.clips.map((c) => c.id)).not.toContain(second.id);
});
