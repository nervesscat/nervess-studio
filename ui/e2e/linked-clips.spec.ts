import { expect, expectProject, lanesAt, test } from "./fixtures";

// Linked clips from the playlist's clip menu (Shift+right-click).
test("duplicates a clip linked, edits both through one, then makes the copy unique", async ({ studio: page, request }) => {
  const exec = async (commands: object[]) => (await (await request.post("/api/commands", { data: { commands } })).json()).outcomes;
  const track = (await exec([{ type: "add_track", name: "Bass", kind: "instrument", color: null, index: null }]))[0].created[0];
  const clip = (await exec([{ type: "add_midi_clip", track, start: 0, length: 4, name: "Riff" }]))[0].created[0];
  await exec([{ type: "add_notes", clip, notes: [{ pitch: 36, start: 0, length: 1, velocity: 0.8 }] }]);

  const menuOn = async (beat: number) => {
    const at = await lanesAt(page, beat, 0);
    await page.keyboard.down("Shift");
    await at.lanes.click({ position: at.position, button: "right" });
    await page.keyboard.up("Shift");
  };
  await expect.poll(async () => (await lanesAt(page, 1, 0)).position.x).toBeGreaterThan(0);
  await menuOn(1);
  await page.getByText("Duplicate linked", { exact: true }).click();
  const p = await expectProject(request, (p) => p.clips.length === 2 && p.clips[0].link !== undefined && p.clips[0].link === p.clips[1].link);
  const copy = p.clips.find((c) => c.id !== clip)!;
  expect(copy.start).toBe(4);

  // A note added to the copy is in the original too.
  await exec([{ type: "add_notes", clip: copy.id, notes: [{ pitch: 43, start: 2, length: 1, velocity: 0.8 }] }]);
  await expectProject(request, (p) => {
    const c = p.clips.find((x) => x.id === clip)!;
    return c.content.type === "midi" && c.content.notes.length === 2;
  });

  // Make the copy unique: the pattern of one dissolves.
  await menuOn(5);
  await page.getByText("Make unique", { exact: true }).click();
  await expectProject(request, (p) => p.clips.every((c) => c.link === undefined));
});
