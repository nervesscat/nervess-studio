// Clips copied in one song and pasted in another: the ids of their tracks mean other tracks there.

import { expect, expectProject, test } from "./fixtures";

test("clips copied from several tracks go to tracks of the same name in another song, or to new ones", async ({ studio: page, request }) => {
  const run = async (...commands: unknown[]) => (await (await request.post("/api/commands", { data: { commands } })).json()).outcomes.map((o: { created: number[] }) => o.created[0]);
  const song = async (...names: string[]) => run(...names.map((name) => ({ type: "add_track", name, kind: "instrument", color: null, index: null })));
  const [drums, bass] = await song("Drums", "Bass");
  await run({ type: "add_midi_clip", track: drums, start: 0, length: 4, name: "Beat" }, { type: "add_midi_clip", track: bass, start: 4, length: 4, name: "Line" });
  await expectProject(request, (p) => p.clips.length === 2, "two clips");
  const playlist = page.locator(".panel.pl");
  await playlist.focus();
  await page.keyboard.press("Control+a");
  await expect(playlist).toContainText("2 selected", { ignoreCase: true });
  await page.keyboard.press("Control+c");

  // In the other song the same ids are other tracks: only the name counts.
  expect((await request.post("/api/files/new", { data: {} })).ok()).toBe(true);
  await expect(playlist).toContainText("No tracks yet");
  await song("Keys", "Drums");
  await expect(page.locator('[data-testid="track-header"]').first()).toContainText("Keys");
  await playlist.focus();
  await page.keyboard.press("Control+v");
  const p = await expectProject(request, (p) => p.clips.length === 2 && p.tracks.length === 3, "both clips and a track for Bass");
  const on = (name: string) => p.tracks.find((t) => t.id === p.clips.find((c) => c.name === name)!.track)!.name;
  expect([on("Beat"), on("Line")]).toEqual(["Drums", "Bass"]);

  // One step: undo takes back the clips and the new track.
  await page.keyboard.press("Control+z");
  await expectProject(request, (p) => p.clips.length === 0 && p.tracks.length === 2, "as before the paste");
});
