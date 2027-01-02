import { expect, expectProject, test } from "./fixtures";

// The export dialog did not take the focus: Delete went to the playlist behind it and deleted the
// selected clips, and Escape went to the piano roll instead of closing the dialog.
test("with a dialog open, keys stay in it and go back to the panel after it", async ({ studio: page, request }) => {
  const { outcomes } = await (await request.post("/api/commands", { data: { commands: [{ type: "add_track", name: "Lead", kind: "instrument" }] } })).json();
  await request.post("/api/commands", { data: { commands: [{ type: "add_midi_clip", track: outcomes[0].created[0], start: 0, length: 4 }] } });
  await expectProject(request, (p) => p.clips.length === 1, "one clip");
  const playlist = page.locator(".panel.pl");
  await playlist.focus();
  await page.keyboard.press("Control+a");
  await expect(playlist).toContainText("1 selected", { ignoreCase: true });

  await page.keyboard.press("Control+Shift+e");
  const dialog = page.getByRole("dialog");
  await expect(dialog).toBeFocused();
  await page.keyboard.press("Delete");
  await page.keyboard.press("Shift+Tab");
  await expect(dialog.getByRole("button", { name: "Export", exact: true })).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(dialog.getByRole("button", { name: "Close" }).first()).toBeFocused();
  await expectProject(request, (p) => p.clips.length === 1, "the clip is still there");

  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  await expect(playlist).toBeFocused();
  await page.keyboard.press("Delete");
  await expectProject(request, (p) => p.clips.length === 0, "Delete is the playlist's again");
});

// Tab walked out of these into the panel behind them, where Escape no longer closed them.
test("Tab stays in the small dialogs too, and Escape still closes them", async ({ studio: page, request }) => {
  const { outcomes } = await (await request.post("/api/commands", { data: { commands: [{ type: "add_track", name: "Lead", kind: "instrument" }] } })).json();
  const added = await (await request.post("/api/commands", { data: { commands: [{ type: "add_midi_clip", track: outcomes[0].created[0], start: 0, length: 4 }] } })).json();
  await request.post("/api/commands", { data: { commands: [{ type: "add_notes", clip: added.outcomes[0].created[0], notes: [{ pitch: 60, start: 0, length: 1, velocity: 0.8 }] }] } });
  await expectProject(request, (p) => p.clips.length === 1, "one clip");
  const playlist = page.locator(".panel.pl");
  const dialog = page.getByRole("dialog");
  const walk = async () => {
    await expect(dialog).toHaveCount(1);
    for (let i = 0; i < 12; i++) {
      await page.keyboard.press("Tab");
      expect(await dialog.evaluate((d) => d.contains(document.activeElement))).toBe(true);
    }
    await page.keyboard.press("Escape");
    await expect(dialog).toHaveCount(0);
  };
  await playlist.focus();
  await page.keyboard.press("Control+Shift+a");
  await walk();
  await playlist.focus();
  await page.keyboard.press("Control+a");
  await page.keyboard.press("Enter");
  await expect(page.locator(".panel.pianoroll")).toBeVisible();
  await page.keyboard.press("Alt+h");
  await walk();
});
