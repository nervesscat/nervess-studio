import { expect, expectProject, shot, test } from "./fixtures";

test("duplicates, removes and inserts time from the playlist keys", async ({ studio: page, request }, testInfo) => {
  const exec = async (commands: object[]) => {
    const r = await request.post("/api/commands", { data: { commands } });
    expect(r.ok()).toBe(true);
    return (await r.json()) as { outcomes: { created: number[] }[] };
  };
  const [{ created }] = (await exec([{ type: "add_track", name: "Drums", kind: "instrument", color: null, index: null }])).outcomes;
  const track = created[0];
  await exec([
    { type: "add_midi_clip", track, start: 0, length: 16, name: "Beat" },
    { type: "add_marker", beat: 0, name: "Intro", color: null },
    { type: "add_marker", beat: 8, name: "Chorus", color: null },
    { type: "add_marker", beat: 16, name: "Outro", color: null },
  ]);
  // The keys act on the UI's copy of the project, which arrives over the socket.
  await expect(page.getByText("1 tracks · 1 clips")).toBeVisible();
  // The UI has the loop region once the transport's Loop button names it.
  const loopShown = () => expect(page.locator('.tp-btn[title^="Loop"][title*="beats 4–8"]')).toBeVisible();
  const spans = (p: { clips: { start: number; length: number }[] }) =>
    p.clips.map((c) => [c.start, c.length]).sort((a, b) => a[0] - b[0]);

  // No loop: Ctrl+Shift+D repeats the section at the playhead (the chorus, 8..16).
  await request.post("/api/transport", { data: { action: "seek", beats: 10 } });
  await page.locator(".panel.pl").focus();
  await page.keyboard.press("Control+Shift+D");
  let p = await expectProject(request, (p) => p.clips.length === 2, "the chorus is repeated");
  expect(spans(p)).toEqual([
    [0, 16],
    [16, 8],
  ]);
  expect(p.markers.map((m) => m.beat)).toEqual([0, 8, 16, 24]);
  await shot(page, testInfo, "chorus-duplicated");

  // Loop 4..8 and Ctrl+Delete takes it out; Ctrl+Insert opens it again.
  await exec([{ type: "set_loop_region", region: [4, 8] }]);
  await loopShown();
  await page.locator(".panel.pl").focus();
  await page.keyboard.press("Control+Delete");
  p = await expectProject(request, (p) => p.markers.map((m) => m.beat).join() === "0,4,12,20", "time removed");
  expect(spans(p)).toEqual([
    [0, 4],
    [4, 8],
    [12, 8],
  ]);
  await exec([{ type: "set_loop_region", region: [4, 8] }]);
  await loopShown();
  await page.locator(".panel.pl").focus();
  await page.keyboard.press("Control+Insert");
  await expectProject(request, (p) => p.markers.map((m) => m.beat).join() === "0,8,16,24", "time inserted");

  // Each one is a single undo step.
  await page.keyboard.press("Control+z");
  await expectProject(request, (p) => p.markers.map((m) => m.beat).join() === "0,4,12,20");
});
