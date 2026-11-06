import { expect, expectProject, test } from "./fixtures";

// Track presets from the track header's menu: save a track with its clips, add it again.
test("saves a track as a template and adds it back from the track menu", async ({ studio: page, request }) => {
  const exec = async (commands: object[]) => (await (await request.post("/api/commands", { data: { commands } })).json()).outcomes;
  const track = (await exec([{ type: "add_track", name: "Bass", kind: "instrument", color: null, index: null }]))[0].created[0];
  await exec([
    { type: "set_instrument", track, kind: "synth.basic", name: null },
    { type: "set_track_volume", track, volume_db: -3 },
    { type: "add_midi_clip", track, start: 0, length: 4, name: "Line" },
  ]);
  const header = page.locator(`[data-testid="track-header"][data-track-id="${track}"]`);
  await expect(header).toBeVisible();

  page.once("dialog", (d) => void d.accept("My Bass"));
  await header.click({ button: "right", position: { x: 30, y: 10 } });
  await page.getByText("Save as track template (with clips)…").click();
  await expect
    .poll(async () => (await (await request.get("/api/track-presets")).json()).presets.map((p: { name: string }) => p.name))
    .toEqual(["My Bass"]);

  await header.click({ button: "right", position: { x: 30, y: 10 } });
  await page.getByText("Add track from preset").hover();
  await page.getByText("My Bass", { exact: true }).click();
  const p = await expectProject(request, (p) => p.tracks.length === 2 && p.clips.length === 2);
  const added = p.tracks[1];
  expect(added.name).toBe("Bass");
  expect(added.instrument?.kind).toBe("synth.basic");
  expect(added.bus.volume_db).toBe(-3);

  await request.post("/api/track-presets/delete", { data: { name: "My Bass" } });
});
