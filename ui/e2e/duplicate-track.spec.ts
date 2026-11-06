import { expect, expectProject, test } from "./fixtures";

test("duplicates the selected track with its instrument and clips", async ({ studio: page, request }) => {
  const exec = async (commands: object[]) => (await (await request.post("/api/commands", { data: { commands } })).json()).outcomes;
  const track = (await exec([{ type: "add_track", name: "Bass", kind: "instrument", color: null, index: null }]))[0].created[0];
  await exec([
    { type: "set_instrument", track, kind: "synth.mono", name: null },
    { type: "add_midi_clip", track, start: 0, length: 4, name: "Line" },
  ]);
  await expect(page.getByText("1 tracks · 1 clips")).toBeVisible();
  await page.locator(`[data-testid="track-header"][data-track-id="${track}"] .pl-track-name`).click();
  await page.keyboard.press("Control+Alt+d");
  const p = await expectProject(request, (p) => p.tracks.length === 2, "a copy");
  const copy = p.tracks[1];
  expect(copy).toMatchObject({ name: "Bass 2", kind: "instrument" });
  expect(copy.instrument?.kind).toBe("synth.mono");
  expect(copy.instrument?.id).not.toBe(p.tracks[0].instrument?.id);
  expect(p.clips.filter((c) => c.track === copy.id).map((c) => c.name)).toEqual(["Line"]);
  // The toolbar button does the same, and both are undoable.
  await page.getByTitle("Duplicate the selected track (Ctrl+Alt+D)").click();
  await expectProject(request, (p) => p.tracks.length === 3);
  await page.keyboard.press("Control+z");
  await expectProject(request, (p) => p.tracks.length === 2);
});
