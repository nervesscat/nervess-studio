import { expect, expectProject, project, shot, test } from "./fixtures";

test("drum machine face: a step grid that writes the pattern clip", async ({ studio: page, request }, testInfo) => {
  const r = await request.post("/api/commands", { data: { commands: [{ type: "add_track", name: "Drums", kind: "instrument" }] } });
  expect(r.ok()).toBe(true);
  const track = (await r.json()).outcomes[0].created[0] as number;
  expect((await request.post("/api/commands", { data: { commands: [{ type: "set_instrument", track, kind: "synth.drums" }] } })).ok()).toBe(true);

  await page.locator(`[data-testid="track-header"][data-track-id="${track}"]`).click();
  await page.getByRole("tab", { name: /Device rack/ }).click();
  const grid = page.getByRole("grid", { name: /Drum Machine steps/ });
  await expect(grid).toBeVisible();

  // No clip yet: the first step makes it, in one undo step with its note.
  await expect(page.getByText("click a step to start one")).toBeVisible();
  const made = (p: Awaited<ReturnType<typeof project>>) => p.clips.some((c) => c.track === track);
  await grid.getByRole("button", { name: "Kick step 1", exact: true }).click();
  await expectProject(request, made, "a pattern clip is made");
  await page.keyboard.press("Control+z");
  await expectProject(request, (p) => !made(p), "one undo takes both back");

  // Four-on-the-floor kick, from quick clicks.
  for (const s of [1, 5, 9, 13]) await grid.getByRole("button", { name: `Kick step ${s}`, exact: true }).click();
  let p = await expectProject(request, (p) => {
    const c = p.clips.find((c) => c.track === track);
    return !!c && c.content.type === "midi" && c.content.notes.filter((n) => n.pitch === 36).length === 4;
  }, "four kicks");
  expect(p.clips.filter((c) => c.track === track)).toHaveLength(1);
  const clip = p.clips.find((c) => c.track === track)!;
  expect(clip.length).toBe(4);
  const kicks = (p.clips.find((c) => c.id === clip.id)!.content as { notes: { start: number }[] }).notes.map((n) => n.start).sort();
  expect(kicks).toEqual([0, 1, 2, 3]);
  await expect(grid.getByRole("button", { name: "Kick step 5", exact: true })).toHaveAttribute("aria-pressed", "true");

  // Keyboard: arrows to the closed hat row, Space writes, A accents.
  const first = grid.getByRole("button", { name: "Kick step 1", exact: true });
  await first.focus();
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("ArrowRight");
  for (let i = 0; i < 4; i++) await page.keyboard.press("ArrowDown"); // kick, snare, clap, rim, closed hat
  await expect(grid.getByRole("button", { name: "Closed Hat step 3", exact: true })).toBeFocused();
  await page.keyboard.press("Space");
  await expectProject(request, (p) => (p.clips.find((c) => c.id === clip.id)!.content as { notes: { pitch: number; start: number }[] }).notes.some((n) => n.pitch === 42 && n.start === 0.5), "hat on step 3");
  await page.keyboard.press("a");
  await expectProject(request, (p) => (p.clips.find((c) => c.id === clip.id)!.content as { notes: { pitch: number; velocity: number }[] }).notes.some((n) => n.pitch === 42 && n.velocity === 1), "hat accented");

  // A drag along the open hats draws them in one go, and one undo takes them back.
  const hat = (n: number) => grid.getByRole("button", { name: new RegExp(`^Open Hat step ${n}(,|$)`) });
  await hat(1).hover();
  await page.mouse.down();
  await hat(8).hover();
  await page.mouse.up();
  for (const n of [1, 4, 8]) await expect(hat(n)).toHaveAttribute("aria-pressed", "true");
  await expect(hat(9)).toHaveAttribute("aria-pressed", "false");
  await request.post("/api/undo");
  for (const n of [1, 4, 8]) await expect(hat(n)).toHaveAttribute("aria-pressed", "false");
  // Escape before the button is let go draws nothing.
  await hat(1).hover();
  await page.mouse.down();
  await hat(8).hover();
  await expect(hat(4)).toHaveAttribute("aria-pressed", "true");
  await page.keyboard.press("Escape");
  await expect(hat(4)).toHaveAttribute("aria-pressed", "false");
  await page.mouse.up();
  await expect(hat(1)).toHaveAttribute("aria-pressed", "false");

  // A sound's name plays it and leaves its steps alone; the ✕ beside it clears them.
  const kicksNow = async () => (await project(request)).clips.find((c) => c.id === clip.id)!.content as { notes: { pitch: number }[] };
  const played = page.waitForRequest(/audition/);
  await grid.getByRole("button", { name: "Kick", exact: true }).click();
  await played;
  expect((await kicksNow()).notes.filter((n) => n.pitch === 36)).toHaveLength(4);
  await grid.getByTitle("Clear Kick on this bar").click();
  await expect.poll(async () => (await kicksNow()).notes.filter((n) => n.pitch === 36).length).toBe(0);
  await expect(grid.getByTitle("Clear Kick on this bar")).toHaveCount(0);
  await request.post("/api/undo");
  await expect(grid.getByTitle("Clear Kick on this bar")).toHaveCount(1);

  // A second click clears a step; one undo brings it back.
  await grid.getByRole("button", { name: "Kick step 5", exact: true }).click();
  await expectProject(request, (p) => (p.clips.find((c) => c.id === clip.id)!.content as { notes: { pitch: number }[] }).notes.filter((n) => n.pitch === 36).length === 3, "kick cleared");
  await shot(page, testInfo, "drum-face");
  await request.post("/api/undo");
  await expectProject(request, (p) => (p.clips.find((c) => c.id === clip.id)!.content as { notes: { pitch: number }[] }).notes.filter((n) => n.pitch === 36).length === 4, "undo restores it");
  await expect(grid.getByRole("button", { name: "Kick step 5", exact: true })).toHaveAttribute("aria-pressed", "true");
  expect((await project(request)).tracks.find((t) => t.id === track)?.instrument?.kind).toBe("synth.drums");
});

test("the step grids share their keys, and Delete on a step never takes the device away", async ({ studio: page, request }) => {
  const send = (...commands: object[]) => request.post("/api/commands", { data: { commands } }).then((r) => r.json());
  const track = (await send({ type: "add_track", name: "Beat", kind: "instrument" })).outcomes[0].created[0] as number;
  await send({ type: "set_instrument", track, kind: "synth.drummachine" });
  const own = (p: Awaited<ReturnType<typeof project>>) => p.tracks.find((t) => t.id === track)?.instrument;
  await page.locator(`[data-testid="track-header"][data-track-id="${track}"]`).click();
  await page.getByRole("tab", { name: /Device rack/ }).click();
  await page.getByRole("radio", { name: "Pattern", exact: true }).click();
  const grid = page.getByRole("grid", { name: /pattern A/ });
  await grid.locator('[data-cell="0:0"]').click();
  await expectProject(request, (p) => /^1:x/.test(String(own(p)?.data?.["pattern.A"])), "a click sets the first step");
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("Space");
  await expectProject(request, (p) => /^1:x\.x/.test(String(own(p)?.data?.["pattern.A"])), "arrows and Space set the third");
  await page.keyboard.press("Delete");
  await expect(grid.locator('[data-cell="0:2"]')).toHaveAttribute("aria-pressed", "false");
  await page.keyboard.press("Delete");
  const p = await expectProject(request, (p) => /^1:x\.\./.test(String(own(p)?.data?.["pattern.A"])), "Delete clears the step");
  expect(own(p)?.kind).toBe("synth.drummachine");
});
