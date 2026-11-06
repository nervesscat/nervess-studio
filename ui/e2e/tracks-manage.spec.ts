// Managing tracks from the playlist header: rename by double-click (Escape cancels), the
// context menu's Move down, Mute and Delete track (undoable with its clips), a clip renamed
// from its menu, and a rename in the mixer showing in the header. Delete track and Rename…
// used to throw "Illegal invocation" (window.confirm / prompt called unbound).

import { addTrackFromUi, expect, expectProject, lanesAt, test } from "./fixtures";

test("tracks: rename, context menu move / mute / delete with undo, mixer rename", async ({ studio: page, request }) => {
  const a = await addTrackFromUi(page, request);
  const b = await addTrackFromUi(page, request);
  const header = (id: number) => page.locator(`[data-testid="track-header"][data-track-id="${id}"]`);

  // Double-click the name, type, Enter.
  await header(a.id).locator(".pl-track-name").dblclick();
  const input = header(a.id).locator("input[type=text], input:not([type])").first();
  await input.fill("Bass");
  await input.press("Enter");
  await expectProject(request, (p) => p.tracks.find((t) => t.id === a.id)!.name === "Bass", "renamed");
  await expect(header(a.id)).toContainText("Bass");

  // Escape leaves the name alone.
  await header(a.id).locator(".pl-track-name").dblclick();
  await header(a.id).locator("input[type=text], input:not([type])").first().fill("Nope");
  await header(a.id).locator("input[type=text], input:not([type])").first().press("Escape");
  await expect(header(a.id)).toContainText("Bass");
  expect((await expectProject(request, () => true)).tracks.find((t) => t.id === a.id)!.name).toBe("Bass");

  // A clip on Bass, so the delete has something to bring back.
  const { lanes, position } = await lanesAt(page, 0, 0);
  await lanes.dblclick({ position });
  await expectProject(request, (p) => p.clips.length === 1 && p.clips[0].track === a.id, "a clip on Bass");

  // The clip's menu (Shift+right-click): Rename… asks for the name.
  page.once("dialog", (d) => void d.accept("Hook"));
  await lanes.click({ position, button: "right", modifiers: ["Shift"] });
  await page.getByRole("menu").getByRole("menuitem", { name: /Rename/ }).click();
  await expectProject(request, (p) => p.clips[0].name === "Hook", "clip renamed from its menu");

  // Context menu: Move down puts Bass under B.
  const menu = page.getByRole("menu");
  await header(a.id).click({ button: "right", position: { x: 30, y: 10 } });
  await menu.getByRole("menuitem", { name: /Move down/ }).click();
  await expectProject(request, (p) => p.tracks[1].id === a.id && p.tracks[0].id === b.id, "moved down");
  await expect(page.locator('[data-testid="track-header"]').nth(1)).toHaveAttribute("data-track-id", String(a.id));

  // Context menu: Mute is checked afterwards.
  await header(a.id).click({ button: "right", position: { x: 30, y: 10 } });
  await menu.getByRole("menuitem", { name: /^Mute/ }).click();
  await expectProject(request, (p) => p.tracks.find((t) => t.id === a.id)!.mute, "muted from the menu");
  await header(a.id).click({ button: "right", position: { x: 30, y: 10 } });
  await expect(menu.getByRole("menuitem", { name: /Mute/ }).first()).toContainText("✓");
  await page.keyboard.press("Escape");
  await expect(menu).toHaveCount(0);

  // Delete track asks first, then takes its clip with it; one undo brings both back.
  let asked = "";
  page.once("dialog", (d) => {
    asked = d.message();
    void d.accept();
  });
  await header(a.id).click({ button: "right", position: { x: 30, y: 10 } });
  await menu.getByRole("menuitem", { name: /Delete track/ }).click();
  await expectProject(request, (p) => p.tracks.length === 1 && p.clips.length === 0, "deleted with its clip");
  expect(asked).toContain("Bass");
  await page.locator(".tp").getByRole("button", { name: "Undo", exact: true }).click();
  const p = await expectProject(request, (p) => p.tracks.length === 2 && p.clips.length === 1, "undo restores track and clip");
  expect(p.tracks.map((t) => t.id)).toEqual([b.id, a.id]);
  expect(p.tracks[1]).toMatchObject({ name: "Bass", mute: true });

  // Rename in the mixer: the header follows.
  await page.getByRole("tab", { name: /Mixer/ }).click();
  const strip = page.locator(`[data-testid="mixer-strip"][data-track-id="${b.id}"]`);
  await strip.getByTitle(/double-click to rename/).dblclick();
  const mxInput = strip.locator("input:not([type=color])").first();
  await mxInput.fill("Keys");
  await mxInput.press("Enter");
  await expectProject(request, (p) => p.tracks.find((t) => t.id === b.id)!.name === "Keys", "renamed in the mixer");
  await expect(header(b.id)).toContainText("Keys");
});
